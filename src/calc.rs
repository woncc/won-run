//! Decimal expression grammar. No script evaluation, variables or implicit multiplication.
use rust_decimal::Decimal;
#[derive(Debug, PartialEq)]
pub enum Answer {
    Value(String),
    Error(&'static str),
}
type Eval = Result<Decimal, &'static str>;
const RANGE: &str = "超出计算范围";
struct Parser<'a>(&'a [u8]);
impl Parser<'_> {
    fn eat(&mut self, c: u8) -> bool {
        if self.0.first() == Some(&c) {
            self.0 = &self.0[1..];
            true
        } else {
            false
        }
    }
    fn expr(&mut self, min: u8, depth: u8) -> Eval {
        if depth > 40 {
            return Err("表达式过深");
        }
        let mut a = if self.eat(b'(') {
            let x = self.expr(0, depth + 1)?;
            if !self.eat(b')') {
                return Err("");
            }
            x
        } else if self.eat(b'-') {
            -self.expr(3, depth + 1)?
        } else if self.eat(b'+') {
            self.expr(3, depth + 1)?
        } else {
            let n = self
                .0
                .iter()
                .take_while(|&&x| x.is_ascii_digit() || x == b'.')
                .count();
            let s = std::str::from_utf8(&self.0[..n]).unwrap();
            if n == 0 || s.ends_with('.') || s.matches('.').count() > 1 {
                return Err("");
            }
            self.0 = &self.0[n..];
            Decimal::from_str_exact(s).map_err(|_| RANGE)?
        };
        if self.eat(b'%') {
            a = a.checked_div(Decimal::ONE_HUNDRED).ok_or(RANGE)?
        }
        while let Some(&op) = self.0.first() {
            let prec = match op {
                b'+' | b'-' => 1,
                b'*' | b'/' => 2,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.0 = &self.0[1..];
            let b = self.expr(prec + 1, depth + 1)?;
            a = match op {
                b'+' => a.checked_add(b),
                b'-' => a.checked_sub(b),
                b'*' => a.checked_mul(b),
                _ if b.is_zero() => return Err("除数不能为零"),
                _ => a.checked_div(b),
            }
            .ok_or(RANGE)?;
        }
        Ok(a)
    }
}
pub fn calculate(input: &str) -> Option<Answer> {
    if input.len() > 768
        || !input.starts_with(|c: char| {
            c.is_ascii_digit() || "=＝(（-−－+.＋０１２３４５６７８９".contains(c)
        })
    {
        return None;
    }
    let mut buf = String::new();
    for ch in input.chars() {
        let c = match ch {
            '！'..='～' => char::from_u32(ch as u32 - 0xfee0)?,
            '×' => '*',
            '÷' => '/',
            '−' => '-',
            _ => ch,
        };
        if !c.is_whitespace() {
            if !c.is_ascii_digit() && !"=.+-*/()%".contains(c) {
                return None;
            }
            buf.push(c)
        }
    }
    let forced = buf.starts_with('=');
    let s = buf.strip_prefix('=').unwrap_or(&buf);
    if !forced {
        if !s.contains(['+', '-', '*', '/', '%'])
            || s.starts_with(['-', '+']) && !s[1..].contains(['+', '-', '*', '/', '%'])
        {
            return None;
        }
        for sep in ['-', '/'] {
            let fields: Vec<_> = s.split(sep).collect();
            if let [year, month, day] = fields.as_slice()
                && year.len() == 4
                && [month, day]
                    .iter()
                    .all(|x| (1..=2).contains(&x.len()) && x.bytes().all(|b| b.is_ascii_digit()))
            {
                return None;
            }
        }
    }
    if s.ends_with(['+', '-', '*', '/', '(']) {
        return None;
    }
    let mut p = Parser(s.as_bytes());
    match p.expr(0, 0) {
        Ok(n) if p.0.is_empty() => Some(Answer::Value(n.round_dp(16).normalize().to_string())),
        Err(e) if !e.is_empty() => Some(Answer::Error(e)),
        _ => None,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arithmetic() {
        for (q, v) in [
            ("0.1+0.2", "0.3"),
            ("1+2*3", "7"),
            ("（１２＋３）×２÷５", "6"),
            ("10%", "0.1"),
            ("100+10%", "100.1"),
            ("-2*-3", "6"),
            ("8/4/2", "1"),
            ("=2026-12-30", "1984"),
            ("=123", "123"),
            ("-.5+1", "0.5"),
            ("3*(2-5)", "-9"),
        ] {
            assert_eq!(calculate(q), Some(Answer::Value(v.into())), "{q}")
        }
    }
    #[test]
    fn silence() {
        for q in [
            "2026",
            "-12",
            "2026-12-30",
            "2026/1/2",
            "123+",
            "123+(",
            "1.2.3",
            "report.xlsx",
            "setup.exe",
            "1.2.3+1",
            "192.0.2.10",
            "e: 1+2",
            "1+2)",
            "1+foo()",
        ] {
            assert_eq!(calculate(q), None, "{q}")
        }
    }
    #[test]
    fn errors() {
        for q in ["1/0", "5/(2-2)", "9999999999999999999999999999999999+1"] {
            assert!(matches!(calculate(q), Some(Answer::Error(_))))
        }
    }
}
