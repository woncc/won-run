#![cfg(windows)]
#![allow(unsafe_op_in_unsafe_fn)]
include!("../shared.rs");
const NAME: &str = "cmdsample";
const DISPLAY: &str = "示例插件";
const KINDS: u32 = 4 | 8 | 16;
const RECORD: Option<unsafe extern "C" fn(isize, *mut u16, u32) -> i32> = None;
const LIST: Option<unsafe extern "C" fn(*mut *const Command) -> u32> = Some(list);
const RUN: Option<unsafe extern "C" fn(W) -> i32> = Some(run);
const QUERY: Option<unsafe extern "C" fn(W, *mut *const Command) -> i32> = Some(query);
fn cmd(i: &str, n: &str, d: &str, p: &str, score: i32) -> Command {
    let path = if p.is_empty() { null() } else { literal(p) };
    Command {
        id: literal(i),
        name: literal(n),
        desc: literal(d),
        path,
        args: null(),
        icon: path,
        score,
    }
}
thread_local! {
static ITEMS:[Command;3]=[
cmd("demo-notepad","演示 · 记事本","打开 Windows 记事本","notepad.exe",0),
cmd("demo-about","演示 · 关于插件","查看扩展信息","",0),
cmd("demo-log","演示 · 写调试日志","向调试器发送一行消息","",0)];
static POOL:[Command;4]=[
cmd("q-notepad","记事本 · 搜索结果","运行 notepad.exe","notepad.exe",90),
cmd("q-calc","计算器 · 搜索结果","运行 calc.exe","calc.exe",70),
cmd("q-about","关于插件 · 搜索结果","由扩展处理","",20),
cmd("q-log","写调试日志 · 搜索结果","由扩展处理","",10)];
static BUF:RefCell<Vec<Command>>=RefCell::new(Vec::new());
}
unsafe extern "C" fn list(p: *mut *const Command) -> u32 {
    ITEMS.with(|items| {
        *p = items.as_ptr();
        items.len() as u32
    })
}
unsafe extern "C" fn query(q: W, p: *mut *const Command) -> i32 {
    let s = string(q).to_lowercase();
    if s.is_empty() {
        return 0;
    }
    let mut buf = POOL.with(|a| {
        a.iter()
            .copied()
            .filter(|x| {
                [x.id, x.name, x.desc]
                    .iter()
                    .any(|v| string(*v).to_lowercase().contains(&s))
            })
            .collect::<Vec<_>>()
    });
    buf.push(zeroed());
    *p = buf.as_ptr();
    BUF.replace(buf);
    1
}
unsafe extern "C" fn run(id: W) -> i32 {
    let (api, h) = host();
    match string(id).as_str() {
        "q-about" | "demo-about" => {
            MessageBoxW(
                (api.main)(h),
                w(concat!("WonRun / cmdsample v", env!("CARGO_PKG_VERSION"))).as_ptr(),
                w(DISPLAY).as_ptr(),
                0,
            );
        }
        "q-log" | "demo-log" => (api.log)(h, w("cmdsample: demo-log executed").as_ptr()),
        _ => return 0,
    }
    1
}
unsafe extern "C" fn apply() {
    let (api, h) = host();
    (api.log)(h, w("cmdsample: initialized").as_ptr())
}
unsafe extern "C" fn stop() {
    let (api, h) = host();
    (api.log)(h, w("cmdsample: shutdown").as_ptr())
}
unsafe extern "system" fn handler(
    h: isize,
    m: u32,
    a: usize,
    b: isize,
    id: usize,
    _: usize,
) -> isize {
    if m == WM_COMMAND && a == 51 {
        let on = SendMessageW(b, BM_GETCHECK, 0, 0);
        CONFIG.with_borrow(|p| {
            let _ = std::fs::write(p, format!("[demo]\r\nShowGreeting={on}\r\n"));
        });
    }
    if m == WM_NCDESTROY {
        RemoveWindowSubclass(h, Some(handler), id);
    }
    DefSubclassProc(h, m, a, b)
}
unsafe extern "C" fn page(h: isize, _: *const u32) -> i32 {
    child(
        h,
        "STATIC",
        "cmdsample 内嵌配置页（PCF_PAGE，v3 契约）",
        0,
        8,
        35,
        0,
    );
    let check = child(
        h,
        "BUTTON",
        "演示选项：启动问候",
        51,
        54,
        34,
        BS_AUTOCHECKBOX as u32,
    );
    let (api, ctx) = host();
    let val = (api.int)(
        ctx,
        w(NAME).as_ptr(),
        w("demo").as_ptr(),
        w("ShowGreeting").as_ptr(),
        0,
    );
    SendMessageW(check, BM_SETCHECK, val as usize, 0);
    SetWindowSubclass(h, Some(handler), 1, 0)
}
