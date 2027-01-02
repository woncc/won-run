use crate::search::*;
use crate::{
    local,
    model::*,
    quick::{QuickAction, choose},
};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
    mpsc,
};
pub struct Work {
    pub seq: u32,
    pub text: String,
    pub all: Arc<Vec<Item>>,
    pub config: Ini,
    pub extra: Vec<Item>,
    pub auto: bool,
    pub settings: bool,
}
pub struct Batch {
    pub quick: Option<QuickAction>,
    pub seq: u32,
    pub hits: Vec<Item>,
    pub append: bool,
    pub note: String,
    pub auto: bool,
    pub everything: Option<String>,
}
pub struct Worker {
    tx: mpsc::Sender<Work>,
    pub rx: mpsc::Receiver<Batch>,
    latest: Arc<AtomicU32>,
}
impl Worker {
    pub fn submit(&self, job: Work) {
        self.latest.store(job.seq, Ordering::Release);
        let _ = self.tx.send(job);
    }
    pub fn new(
        c: &Ini,
        db_path: PathBuf,
        wake: impl Fn() + Send + Sync + 'static,
        external: impl Fn() -> bool + Send + 'static,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<Work>();
        let (results, out) = mpsc::channel::<Batch>();
        let latest = Arc::new(AtomicU32::new(0));
        let live = latest.clone();
        let cfg = c.clone();
        let wake = Arc::new(wake);
        std::thread::spawn(move || {
            let local = if matches!(cfg.get("Files/Mode"), "normal" | "fast")
                && !cfg.get("Files/Roots").trim().is_empty()
            {
                Some(local::Local::start(&cfg))
            } else {
                None
            };
            let db = rusqlite::Connection::open_with_flags(
                db_path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .map(Db);
            while let Ok(mut job) = rx.recv() {
                while let Ok(new) = rx.recv_timeout(std::time::Duration::from_millis(
                    if !job.settings
                        && crate::search_providers::split(&job.config, &job.text).is_some()
                    {
                        40
                    } else {
                        cfg.num("SearchDebounceMs").clamp(0, 250) as u64
                    },
                )) {
                    job = new;
                }
                let seq = job.seq;
                let stale = || live.load(Ordering::Acquire) != seq;
                let post = |msg| {
                    if !stale() && results.send(msg).is_ok() {
                        wake();
                    }
                };
                let c = &job.config;
                if !job.settings
                    && let Some((endpoints, term)) = crate::search_providers::split(c, &job.text)
                {
                    if stale() {
                        continue;
                    }
                    let live = live.clone();
                    let results = results.clone();
                    let wake = wake.clone();
                    let endpoints = endpoints.to_owned();
                    let term = term.to_owned();
                    std::thread::spawn(move || {
                        let stale = || live.load(Ordering::Acquire) != seq;
                        let result = crate::search_providers::search(&endpoints, &term, stale);
                        let note = match &result {
                            None => "搜索源暂时不可用",
                            Some(_) if term.is_empty() => "请输入关键词",
                            Some(rows) if rows.is_empty() => "没有匹配的文档",
                            _ => "",
                        }
                        .to_owned();
                        if !stale()
                            && results
                                .send(Batch {
                                    seq,
                                    hits: result.unwrap_or_default(),
                                    auto: false,
                                    append: false,
                                    quick: None,
                                    note,
                                    everything: None,
                                })
                                .is_ok()
                        {
                            wake()
                        }
                    });
                    continue;
                }
                let mode = c.get("Files/Mode");
                let (scope, q) = split_query(&job.text);
                let forced = matches!(scope, Scope::Files | Scope::Dirs);
                let mut local_hits = vec![];
                let mut note = String::new();
                if !forced && !job.settings {
                    if c.num("CompareMode") != 2 {
                        match &db {
                            Ok(db) => {
                                let fav = if c.on("RememberFavourite") {
                                    db.0.query_row(
                                        "SELECT name FROM favourites WHERE prefix=?",
                                        [q.chars().take(1).collect::<String>()],
                                        |r| r.get::<_, String>(0),
                                    )
                                    .unwrap_or_default()
                                } else {
                                    String::new()
                                };
                                match db.search(&job.all, q, c, &fav, |_| None) {
                                    Ok(list) => local_hits = list,
                                    Err(e) => note = e.to_string(),
                                }
                            }
                            Err(e) => note = e.to_string(),
                        }
                    }
                    local_hits.extend(job.extra);
                    // Retain discrete commands even when they launch the same executable.
                    let mut paths = std::collections::HashSet::new();
                    local_hits.retain(|item| {
                        item.path.is_empty()
                            || paths.insert((path_key(&item.path), item.args.clone()))
                            || item.id > 0
                    });
                    if scope == Scope::All && Path::new(q).is_absolute() && Path::new(q).exists() {
                        local_hits.insert(
                            0,
                            Item {
                                from_everything: true,
                                ..Item::file(q)
                            },
                        );
                    }
                    local_hits.retain(|x| match scope {
                        Scope::Commands => x.id > 0,
                        Scope::Apps => [".lnk", ".exe", ".appref-ms", ".app", ".prefpane"]
                            .iter()
                            .any(|e| x.path.to_lowercase().ends_with(e)),
                        _ => true,
                    });
                    local_hits.truncate(if c.on("ShowTopTen") { 10 } else { 100 });
                }
                let files = job.settings
                    || (!q.is_empty()
                        && (forced || (scope == Scope::All && q.chars().count() >= 2)));
                let ev = mode == "everything"
                    && files
                    && !job.settings
                    && (forced
                        || (q.chars().count() >= c.num("everything/MinLen").max(1) as usize
                            && local_hits.len() < c.num("everything/LocalLimit").max(0) as usize));
                let mut everything = None;
                if ev {
                    if !external() {
                        note = "Everything 未启动 · 本地命令可用".into()
                    } else {
                        everything = Some(if scope == Scope::Dirs {
                            format!("folder: {q}")
                        } else if forced {
                            q.into()
                        } else {
                            format!("{q} {}", c.get("everything/DefaultFilter"))
                        });
                    }
                }
                let builtin = files && matches!(mode, "fast" | "normal");
                if forced && mode == "off" {
                    note = "文件搜索已关闭".into()
                }
                let quick = if job.settings {
                    None
                } else {
                    choose(&job.text, c, &mut local_hits)
                };
                let first =
                    !job.settings && (quick.is_some() || !builtin || !local_hits.is_empty());
                if first {
                    post(Batch {
                        seq,
                        hits: local_hits,
                        quick,
                        append: false,
                        note,
                        auto: job.auto && !builtin && !ev,
                        everything,
                    });
                }
                if stale() || (!builtin && !job.settings) {
                    continue;
                }
                let req = Request::new(q, scope == Scope::Dirs, c);
                let mut r = if mode == "fast" {
                    fast_query(&req).unwrap_or_else(|_| Reply {
                        state: "高速服务不可用 · 请安装或选择普通模式".into(),
                        ..Default::default()
                    })
                } else {
                    Reply {
                        state: match mode {
                            "normal" => "普通目录",
                            "everything" => "Everything 外部搜索",
                            _ => "已关闭",
                        }
                        .into(),
                        ..Default::default()
                    }
                };
                if let Some(local) = &local {
                    match local {
                        Ok(l) => {
                            if let Err(e) = l.search(&req, &mut r) {
                                r.state = e.to_string()
                            }
                        }
                        Err(e) => r.state = e.to_string(),
                    }
                } else if mode == "normal" {
                    r.state = "请在「文件搜索」添加目录".into()
                }
                let note = if job.settings && mode == "fast" {
                    format!("{}    全卷统计请点「高速详情」", r.state)
                } else if job.settings && mode == "normal" {
                    format!(
                        "{}    {} 项    {}",
                        r.state,
                        r.entries,
                        if r.updated == 0 {
                            "".into()
                        } else {
                            format!("更新于 {} 秒前", timestamp().saturating_sub(r.updated))
                        }
                    )
                } else if job.settings || r.paths.is_empty() {
                    r.state
                } else {
                    String::new()
                };
                let hits = r
                    .paths
                    .into_iter()
                    .map(|p| Item {
                        from_everything: true,
                        desc: p.clone(),
                        ..Item::file(&p)
                    })
                    .collect();
                post(Batch {
                    seq,
                    hits,
                    quick: None,
                    append: first,
                    note,
                    auto: false,
                    everything: None,
                });
            }
        });
        Self {
            tx,
            rx: out,
            latest,
        }
    }
}

fn fast_query(q: &Request) -> anyhow::Result<Reply> {
    #[cfg(windows)]
    {
        crate::pipe::query(q)
    }
    #[cfg(not(windows))]
    {
        let _ = q;
        anyhow::bail!("NTFS unavailable")
    }
}
