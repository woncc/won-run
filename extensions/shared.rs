#[path = "../src/win/abi.rs"]
mod abi;
use abi::*;
use std::{cell::RefCell, mem::zeroed, ptr::null};
use windows_sys::Win32::UI::{Shell::*, WindowsAndMessaging::*};
fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn literal(s: &str) -> W {
    Box::leak(w(s).into_boxed_slice()).as_ptr()
}
thread_local! {
static OWNER:std::cell::Cell<(*const Host,isize)>=std::cell::Cell::new((null(),0));
static CONFIG:RefCell<String>=RefCell::new(String::new());
}
unsafe fn host() -> (&'static Host, isize) {
    let (p, h) = OWNER.get();
    (&*p, h)
}
unsafe extern "C" fn init(_: *mut Api, api: *const Host, h: isize) -> i32 {
    if api.is_null() || (*api).ver != 3 {
        return 0;
    }
    OWNER.set((api, h));
    let mut dir = [0; 2048];
    ((*api).dir)(h, w(NAME).as_ptr(), dir.as_mut_ptr(), 2048);
    let path = format!("{}{NAME}.ini", string(dir.as_ptr()));
    CONFIG.replace(path);
    apply();
    1
}
unsafe fn child(
    h: isize,
    class: &str,
    s: &str,
    id: isize,
    y: i32,
    height: i32,
    style: u32,
) -> isize {
    let c = CreateWindowExW(
        0,
        w(class).as_ptr(),
        w(s).as_ptr(),
        WS_CHILD | WS_VISIBLE | style,
        10,
        y,
        620,
        height,
        h,
        id,
        0,
        null(),
    );
    SendMessageW(c, WM_SETFONT, SendMessageW(h, WM_GETFONT, 0, 0) as usize, 1);
    c
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn AlmrunGetPlugin() -> *mut Api {
    thread_local! {static API:RefCell<Api>=RefCell::new(Api{ver:3,kinds:KINDS,name:literal(NAME),display:literal(DISPLAY),init:Some(init),apply:Some(apply),show:None,record:RECORD,list:LIST,run:RUN,stop:Some(stop),version:2,query:QUERY,page:Some(page)});}
    API.with(|api| api.as_ptr())
}
