#![cfg(windows)]
#![allow(unsafe_op_in_unsafe_fn)]
use windows_sys::Win32::Foundation::*;
include!("../shared.rs");
use std::{fs, time::Instant};
use windows_sys::Win32::{
    Graphics::Gdi::*,
    System::{LibraryLoader::*, Threading::*},
    UI::Input::KeyboardAndMouse::*,
};
const NAME: &str = "gesture";
const DISPLAY: &str = "鼠标手势";
const KINDS: u32 = 2 | 16;
const RECORD: Option<unsafe extern "C" fn(isize, *mut u16, u32) -> i32> = Some(record);
const LIST: Option<unsafe extern "C" fn(*mut *const Command) -> u32> = None;
const RUN: Option<unsafe extern "C" fn(W) -> i32> = None;
const QUERY: Option<unsafe extern "C" fn(W, *mut *const Command) -> i32> = None;
const DEFAULT: &str = "[gesture]\r\nEnable=0\r\nButton=0\r\nModifier=0\r\nMinDistance=20\r\nTimeoutMs=3000\r\nShowTrail=1\r\nTrailWidth=3\r\nTrailColor=167DE5\r\nMatchMode=0\r\nInMainWindow=0\r\n[gesture_rules]\r\nMode=0\r\nCount=0\r\n";
#[derive(Default)]
struct State {
    hook: isize,
    config: String,
    start: Option<Instant>,
    pos: (i32, i32),
    seq: String,
    trail: Vec<isize>,
    recording: bool,
    done: bool,
}
thread_local! {static STATE:RefCell<State>=RefCell::new(State::default());}
fn get<'a>(s: &'a str, sec: &str, k: &str) -> Option<&'a str> {
    let mut active = false;
    for line in s.lines().map(str::trim) {
        if line.starts_with('[') {
            active = line.trim_matches(['[', ']']).eq_ignore_ascii_case(sec)
        } else if active {
            if let Some((name, val)) = line.split_once('=') {
                if name.trim().eq_ignore_ascii_case(k) {
                    return Some(val.trim());
                }
            }
        }
    }
    None
}
fn matches(p: &str, s: &str) -> bool {
    p.is_empty()
        || glob::Pattern::new(&p.to_lowercase()).is_ok_and(|x| x.matches(&s.to_lowercase()))
}
unsafe fn allowed(s: &State) -> bool {
    if s.recording {
        return true;
    }
    let h = GetForegroundWindow();
    let (api, ctx) = host();
    if h == (api.main)(ctx) && s.num("InMainWindow", 0) == 0 {
        return false;
    }
    let modifier = s.num("Modifier", 0);
    let vk = [0, 17, 18, 16, 91, 1, 4, 5, 6][modifier.clamp(0, 8) as usize];
    let pressed = vk != 0 && GetAsyncKeyState(vk) < 0;
    if modifier != 0 && !pressed {
        return false;
    }
    let mut pid = 0;
    GetWindowThreadProcessId(h, &mut pid);
    let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if proc == 0 {
        return false;
    }
    use windows_sys::Win32::Security::*;
    let mut token = 0;
    if OpenProcessToken(proc, TOKEN_QUERY, &mut token) != 0 {
        let mut el: TOKEN_ELEVATION = zeroed();
        let mut size = 0;
        GetTokenInformation(
            token,
            TokenElevation,
            (&mut el as *mut TOKEN_ELEVATION).cast(),
            4,
            &mut size,
        );
        CloseHandle(token);
        if el.TokenIsElevated != 0 {
            CloseHandle(proc);
            return false;
        }
    }
    let mut path = [0; 1024];
    let mut len = 1024;
    QueryFullProcessImageNameW(proc, 0, path.as_mut_ptr(), &mut len);
    CloseHandle(proc);
    let p = string(path.as_ptr());
    let exe = p.rsplit('\\').next().unwrap_or("");
    let mut cls = [0; 256];
    let mut text = [0; 1024];
    GetClassNameW(h, cls.as_mut_ptr(), 256);
    GetWindowTextW(h, text.as_mut_ptr(), 1024);
    let rules = |k: &str| get(&s.config, "gesture_rules", k).unwrap_or("");
    let count = rules("Count").parse::<usize>().unwrap_or(0).min(256);
    if count == 0
        && get(&s.config, "gesture", "Blacklist").is_some_and(|s| {
            s.split([';', ','])
                .any(|v| !v.is_empty() && matches(v, exe))
        })
    {
        return false;
    }
    for i in 0..count {
        let line = rules(&i.to_string());
        let f: Vec<_> = line.split('|').collect();
        if f.len() == 5
            && f[4] == "1"
            && matches(f[0], exe)
            && matches(f[1], &string(cls.as_ptr()))
            && matches(&format!("*{}*", f[2]), &string(text.as_ptr()))
        {
            return f[3] == "2" || (f[3] == "1" && pressed);
        }
    }
    rules("Mode") != "1"
}
impl State {
    fn num(&self, k: &str, d: i32) -> i32 {
        get(&self.config, "gesture", k)
            .and_then(|s| s.parse().ok())
            .unwrap_or(d)
    }
    unsafe fn reset(&mut self) {
        self.start = None;
        for h in self.trail.drain(..) {
            DestroyWindow(h);
        }
    }
    unsafe fn stroke(&mut self, x: i32, y: i32) {
        let (dx, dy) = (x - self.pos.0, y - self.pos.1);
        if dx.abs().max(dy.abs()) < self.num("MinDistance", 20).clamp(4, 200) {
            return;
        }
        let dir = if dx.abs() > dy.abs() {
            if dx > 0 { 'R' } else { 'L' }
        } else if dy > 0 {
            'D'
        } else {
            'U'
        };
        if !self.seq.ends_with(dir) && self.seq.len() < 8 {
            self.seq.push(dir)
        }
        if self.num("ShowTrail", 1) != 0 && self.trail.len() < 250 {
            let width = self.num("TrailWidth", 3).clamp(1, 12);
            let (left, top, sx, sy) = if dx.abs() > dy.abs() {
                (x.min(self.pos.0), self.pos.1, dx.abs(), width)
            } else {
                (self.pos.0, y.min(self.pos.1), width, dy.abs())
            };
            let h = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_TRANSPARENT,
                w("STATIC").as_ptr(),
                null(),
                WS_POPUP | WS_VISIBLE,
                left,
                top,
                sx,
                sy,
                0,
                0,
                0,
                null(),
            );
            if h != 0 {
                let color = u32::from_str_radix(
                    get(&self.config, "gesture", "TrailColor")
                        .unwrap_or("167DE5")
                        .trim_start_matches('#'),
                    16,
                )
                .unwrap_or(0x167de5);
                let dc = GetDC(h);
                let brush = CreateSolidBrush(color.swap_bytes() >> 8);
                FillRect(
                    dc,
                    &RECT {
                        left: 0,
                        top: 0,
                        right: sx,
                        bottom: sy,
                    },
                    brush,
                );
                DeleteObject(brush);
                ReleaseDC(h, dc);
                self.trail.push(h)
            }
        }
        self.pos = (x, y)
    }
}
unsafe extern "system" fn hook(n: i32, a: usize, b: isize) -> isize {
    if n < 0 || b == 0 {
        return CallNextHookEx(0, n, a, b);
    }
    let e = &*(b as *const MSLLHOOKSTRUCT);
    if e.dwExtraInfo == 0x414c4d47 {
        return CallNextHookEx(0, n, a, b);
    }
    let consume = STATE.with(|state| {
        let Ok(mut s) = state.try_borrow_mut() else {
            return false;
        };
        let (down, up, fd, fu) = [
            (
                WM_RBUTTONDOWN,
                WM_RBUTTONUP,
                MOUSEEVENTF_RIGHTDOWN,
                MOUSEEVENTF_RIGHTUP,
            ),
            (
                WM_MBUTTONDOWN,
                WM_MBUTTONUP,
                MOUSEEVENTF_MIDDLEDOWN,
                MOUSEEVENTF_MIDDLEUP,
            ),
            (
                WM_LBUTTONDOWN,
                WM_LBUTTONUP,
                MOUSEEVENTF_LEFTDOWN,
                MOUSEEVENTF_LEFTUP,
            ),
        ][s.num("Button", 0).clamp(0, 2) as usize];
        if a as u32 == down && allowed(&s) {
            s.reset();
            s.seq.clear();
            s.start = Some(Instant::now());
            s.pos = (e.pt.x, e.pt.y);
            return true;
        }
        if let Some(start) = s.start {
            let ms = s.num("TimeoutMs", 3000);
            let timeout = ms > 0 && start.elapsed().as_millis() > ms as u128;
            if a as u32 == WM_MOUSEMOVE && !timeout {
                s.stroke(e.pt.x, e.pt.y)
            }
            if a as u32 == up {
                s.reset();
                if timeout {
                    s.seq.clear()
                }
                if s.recording {
                    s.done = true
                } else if s.seq.is_empty() {
                    mouse_event(fd, 0, 0, 0, 0x414c4d47);
                    mouse_event(fu, 0, 0, 0, 0x414c4d47)
                } else {
                    let (api, h) = host();
                    (api.exec)(h, w(&s.seq).as_ptr());
                }
                return true;
            }
        }
        false
    });
    if consume {
        1
    } else {
        CallNextHookEx(0, n, a, b)
    }
}
unsafe extern "C" fn stop() {
    STATE.with_borrow_mut(|s| {
        if s.hook != 0 {
            UnhookWindowsHookEx(s.hook);
            s.hook = 0
        }
        s.reset()
    })
}
unsafe extern "C" fn apply() {
    stop();
    let mut config = CONFIG.with_borrow(|p| fs::read_to_string(p).unwrap_or_default());
    if config.is_empty() {
        let old = fs::read_to_string("config/WonRun.ini").unwrap_or_default();
        let mut copy = false;
        for line in old.lines() {
            if line.starts_with('[') {
                copy = matches!(
                    line.to_lowercase().as_str(),
                    "[gesture]" | "[gesture_rules]"
                )
            }
            if copy {
                config += line;
                config += "\r\n"
            }
        }
        if config.is_empty() {
            config = DEFAULT.to_owned()
        } else {
            CONFIG.with_borrow(|p| {
                let _ = fs::write(p, &config);
            });
        }
    }
    STATE.with_borrow_mut(|s| {
        s.config = config;
        if s.num("Enable", 0) != 0 || s.recording {
            let mut module = 0;
            GetModuleHandleExW(
                GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                    | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                hook as *const () as *const u16,
                &mut module,
            );
            s.hook = SetWindowsHookExW(WH_MOUSE_LL, Some(hook), module, 0);
        }
    })
}
unsafe extern "C" fn record(parent: isize, out: *mut u16, n: u32) -> i32 {
    STATE.with_borrow_mut(|s| {
        s.recording = true;
        s.done = false;
        s.seq.clear()
    });
    apply();
    SetWindowTextW(parent, w("按住触发键拖动，松开完成 • Esc 取消").as_ptr());
    let start = Instant::now();
    while start.elapsed().as_secs() < 15 && STATE.with_borrow(|s| s.hook != 0 && !s.done) {
        if GetAsyncKeyState(27) < 0 {
            break;
        }
        let mut m = zeroed();
        while PeekMessageW(&mut m, 0, 0, 0, PM_REMOVE) != 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        Sleep(12)
    }
    let result = STATE.with_borrow_mut(|s| {
        s.recording = false;
        if s.done && !s.seq.is_empty() {
            copy(&s.seq, out, n);
            1
        } else {
            0
        }
    });
    SetWindowTextW(parent, w("WonRun · 命令属性").as_ptr());
    apply();
    result
}
unsafe extern "system" fn handler(
    h: isize,
    m: u32,
    a: usize,
    _b: isize,
    id: usize,
    _: usize,
) -> isize {
    if m == WM_COMMAND && a == 54 {
        let edit = GetDlgItem(h, 53);
        let mut buf = vec![0; GetWindowTextLengthW(edit) as usize + 1];
        GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
        if CONFIG.with_borrow(|p| fs::write(p, string(buf.as_ptr())).is_ok()) {
            apply()
        }
    }
    if m == WM_NCDESTROY {
        RemoveWindowSubclass(h, Some(handler), id);
    }
    DefSubclassProc(h, m, a, _b)
}
unsafe extern "C" fn page(h: isize, _: *const u32) -> i32 {
    child(
        h,
        "STATIC",
        "Enable=1 启用手势    Button  0 右键 / 1 中键 / 2 左键",
        0,
        4,
        24,
        0,
    );
    child(
        h,
        "EDIT",
        &STATE.with_borrow(|s| s.config.clone()),
        53,
        33,
        275,
        WS_VSCROLL | WS_BORDER | (ES_MULTILINE | ES_AUTOVSCROLL) as u32,
    );
    child(h, "BUTTON", "保存并应用", 54, 318, 34, 0);
    SetWindowSubclass(h, Some(handler), 1, 0)
}
