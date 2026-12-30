pub fn key(s: &str) -> Option<(u32, Key)> {
    let s = s.to_ascii_uppercase();
    let mut a: Vec<_> = s
        .split(['+', '-'])
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .take(8)
        .collect();
    let k = a.pop()?;
    let mut m = 0;
    for x in a {
        m |= match x {
            "CTRL" | "C" | "CONTROL" => 2,
            "OPTION" | "A" | "ALT" => 1,
            "CMD" | "WIN" | "W" | "M" => 8,
            "SHIFT" | "S" => 4,
            _ => return None,
        }
    }
    Some((
        m,
        match k {
            "SPACE" => Key::Space,
            "ENTER" | "RETURN" => Key::Enter,
            "ESC" | "ESCAPE" => Key::Escape,
            "TAB" => Key::Tab,
            "BACK" | "BACKSPACE" => Key::Backspace,
            "DEL" | "DELETE" => Key::Delete,
            "HOME" => Key::Home,
            "END" => Key::End,
            "PAGEUP" | "PGUP" => Key::PageUp,
            "PAGEDOWN" | "PGDN" => Key::PageDown,
            "LEFT" | "←" => Key::Left,
            "UP" | "↑" => Key::Up,
            "RIGHT" | "→" => Key::Right,
            "DOWN" | "↓" => Key::Down,
            "INS" | "INSERT" => Key::Insert,
            "SNAPSHOT" | "PRINTSCREEN" => Key::Print,
            "PAUSE" => Key::Pause,
            "NUMLOCK" => Key::NumLock,
            "CAPSLOCK" => Key::CapsLock,
            x if x.len() == 1 && x.as_bytes()[0].is_ascii_alphanumeric() => {
                Key::Char(x.as_bytes()[0])
            }
            x if x.starts_with('F') => {
                Key::Function(x[1..].parse().ok().filter(|n| (1..=24).contains(n))?)
            }
            x if x.starts_with("NUMPAD") => Key::Pad(x[6..].parse().ok().filter(|n| *n < 10)?),
            x => Key::Raw(x.strip_prefix("KEY")?.parse().ok()?),
        },
    ))
}
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Key {
    Space,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Up,
    Right,
    Down,
    Insert,
    Print,
    Pause,
    NumLock,
    CapsLock,
    Char(u8),
    Function(u8),
    Pad(u8),
    Raw(u32),
}
pub fn win_key(s: &str) -> Option<(u32, u32)> {
    let (m, k) = key(s)?;
    Some((
        m,
        match k {
            Key::Space => 32,
            Key::Enter => 13,
            Key::Escape => 27,
            Key::Tab => 9,
            Key::Backspace => 8,
            Key::Delete => 46,
            Key::Home => 36,
            Key::End => 35,
            Key::PageUp => 33,
            Key::PageDown => 34,
            Key::Left => 37,
            Key::Up => 38,
            Key::Right => 39,
            Key::Down => 40,
            Key::Insert => 45,
            Key::Print => 44,
            Key::Pause => 19,
            Key::NumLock => 144,
            Key::CapsLock => 20,
            Key::Char(v) => v as u32,
            Key::Function(v) => 111 + v as u32,
            Key::Pad(v) => 96 + v as u32,
            Key::Raw(v) => v,
        },
    ))
}
pub fn mac_key(s: &str) -> Option<(u32, u32)> {
    let (m, k) = key(s)?;
    Some((
        m,
        match k {
            Key::Space => 49,
            Key::Enter => 36,
            Key::Escape => 53,
            Key::Tab => 48,
            Key::Backspace => 51,
            Key::Delete => 117,
            Key::Home => 115,
            Key::End => 119,
            Key::PageUp => 116,
            Key::PageDown => 121,
            Key::Left => 123,
            Key::Up => 126,
            Key::Right => 124,
            Key::Down => 125,
            Key::Insert => 114,
            Key::Print => 105,
            Key::Pause => 113,
            Key::NumLock => 71,
            Key::CapsLock => 57,
            Key::Char(v) => [
                0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13,
                7, 16, 6, 29, 18, 19, 20, 21, 23, 22, 26, 28, 25,
            ][b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
                .iter()
                .position(|&x| x == v)?],
            Key::Function(v) => *[
                122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79,
                80, 90,
            ]
            .get(v as usize - 1)?,
            Key::Pad(v) => [82, 83, 84, 85, 86, 87, 88, 89, 91, 92][v as usize],
            Key::Raw(_) => return None,
        },
    ))
}
