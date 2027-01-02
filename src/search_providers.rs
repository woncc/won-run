//! Opt-in JSON providers. Only explicitly prefixed input leaves the machine.
use crate::{
    model::{Ini, Item},
    quick,
};
use serde::Deserialize;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
};

pub fn split<'a>(cfg: &'a Ini, text: &'a str) -> Option<(&'a str, &'a str)> {
    let (key, term) = text.split_once(' ')?;
    let endpoints = cfg.at("search_providers", key);
    (!key.is_empty() && !endpoints.is_empty()).then_some((endpoints, term.trim()))
}

#[derive(Deserialize)]
struct Reply {
    results: Vec<Row>,
}
#[derive(Deserialize)]
struct Row {
    title: String,
    project: Option<String>,
    tier: Option<u32>,
    heading: Option<String>,
    snippet: String,
    doc_url: String,
}

fn clean(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

fn decode(bytes: &[u8], origin: &str) -> Option<Vec<Item>> {
    let response: Reply = serde_json::from_slice(bytes).ok()?;
    response
        .results
        .into_iter()
        .take(8)
        .map(|r| {
            let path = &r.doc_url;
            // Results stay on the responding server, including when using the secondary.
            if !path.starts_with('/')
                || path.starts_with("//")
                || path.contains(|c: char| c == '\\' || c.is_control() || c.is_whitespace())
            {
                return None;
            }
            let mut parts = Vec::new();
            if let Some(p) = r.project.filter(|v| !v.trim().is_empty()) {
                parts.push(clean(&p))
            }
            if let Some(n) = r.tier {
                parts.push(format!("Tier {n}"))
            }
            let mut name = if parts.is_empty() {
                String::new()
            } else {
                format!("[{}] ", parts.join(" · "))
            };
            let title = clean(&r.title);
            name.push_str(&title);
            if let Some(h) = r
                .heading
                .map(|v| clean(&v))
                .filter(|h| !h.is_empty() && *h != title)
            {
                name.push_str(" › ");
                name.push_str(&h);
            }
            Some(Item {
                remote: true,
                name,
                desc: clean(&r.snippet),
                path: format!("{origin}{path}"),
                ..Item::default()
            })
        })
        .collect()
}

fn fetch(endpoint: &str, term: &str) -> Option<Vec<Item>> {
    let url = quick::url(endpoint)?;
    if url != endpoint || url.contains('#') {
        return None;
    }
    let (scheme, tail) = url.split_once("://")?;
    let host = tail.split(['/', '?']).next()?;
    let origin = format!("{scheme}://{host}");
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let root = std::path::PathBuf::from(std::env::var_os("SystemRoot")?);
        let mut c = Command::new(root.join("System32/curl.exe"));
        c.creation_flags(0x08000000);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = Command::new("/usr/bin/curl");
    // Use the platform client on demand. No background runtime, proxy or query in argv.
    const MAX: u64 = 512 * 1024;
    let mut child = cmd
        .args([
            "-q",
            "-g",
            "-fsS",
            "--noproxy",
            "*",
            "--proto",
            "=http,https",
            "--max-time",
            "0.8",
            "--get",
            "--data-urlencode",
            "q@-",
            "--data",
            "limit=8",
            "--url",
            &url,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut bytes = Vec::new();
    let wrote = child.stdin.take()?.write_all(term.as_bytes()).is_ok();
    let read = child
        .stdout
        .take()?
        .take(MAX + 1)
        .read_to_end(&mut bytes)
        .is_ok();
    if !child.wait().ok()?.success() || !wrote || !read || bytes.len() as u64 > MAX {
        return None;
    }
    decode(&bytes, &origin)
}

pub fn search(endpoints: &str, term: &str, stale: impl Fn() -> bool) -> Option<Vec<Item>> {
    if term.is_empty() {
        return Some(vec![]);
    }
    if term.len() > 4096 {
        return None;
    }
    for endpoint in endpoints.split('|').take(2) {
        if stale() {
            return None;
        }
        if let Some(result) = fetch(endpoint.trim(), term) {
            return Some(result);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_prefix_and_same_origin_only() {
        let cfg = Ini::parse("[search_providers]\ndocs=https://example.org/search");
        for s in ["docs", "docsx apple", "other docs apple", " docs apple"] {
            assert_eq!(split(&cfg, s), None)
        }
        assert_eq!(split(&cfg, "docs  茶 叶 ").unwrap().1, "茶 叶");
        let data = |path: &str| {
            serde_json::to_vec(&serde_json::json!({"results":[{"title":"Page","heading":"Setup","snippet":"a\n b","project":"Demo","tier":2,"doc_url":path}]})).unwrap()
        };
        for bad in [
            "//other.example.org/",
            "/\\other",
            "file:///tmp/x",
            "https://example.org/",
        ] {
            assert!(decode(&data(bad), "https://example.org").is_none())
        }
        let row = decode(&data("/docs/a#b"), "https://example.org")
            .unwrap()
            .remove(0);
        assert_eq!(row.path, "https://example.org/docs/a#b");
        assert_eq!(row.desc, "a b");
        assert_eq!(row.name, "[Demo · Tier 2] Page › Setup");
    }
}
