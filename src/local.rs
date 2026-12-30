//! A private directory catalog for removable and non-NTFS roots.
use crate::model::*;
use crate::search::*;
use anyhow::Result;
use goz_core::{index::NTFS_ROOT_FRN, types::Frn, usn::record::*};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::Path;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

struct Tree {
    db: Catalog,
    root: PathBuf,
    ids: HashMap<PathBuf, u64>,
    next: u64,
}
impl Tree {
    fn change(&mut self, p: &Path, initial: bool, stop: &AtomicBool) {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Ok(rel) = p.strip_prefix(&self.root) else {
            return;
        };
        let Some(name) = p.file_name() else { return };
        let Some(&parent) = self.ids.get(rel.parent().unwrap_or(Path::new(""))) else {
            return;
        };
        let meta = p.symlink_metadata().ok().filter(|m| {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                m.file_attributes() & 0x400 == 0
            }
            #[cfg(not(windows))]
            {
                !m.is_symlink()
            }
        });
        let exists = meta.is_some();
        let dir = meta.as_ref().is_some_and(|m| m.is_dir());
        let name = name.to_string_lossy().as_bytes().to_vec();
        let added = !self.ids.contains_key(rel);
        let id = if exists {
            *self.ids.entry(rel.into()).or_insert_with(|| {
                self.next += 1;
                self.next
            })
        } else if let Some(id) = self.ids.remove(rel) {
            id
        } else {
            return;
        };
        let size = meta.as_ref().map(|m| m.len()).filter(|_| !dir);
        if initial {
            insert(&mut self.db.index, id, parent, name, dir, size);
        } else {
            let was_dir = self
                .db
                .index
                .head_of(Frn(id))
                .is_some_and(|i| self.db.index.entry(i).is_dir());
            self.db.apply(&[ParsedUsnRecord {
                major_version: 2,
                frn: Frn(id),
                parent_frn: Frn(parent),
                usn: 0,
                timestamp_ft: 0,
                reason: if exists {
                    USN_REASON_FILE_CREATE
                } else {
                    USN_REASON_FILE_DELETE
                } | USN_REASON_CLOSE,
                attributes: if dir || was_dir { 16 } else { 0 },
                name,
                name_lossy: false,
            }]);
            if let Some(n) = size {
                self.db.index.set_stat(Frn(id), n, 0)
            }
            if !exists && was_dir {
                self.ids.retain(|k, _| !k.starts_with(rel));
            }
        }
        if dir && (initial || added) {
            #[cfg(target_os = "macos")]
            if crate::bundle::package(p) {
                return;
            }
            self.walk(p, initial, stop)
        }
    }
    fn walk(&mut self, p: &Path, initial: bool, stop: &AtomicBool) {
        if let Ok(entries) = p.read_dir() {
            for e in entries.flatten() {
                if stop.load(Ordering::Relaxed) {
                    break;
                }
                self.change(&e.path(), initial, stop);
            }
        }
    }
}
type Trees = Arc<RwLock<Vec<Tree>>>;
pub struct Local {
    trees: Trees,
    stop: Arc<AtomicBool>,
    _watch: RecommendedWatcher,
}
impl Drop for Local {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed)
    }
}
impl Local {
    pub fn start(c: &Ini) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let mut watcher = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
            let _ = tx.send(e);
        })?;
        let mut roots = vec![];
        for s in c
            .get("Files/Roots")
            .split('|')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let p = PathBuf::from(expand(s));
            anyhow::ensure!(p.is_absolute() && p.is_dir(), "目录不可用 {}", p.display());
            #[cfg(unix)]
            let p = p.canonicalize()?;
            if roots.contains(&p) {
                continue;
            }
            if c.on("Files/Live") {
                watcher.watch(&p, RecursiveMode::Recursive)?
            }
            roots.push(p);
        }
        let trees = Trees::default();
        let state = trees.clone();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        std::thread::spawn(move || {
            loop {
                let mut next = vec![];
                for root in &roots {
                    let sep = std::path::MAIN_SEPARATOR;
                    let base = format!("{}{sep}", root.to_string_lossy().trim_end_matches(sep));
                    let mut t = Tree {
                        db: Catalog::new(empty(), base.clone()),
                        root: root.clone(),
                        ids: HashMap::from([(PathBuf::new(), NTFS_ROOT_FRN.0)]),
                        next: 32,
                    };
                    t.walk(root, true, &done);
                    if done.load(Ordering::Relaxed) {
                        return;
                    }
                    t.db = Catalog::new(t.db.index, base);
                    next.push(t);
                }
                *state.write().unwrap() = next;
                loop {
                    let Ok(msg) = rx.recv() else { return };
                    if done.load(Ordering::Relaxed) {
                        return;
                    }
                    let Ok(e) = msg else { break };
                    if e.need_rescan() {
                        break;
                    }
                    if e.kind.is_access() {
                        continue;
                    }
                    let mut trees = state.write().unwrap();
                    for path in e.paths {
                        for t in trees.iter_mut() {
                            t.change(&path, false, &done)
                        }
                    }
                }
            }
        });
        Ok(Self {
            trees,
            stop,
            _watch: watcher,
        })
    }
    pub fn search(&self, q: &Request, out: &mut Reply) -> Result<()> {
        let trees = self.trees.read().unwrap();
        if trees.is_empty() {
            out.state.push_str(" 目录扫描中")
        }
        let mut q = q.clone();
        q.drives.clear();
        for t in trees.iter() {
            t.db.search(&q, out, |path, _, _| Path::new(path).exists())?
        }
        Ok(())
    }
}
