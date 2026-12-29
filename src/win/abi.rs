pub type W = *const u16;
#[repr(C)]
pub struct Host {
    pub ver: u32,
    pub main: unsafe extern "C" fn(isize) -> isize,
    pub exec: unsafe extern "C" fn(isize, W) -> i32,
    pub hint: unsafe extern "C" fn(isize, W, *mut u16, u32) -> i32,
    pub int: unsafe extern "C" fn(isize, W, W, W, i32) -> i32,
    pub log: unsafe extern "C" fn(isize, W),
    pub dir: unsafe extern "C" fn(isize, W, *mut u16, u32),
}
#[repr(C)]
#[derive(Copy, Clone)]
pub struct Command {
    pub id: W,
    pub name: W,
    pub desc: W,
    pub path: W,
    pub args: W,
    pub icon: W,
    pub score: i32,
}
#[repr(C)]
pub struct Api {
    pub ver: u32,
    pub kinds: u32,
    pub name: W,
    pub display: W,
    pub init: Option<unsafe extern "C" fn(*mut Api, *const Host, isize) -> i32>,
    pub apply: Option<unsafe extern "C" fn()>,
    pub show: Option<unsafe extern "C" fn(isize)>,
    pub record: Option<unsafe extern "C" fn(isize, *mut u16, u32) -> i32>,
    pub list: Option<unsafe extern "C" fn(*mut *const Command) -> u32>,
    pub run: Option<unsafe extern "C" fn(W) -> i32>,
    pub stop: Option<unsafe extern "C" fn()>,
    pub version: u32,
    pub query: Option<unsafe extern "C" fn(W, *mut *const Command) -> i32>,
    pub page: Option<unsafe extern "C" fn(isize, *const u32) -> i32>,
}
pub unsafe fn string(s: W) -> String {
    if s.is_null() {
        return String::new();
    }
    let mut n = 0;
    while n < 32768 && *s.add(n) != 0 {
        n += 1
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(s, n))
}
#[allow(dead_code)]
pub unsafe fn copy(s: &str, p: *mut u16, n: u32) {
    if p.is_null() || n == 0 {
        return;
    }
    let mut i = 0;
    for c in s.encode_utf16().take(n as usize - 1) {
        *p.add(i) = c;
        i += 1
    }
    *p.add(i) = 0
}
