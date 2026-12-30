use crate::{
    calc::{Answer, calculate},
    model::{Ini, Item, path_key},
    search::{Scope, split_query},
};
#[derive(Clone, Debug)]
pub enum QuickAction {
    Copy(String),
    Message(&'static str),
    Open(String),
    Web(String, String),
    Alias(Box<Item>),
}
impl QuickAction {
    pub fn label(&self) -> String {
        match self {
            Self::Copy(x) => format!("= {x}    ↵ 复制"),
            Self::Message(x) => x.to_string(),
            Self::Open(x) => format!("打开  {x}"),
            Self::Web(k, _) => format!("网页搜索  {k}"),
            Self::Alias(a) => format!("快捷  {}", a.name),
        }
    }
    pub fn duplicate(&self, x: &Item) -> bool {
        match self {
            Self::Alias(a) => {
                a.stat() == x.stat()
                    || (!a.path.is_empty()
                        && a.args == x.args
                        && path_key(&a.path) == path_key(&x.path))
            }
            Self::Open(url) => x.path == *url,
            _ => false,
        }
    }
}
pub fn exact(a: &Item, q: &str) -> bool {
    !q.is_empty() && a.alias.split('|').any(|s| s.trim().eq_ignore_ascii_case(q))
}
pub fn url(s: &str) -> Option<String> {
    if s.contains(|c: char| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let (scheme, tail) = match s.split_once("://") {
        Some((p, t)) if p.eq_ignore_ascii_case("http") || p.eq_ignore_ascii_case("https") => {
            (Some(p), t)
        }
        Some(_) => return None,
        None => (None, s),
    };
    let authority = tail.split(['/', '?', '#']).next()?;
    let host = if let Some((h, p)) = authority.rsplit_once(':')
        && !authority.ends_with(']')
    {
        if p.parse::<u16>().ok()? == 0 {
            return None;
        }
        h
    } else {
        authority
    };
    let ip = host.parse::<std::net::Ipv4Addr>().is_ok()
        || host
            .strip_prefix('[')
            .and_then(|x| x.strip_suffix(']'))
            .is_some_and(|v| v.parse::<std::net::Ipv6Addr>().is_ok());
    let local = ip || host.eq_ignore_ascii_case("localhost");
    if !local {
        if host.len() > 253
            || host.split('.').any(|x| {
                x.is_empty()
                    || x.len() > 63
                    || x.starts_with('-')
                    || x.ends_with('-')
                    || !x.chars().all(|c| c.is_alphanumeric() || c == '-')
            })
        {
            return None;
        }
        let (_, ext) = host.rsplit_once('.').unwrap_or(("", host));
        if ext.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        if scheme.is_none()
            && (!host.contains('.')
                || !matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "com"
                        | "net"
                        | "org"
                        | "cn"
                        | "io"
                        | "dev"
                        | "ai"
                        | "co"
                        | "me"
                        | "gov"
                        | "edu"
                        | "app"
                        | "xyz"
                        | "info"
                        | "cc"
                        | "local"
                        | "lan"
                        | "tech"
                        | "site"
                        | "uk"
                        | "de"
                        | "jp"
                        | "us"
                        | "tv"
                        | "cloud"
                        | "top"
                        | "香港"
                        | "中国"
                ))
        {
            return None;
        }
    }
    Some(format!(
        "{}://{tail}",
        scheme.unwrap_or(if local { "http" } else { "https" })
    ))
}
fn encode(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char)
        } else {
            write!(out, "%{b:02X}").unwrap()
        }
    }
    out
}
pub fn choose(text: &str, c: &Ini, hits: &mut Vec<Item>) -> Option<QuickAction> {
    let (scope, q) = split_query(text);
    if scope != Scope::All || q.is_empty() {
        return None;
    }
    let action = if let Some(i) = hits.iter().position(|a| exact(a, q)) {
        QuickAction::Alias(Box::new(hits.remove(i)))
    } else if let Some(v) = calculate(q) {
        match v {
            Answer::Value(x) => QuickAction::Copy(x),
            Answer::Error(e) => QuickAction::Message(e),
        }
    } else if let Some((k, term)) = q.split_once(char::is_whitespace) {
        let template = c.at("WebSearch", k);
        let (prefix, _) = template.split_once("{q}")?;
        if !prefix.split_once("://")?.1.contains('/') {
            return None;
        }
        let target = url(&template.replace("{q}", &encode(term.trim())))?;
        QuickAction::Web(q.into(), target)
    } else {
        QuickAction::Open(url(q)?)
    };
    hits.retain(|x| !action.duplicate(x));
    Some(action)
}
/// Merge delayed local, external and Spotlight batches without duplicating the slot.
pub fn append(hits: &mut Vec<Item>, quick: Option<&QuickAction>, mut more: Vec<Item>) {
    if let Some(a) = quick {
        more.retain(|x| !a.duplicate(x));
    }
    crate::model::append_unique(hits, more)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn domains() {
        for (s, out) in [
            ("github.com/a", "https://github.com/a"),
            ("192.168.0.1:8080", "http://192.168.0.1:8080"),
            ("localhost:3000", "http://localhost:3000"),
            ("https://intranet", "https://intranet"),
            ("[::1]:80", "http://[::1]:80"),
        ] {
            assert_eq!(url(s).as_deref(), Some(out))
        }
        for s in [
            "setup.exe",
            "report.xlsx",
            "1.2.3",
            "1.2.3.999",
            "a.com:99999",
            "file:///a",
            "https://",
            "a..com",
            "x@y.com",
            "a b.com",
            "c:\\file.txt",
        ] {
            assert!(url(s).is_none(), "{s}")
        }
    }
    #[test]
    fn web_scope() {
        let c = Ini::parse("[WebSearch]\ng=https://example.com/?q={q}");
        assert!(
            matches!(choose("G 中 +&",&c,&mut vec![]),Some(QuickAction::Web(_,s)) if s=="https://example.com/?q=%E4%B8%AD%20%2B%26")
        );
        for q in [
            "g example",
            "e: 1+1",
            "c: gg",
            "f: a.com",
            "d: 2*3",
            "a: gg",
        ] {
            assert!(choose(q, &Ini::default(), &mut vec![]).is_none())
        }
    }
    #[test]
    fn aliases() {
        let mut a = Item::file("Chrome");
        a.alias = "gg|ff".into();
        let mut v = vec![Item::file("other"), a, Item::file("Chrome")];
        assert!(matches!(
            choose("Gg", &Ini::default(), &mut v),
            Some(QuickAction::Alias(_))
        ));
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].name, "other");
    }
}
