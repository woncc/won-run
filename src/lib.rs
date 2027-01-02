use pinyin::ToPinyinMulti;

pub fn char_initial_options(c: char) -> Vec<char> {
    if c.is_ascii_alphanumeric() {
        return vec![c.to_ascii_lowercase()];
    }
    let mut result = Vec::new();
    if let Some(readings) = c.to_pinyin_multi() {
        for reading in readings {
            if let Some(initial) = reading.plain().chars().next()
                && !result.contains(&initial)
            {
                result.push(initial);
            }
        }
    }
    result
}

pub fn char_to_initial(c: char) -> char {
    if c.is_ascii() {
        return c.to_ascii_lowercase();
    }
    char_initial_options(c)
        .first()
        .copied()
        .unwrap_or(if c <= '\u{ff}' { c } else { '?' })
}
pub fn to_initials(text: &str) -> String {
    text.chars()
        .map(char_to_initial)
        .filter(|&c| c != '?')
        .collect()
}

pub fn build_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut add = |s: String| {
        if !s.is_empty() && s.len() <= 128 && !tokens.contains(&s) {
            tokens.push(s)
        }
    };
    let mut joined = String::new();
    let mut chars = text.chars().peekable();
    while let Some(&first) = chars.peek() {
        let ascii = first.is_ascii_alphanumeric();
        let mut variants = vec![String::new()];
        let mut len = 0;
        while let Some(&c) = chars.peek() {
            if c.is_ascii_alphanumeric() != ascii {
                break;
            }
            let mut opts = if ascii {
                vec![c.to_ascii_lowercase()]
            } else {
                char_initial_options(c)
            };
            if opts.is_empty() {
                chars.next();
                break;
            }
            chars.next();
            joined.push(opts[0]);
            len += 1;
            if len > 128 {
                continue;
            }
            opts.sort_unstable();
            opts.dedup();
            if opts.len() == 1 {
                for s in &mut variants {
                    s.push(opts[0])
                }
            } else {
                variants = variants
                    .iter()
                    .flat_map(|prefix| {
                        opts.iter().map(move |c| {
                            let mut s = prefix.clone();
                            s.push(*c);
                            s
                        })
                    })
                    .take(64)
                    .collect();
            }
        }
        if len <= 128 {
            for s in variants {
                add(s)
            }
        }
    }
    add(joined);
    tokens
}

// Mode 1 is prefix. The upstream custom mode currently uses substring search.
pub fn matches(name: &str, query: &str, mode: i32) -> bool {
    let test = |s: &str, q: &str| {
        if mode == 1 {
            s.starts_with(q)
        } else {
            s.contains(q)
        }
    };
    let mut q = query.to_ascii_lowercase();
    if test(&name.to_ascii_lowercase(), &q) {
        return true;
    }
    q.retain(|c| !matches!(c, ' ' | '\t' | '\u{3000}'));
    q.is_ascii() && build_tokens(name).iter().any(|t| test(t, &q))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn primary_order_and_sorted_variants() {
        assert_eq!(char_initial_options('行'), ['x', 'h']);
        assert_eq!(build_tokens("行"), ["h", "x"]);
        assert_eq!(to_initials("行?😀-Aé"), "x-aé");
    }
    #[test]
    fn cross_segment() {
        assert_eq!(build_tokens("A-A-中文"), ["a", "zw", "aazw"]);
        assert!(matches("报表2024", "B b　2", 1));
    }
    #[test]
    fn literal_and_prefix() {
        assert!(!matches("中国银行", "银行", 1));
        assert!(matches("中国银行", "银行", 2));
        assert!(!matches("中文", "中 文", 0));
    }
    #[test]
    fn empty_and_spaces() {
        assert!(matches("", "", 1));
        assert!(!matches("", " ", 0));
        assert!(matches("中文", "\t", 0));
    }
    #[test]
    fn cap_and_primary_fallback() {
        let tokens = build_tokens(&"行".repeat(7));
        assert_eq!(tokens.len(), 65);
        assert_eq!(tokens[63], "hxxxxxx");
        assert_eq!(tokens[64], "xxxxxxx");
    }
    #[test]
    fn length_limit() {
        assert_eq!(build_tokens(&"中".repeat(128)), ["z".repeat(128)]);
        assert!(build_tokens(&"中".repeat(129)).is_empty());
    }
}
pub mod layout;
pub mod model;

#[cfg(windows)]
pub mod pipe;
pub mod search;
pub mod search_providers;

#[cfg(target_os = "macos")]
pub mod bundle;
pub mod calc;
pub mod keys;
pub mod local;
pub mod quick;
pub mod worker;
