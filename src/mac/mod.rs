use anyhow::Result;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    ffi::{CStr, CString, c_char},
    fs,
    path::PathBuf,
    sync::Arc,
};
use won_run::{
    bundle,
    keys::mac_key,
    layout::{expand_results, path_row},
    model::*,
    quick::{self, QuickAction},
    search::{Request, Scope, split_query},
    worker::{Work, Worker},
};
unsafe extern "C" {
    fn wr_main();
    fn wr_wake();
}
struct Core {
    c: Ini,
    db: Db,
    all: Arc<Vec<Item>>,
    worker: Worker,
    seq: u32,
    text: String,
    hits: Vec<Item>,
    quick: Option<QuickAction>,
    ready: bool,
    last: String,
    spot: Vec<Item>,
    dir: PathBuf,
}
impl Core {
    fn start(dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&dir)?;
        let ini = dir.join("WonRun.ini");
        if !ini.exists() {
            fs::write(
                &ini,
                "[Config]\nConfigVersion=2\nHotKey=Option+R\nLastItemHotKey=Option+L\nEnglishOnShow=0\nAutoBackup=1\nSpotlight=1\nSearchDebounceMs=8\n[Files]\nMode=normal\nRoots=~/Public\nLive=1\n[Aliases]\n; Google Chrome=gg|ff\n; Safari=ss\n[WebSearch]\n; g=https://www.google.com/search?q={q}\n",
            )?
        }
        let c = Ini::config(&read(&ini)?);
        let path = dir.join("wonrun.db");
        let mut db = Db::open(&path)?;
        if c.on("AutoBackup") {
            backup(&dir, false)?
        }
        let mut rules = db.load()?;
        rules.push(Item {
            dir: true,
            depth: -1,
            path: bundle::ROOTS.into(),
            inc: "*.app|*.prefPane".into(),
            ..Item::default()
        });
        let mut all = index(&rules, &c);
        for a in &mut all {
            let stem = std::path::Path::new(&a.path)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy();
            let aliases = c.at("Aliases", &stem);
            if !aliases.is_empty() {
                if !a.alias.is_empty() {
                    a.alias.push('|')
                }
                a.alias.push_str(aliases)
            }
        }
        db.rebuild(&mut all)?;
        let worker = Worker::new(&c, path, || unsafe { wr_wake() }, || false);
        let last =
            db.0.query_row("SELECT value FROM mac_state WHERE key='last'", [], |r| {
                r.get(0)
            })
            .unwrap_or_default();
        Ok(Self {
            c,
            db,
            worker,
            all: Arc::new(all),
            seq: 0,
            text: String::new(),
            hits: vec![],
            quick: None,
            ready: false,
            last,
            spot: vec![],
            dir,
        })
    }
    fn request(&mut self, op: &str, arg: &str) -> Result<Value> {
        match op {
            "init" => {
                return Ok(
                    json!({"hot":mac_key(self.c.get("HotKey")),"last":mac_key(self.c.get("LastItemHotKey")),"english":self.c.on("EnglishOnShow"),"apps":self.all.len(),"ini":self.dir.join("WonRun.ini")}),
                );
            }
            "last" => return Ok(json!(self.last)),
            "record" => {
                if let Some(a) = self
                    .hits
                    .iter()
                    .chain(self.quick.iter().filter_map(|q| {
                        if let QuickAction::Alias(a) = q {
                            Some(a.as_ref())
                        } else {
                            None
                        }
                    }))
                    .find(|x| x.path == arg)
                {
                    self.db.record(a, &self.text, "", &self.c)?;
                    if let Some(x) = Arc::make_mut(&mut self.all)
                        .iter_mut()
                        .find(|x| x.path == arg)
                    {
                        x.count += 1;
                        x.last_run = timestamp() as i64;
                    }
                }
                self.last = arg.into();
                self.db.0.execute_batch(
                    "CREATE TABLE IF NOT EXISTS mac_state(key TEXT PRIMARY KEY,value TEXT)",
                )?;
                self.db
                    .0
                    .execute("INSERT OR REPLACE INTO mac_state VALUES('last',?1)", [arg])?;
                return Ok(Value::Null);
            }
            "query" => {
                self.seq = self.seq.wrapping_add(1);
                self.text = arg.into();
                self.ready = false;
                self.quick = None;
                self.hits.clear();
                self.spot.clear();
                self.worker.submit(Work {
                    seq: self.seq,
                    text: self.text.clone(),
                    all: self.all.clone(),
                    config: self.c.clone(),
                    extra: vec![],
                    auto: false,
                    settings: false,
                });
                let (scope, q) = split_query(arg);
                let remote = won_run::search_providers::split(&self.c, arg).is_some();
                let spot = !remote
                    && self.c.on("Spotlight")
                    && self.c.get("Files/Mode") != "off"
                    && match scope {
                        Scope::All => q.chars().count() >= 2,
                        Scope::Files | Scope::Dirs => !q.is_empty(),
                        _ => false,
                    };
                return Ok(
                    json!({"remote":remote,"spot":if spot{q}else{""},"seq":self.seq,"dir":scope==Scope::Dirs}),
                );
            }
            "spot" => {
                let (seq, paths): (u32, Vec<String>) = serde_json::from_str(arg)?;
                if seq != self.seq {
                    return Ok(Value::Null);
                }
                let req = Request::new("", false, &self.c);
                self.spot = paths
                    .into_iter()
                    .filter(|x| req.allowed(x))
                    .take(50)
                    .map(|p| Item {
                        from_everything: true,
                        ..Item::file(&p)
                    })
                    .collect();
            }
            "poll" => {}
            _ => anyhow::bail!("Invalid action"),
        }
        let mut changed = op == "spot";
        let mut note = String::new();
        while let Ok(b) = self.worker.rx.try_recv() {
            if b.seq != self.seq {
                continue;
            }
            note = b.note;
            changed = true;
            self.ready = true;
            if !b.append {
                self.hits.clear();
                self.quick = b.quick
            }
            quick::append(&mut self.hits, self.quick.as_ref(), b.hits);
        }
        if !changed || !self.ready {
            return Ok(Value::Null);
        }
        let mut hits = self.hits.clone();
        quick::append(&mut hits, self.quick.as_ref(), self.spot.clone());
        let quick = self.quick.as_ref().map(|q| {
            let (kind, value) = match q {
                QuickAction::Copy(v) => ("copy", v.as_str()),
                QuickAction::Message(_) => ("error", ""),
                QuickAction::Web(_, v) | QuickAction::Open(v) => ("url", v.as_str()),
                QuickAction::Alias(a) => ("app", a.path.as_str()),
            };
            json!([q.label(), kind, value])
        });
        let rows: Vec<_> = hits
            .iter()
            .map(|x| {
                if x.remote {
                    json!([x.name, "remote", x.path, x.desc])
                } else {
                    json!([x.name, if path_row(x) { "file" } else { "app" }, x.path])
                }
            })
            .collect();
        Ok(
            json!({"note":note,"rows":rows,"quick":quick,"seq":self.seq,"expand":expand_results(&self.text,hits.first())}),
        )
    }
}
thread_local! {
 static STATE:RefCell<Option<Core>>=const{RefCell::new(None)};
 static OUTPUT:RefCell<CString>=RefCell::new(CString::default());
}
#[unsafe(no_mangle)]
unsafe extern "C" fn wr_call(op: *const c_char, arg: *const c_char) -> *const c_char {
    let op = unsafe { CStr::from_ptr(op) }.to_string_lossy();
    let arg = unsafe { CStr::from_ptr(arg) }.to_string_lossy();
    let result = STATE.with_borrow_mut(|s| -> Result<Value> {
        if op == "init" {
            *s = Some(Core::start(PathBuf::from(arg.as_ref()))?)
        }
        s.as_mut()
            .ok_or_else(|| anyhow::anyhow!("Not ready"))?
            .request(&op, &arg)
    });
    let out = result.unwrap_or_else(|e| json!({"error":e.to_string()}));
    OUTPUT.with_borrow_mut(|o| {
        *o = CString::new(out.to_string()).unwrap();
        o.as_ptr()
    })
}
pub fn run() {
    unsafe { wr_main() }
}
