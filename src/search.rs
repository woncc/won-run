//! Shared by the local directory watcher and the NTFS service.
use crate::model::Ini;
use goz_core::{
    index::{FrnMap, NTFS_ROOT_FRN, VolumeIndex},
    layout::{LayoutFile, LayoutName},
    query::{parse_query, run_query},
    types::{EntryIdx, Frn},
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const SERVICE: &str = "WonRunIndex";
pub const PIPE: &str = r"\\.\pipe\WonRun.Index.v1";

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Scope {
    All,
    Apps,
    Commands,
    Files,
    Dirs,
}
pub fn split_query(s: &str) -> (Scope, &str) {
    let s = s.trim();
    if s.as_bytes().get(1) != Some(&b':') || matches!(s.as_bytes().get(2), Some(b'\\' | b'/')) {
        return (Scope::All, s);
    }
    let scope = match s.as_bytes()[0].to_ascii_lowercase() {
        b'a' => Scope::Apps,
        b'c' => Scope::Commands,
        b'e' | b'f' => Scope::Files,
        b'd' => Scope::Dirs,
        _ => return (Scope::All, s),
    };
    (scope, s[2..].trim())
}
#[derive(Default, Debug, Serialize, Deserialize, Clone)]
pub struct Request {
    pub text: String,
    pub dirs: bool,
    pub no_dirs: bool,
    pub pinyin: bool,
    pub path: bool,
    pub drives: String,
    pub exclude: Vec<String>,
}
impl Request {
    pub fn new(text: &str, dirs: bool, c: &Ini) -> Self {
        Self {
            text: text.into(),
            dirs,
            no_dirs: !c.on("Files/Folders"),
            pinyin: c.on("Files/Pinyin"),
            path: c.on("Files/MatchPath"),
            drives: c.get("Files/Drives").to_ascii_uppercase(),
            exclude: c
                .get("Files/Exclude")
                .split('|')
                .map(|p| p.trim().trim_end_matches(['/', '\\']).to_lowercase())
                .filter(|p| !p.is_empty())
                .collect(),
        }
    }
    pub fn allowed(&self, p: &str) -> bool {
        if self.exclude.is_empty() {
            return true;
        }
        let s = p.to_lowercase();
        !self.exclude.iter().any(|d| {
            s.strip_prefix(d)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '\\']))
        })
    }
}
#[derive(Default, Serialize, Deserialize, Debug)]
pub struct Reply {
    pub paths: Vec<String>,
    pub state: String,
    pub entries: usize,
    pub updated: u64,
    pub bytes: u64,
}
pub fn empty() -> VolumeIndex {
    VolumeIndex::new(NTFS_ROOT_FRN, FrnMap::sparse())
}
pub fn insert(
    index: &mut VolumeIndex,
    id: u64,
    parent: u64,
    name: Vec<u8>,
    dir: bool,
    size: Option<u64>,
) {
    let file = LayoutFile {
        frn: Frn(id),
        attributes: if dir { 16 } else { 0 },
        size,
        names: vec![LayoutName {
            parent_frn: Frn(parent),
            name_lossy: std::str::from_utf8(&name).is_err(),
            name,
            dos_only: false,
        }],
        ..Default::default()
    };
    // insert_layout rewrites the sole existing name. A snapshot carries
    // one row per hard link, so additional names must be appended instead.
    if !dir && index.head_of(file.frn).is_some() {
        index.enrich(&file)
    } else {
        index.insert_layout(&file)
    }
}

pub struct Catalog {
    pub index: VolumeIndex,
    pub root: String,
    pub updated: u64,
    pub bytes: u64,
    pub restored: bool,
    phonetic: HashMap<EntryIdx, String>,
}
impl Catalog {
    pub fn new(mut index: VolumeIndex, root: String) -> Self {
        index.optimize_storage();
        let mut db = Self {
            index,
            root,
            updated: crate::model::timestamp(),
            bytes: 0,
            restored: false,
            phonetic: HashMap::new(),
        };
        for i in db.index.live_entries() {
            if let Some(s) = sounds(&db.index.entry(i).name()) {
                db.phonetic.insert(i, s);
            }
        }
        db
    }
    pub fn apply(
        &mut self,
        records: &[goz_core::usn::record::ParsedUsnRecord],
    ) -> goz_core::index::ApplyOutcome {
        for r in records {
            if let Some(i) = self.index.head_of(r.frn) {
                self.phonetic.remove(&i);
            }
        }
        let result = self.index.apply_batch(records);
        for r in records {
            if let Some(i) = self.index.head_of(r.frn)
                && let Some(s) = sounds(&self.index.entry(i).name())
            {
                self.phonetic.insert(i, s);
            }
        }
        if result.wants_merge
            && let Some(plan) = self.index.plan_name_merge()
        {
            self.index.install_name_merge(plan);
        }
        if result.wants_compact
            && let Some(plan) = self.index.plan_compaction()
        {
            self.index.apply_compaction(plan);
        }
        self.updated = crate::model::timestamp();
        result
    }
    pub fn search(
        &self,
        q: &Request,
        out: &mut Reply,
        mut readable: impl FnMut(&str, u64, bool) -> bool,
    ) -> anyhow::Result<()> {
        if !q.drives.is_empty() && !q.drives.contains(&self.root[..1]) {
            return Ok(());
        }
        out.entries += self.index.len();
        out.updated = out.updated.max(self.updated);
        out.bytes += self.bytes;
        if q.text.is_empty() || out.paths.len() >= 50 {
            return Ok(());
        }
        let text = format!(
            "{}{}{}",
            if q.dirs {
                "folder: "
            } else if q.no_dirs {
                "file: "
            } else {
                ""
            },
            if q.path { "matchpath: " } else { "" },
            q.text
        );
        let parsed = parse_query(&text)?;
        let mut add = |idx: EntryIdx, path: &[u8]| {
            let Ok(relative) = std::str::from_utf8(path) else {
                return false;
            };
            let mut path = format!("{}{relative}", self.root);
            if self.root.starts_with('/') {
                path = path.replace('\\', "/");
            }
            let e = self.index.entry(idx);
            if q.allowed(&path)
                && !out.paths.contains(&path)
                && readable(&path, e.frn().0, e.is_dir())
            {
                out.paths.push(path);
            }
            out.paths.len() >= 50
        };
        let mut offset = 0;
        loop {
            let page = run_query(
                &self.index,
                &self.root,
                &parsed,
                None,
                Default::default(),
                offset,
                Some(80),
            );
            for hit in &page.hits {
                if add(hit.idx, &hit.path) {
                    return Ok(());
                }
            }
            offset += page.hits.len() as u32;
            if page.hits.is_empty() || u64::from(offset) >= page.total || offset >= 800 {
                break;
            }
        }
        if q.pinyin
            && q.text.len() >= 2
            && q.text
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b' ')
        {
            let key = q.text.to_ascii_lowercase().replace(' ', "");
            let mut path = Vec::new();
            for (&i, tokens) in &self.phonetic {
                if !tokens.contains(&key) {
                    continue;
                }
                let e = self.index.entry(i);
                if (q.dirs && !e.is_dir()) || (!q.dirs && q.no_dirs && e.is_dir()) {
                    continue;
                }
                path.clear();
                self.index.path_of(i, &mut path);
                if add(i, &path) {
                    break;
                }
            }
        }
        Ok(())
    }
}
fn sounds(name: &[u8]) -> Option<String> {
    if name.is_ascii() {
        return None;
    }
    let name = std::str::from_utf8(name).ok()?;
    if !name.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c)) {
        return None;
    }
    Some(crate::model::keywords(&crate::model::Item {
        name: name.into(),
        ..Default::default()
    }))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshot_preserves_hard_links() {
        let mut index = empty();
        for name in ["one.txt", "two.txt"] {
            insert(
                &mut index,
                42,
                NTFS_ROOT_FRN.0,
                name.as_bytes().to_vec(),
                false,
                Some(200),
            )
        }
        let db = Catalog::new(index, "C:\\".into());
        let mut reply = Reply::default();
        db.search(
            &Request::new("*.txt", false, &Ini::config("")),
            &mut reply,
            |_, id, _| id == 42,
        )
        .unwrap();
        assert_eq!(reply.paths, [r"C:\one.txt", r"C:\two.txt"]);
    }
    #[test]
    fn prefix_and_drive() {
        for p in [r"C:\foo", r"D:\项目", r"E:/tmp"] {
            assert_eq!(split_query(p), (Scope::All, p))
        }
        assert_eq!(split_query("d: 报价"), (Scope::Dirs, "报价"));
        assert_eq!(
            split_query("e: ext:docx;xlsx"),
            (Scope::Files, "ext:docx;xlsx")
        );
    }
    #[test]
    fn names_filters_and_visibility() -> anyhow::Result<()> {
        let mut i = empty();
        insert(
            &mut i,
            100,
            NTFS_ROOT_FRN.0,
            "项目".as_bytes().to_vec(),
            true,
            None,
        );
        insert(
            &mut i,
            101,
            100,
            "报价单.pdf".as_bytes().to_vec(),
            false,
            Some(200_000_000),
        );
        let db = Catalog::new(i, "D:\\".into());
        for term in [
            "报价单",
            "bjd",
            "baojiadan",
            "*.pdf",
            "ext:docx;pdf",
            "size:>100mb",
            r"D:\项目\报价",
        ] {
            let mut q = Request::new(term, false, &Ini::config(""));
            let mut r = Reply::default();
            db.search(&q, &mut r, |_, _, _| false)?;
            assert!(r.paths.is_empty());
            db.search(&q, &mut r, |_, _, _| true)?;
            assert_eq!(r.paths, [r"D:\项目\报价单.pdf"], "{term}");
            q.exclude.push(r"d:\项目".into());
            let mut r = Reply::default();
            db.search(&q, &mut r, |_, _, _| true)?;
            assert!(r.paths.is_empty())
        }
        Ok(())
    }
}
