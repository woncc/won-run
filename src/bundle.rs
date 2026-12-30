use crate::model::*;
use std::path::Path;
pub const ROOTS: &str = "/Applications|/System/Applications|~/Applications|/System/Library/CoreServices/Applications|/System/Library/PreferencePanes|/Library/PreferencePanes|~/Library/PreferencePanes";
pub fn package(p: &Path) -> bool {
    p.extension()
        .is_some_and(|v| v.eq_ignore_ascii_case("app") || v.eq_ignore_ascii_case("prefPane"))
}
fn display(p: &Path) -> Option<String> {
    let plist = plist::Value::from_file(p).ok();
    for field in ["CFBundleDisplayName", "CFBundleName"] {
        if let Some(v) = plist
            .as_ref()
            .and_then(|v| v.as_dictionary())
            .and_then(|d| d.get(field))
            .and_then(|v| v.as_string())
            .filter(|v| !v.is_empty() && !v.starts_with('$'))
        {
            return Some(v.to_owned());
        }
    }
    // Text .strings files may be UTF-16 or UTF-8 OpenStep dictionaries.
    let text = read(p).ok()?;
    for field in ["CFBundleDisplayName", "CFBundleName"] {
        for row in text.split(';') {
            if let Some((k, v)) = row.split_once('=')
                && k.trim().trim_matches('"') == field
            {
                return Some(v.trim().trim_matches('"').into());
            }
        }
    }
    None
}
pub fn application(p: &Path) -> Item {
    let stem = p
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let dir = p.join("Contents");
    let mut names = vec![];
    for lang in ["zh-Hans", "zh_CN", "zh", "en", "English"] {
        if let Some(v) = display(&dir.join(format!("Resources/{lang}.lproj/InfoPlist.strings"))) {
            names.push(v)
        }
    }
    if let Some(v) = display(&dir.join("Info.plist")) {
        names.push(v)
    }
    names.push(stem.clone());
    if stem == "Safari" && !names.iter().any(|n| n.contains("浏览器")) {
        names.insert(0, "Safari浏览器".into())
    }
    let name = names.remove(0);
    names.sort();
    names.dedup();
    names.retain(|v| v != &name);
    Item {
        name,
        alias: names.join("|"),
        indexed: true,
        ..Item::file(&p.to_string_lossy())
    }
}
