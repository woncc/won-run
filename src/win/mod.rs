use anyhow::Result;
use std::{
    cell::RefCell,
    collections::VecDeque,
    fs,
    mem::{size_of, zeroed},
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{DataExchange::COPYDATASTRUCT, LibraryLoader::*, Threading::*},
    UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};
use won_run::model::*;
mod abi;
mod caption;
mod files;
use won_run::{keys::win_key as key, quick::QuickAction, worker};
fn search_worker(h: HWND, c: &Ini) -> worker::Worker {
    worker::Worker::new(
        c,
        "config/wonrun.db".into(),
        move || unsafe {
            PostMessageW(h, WM_APP + 24, 0, 0);
        },
        || unsafe { FindWindowW(w("EVERYTHING_TASKBAR_NOTIFICATION").as_ptr(), null()) != 0 },
    )
}
use std::sync::Arc;
mod display;
mod draw;
mod icons;
mod integration;
mod options;
mod os;
mod pages;
mod plugins;
mod script;
mod update;
mod watch;
pub use os::*;
const CLASS: &str = "WonRun_MainFrame";
const CFG: &str = "config/WonRun.ini";
const TRAY: u32 = WM_APP + 9;
const WAKE: u32 = WM_APP + 98;
const KEYS: [&str; 5] = [
    "HotKey",
    "LastItemHotKey",
    "ConfigHotKey",
    "CmdMgrHotKey",
    "ExitHotKey",
];
thread_local! {
static EVENTS:RefCell<VecDeque<(u32,usize,isize,Vec<u8>)>>=RefCell::new(VecDeque::new());
static THEME:std::cell::Cell<(u32,u32,isize)>=std::cell::Cell::new((0,0,0));
}
unsafe extern "system" fn proc(h: HWND, m: u32, a: usize, b: isize) -> isize {
    let mut data = vec![];
    let mut id = a;
    match m {
        WM_NCPAINT | WM_NCACTIVATE | WM_SETTEXT | WM_SETICON | WM_PRINT => {
            let result = DefWindowProcW(h, m, a, b);
            if m == WM_PRINT {
                if b & PRF_NONCLIENT as isize != 0 {
                    caption::paint(h, Some(a as HDC));
                }
            } else if m != WM_NCACTIVATE || b != -1 {
                caption::paint(h, None);
            }
            return result;
        }
        WM_DPICHANGED if b != 0 => {
            let r = &*(b as *const RECT);
            for n in [r.left, r.top, r.right, r.bottom] {
                data.extend(n.to_le_bytes())
            }
        }
        WM_DISPLAYCHANGE | WM_SIZE => {}
        WM_MEASUREITEM if a == 11 => return draw::measure(b),
        WM_DRAWITEM if a == 11 => return draw::draw(b),
        WM_DESTROY => {
            PostQuitMessage(0);
            return 0;
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_ERASEBKGND => {
            let (f, bg, brush) = THEME.get();
            if brush != 0 {
                if m == WM_ERASEBKGND {
                    let mut r = zeroed();
                    GetClientRect(h, &mut r);
                    FillRect(a as isize, &r, brush);
                    return 1;
                }
                if m == WM_CTLCOLOREDIT && GetDlgCtrlID(b) == 10 {
                    SetTextColor(a as isize, draw::color("textcolor", f));
                    let bg = draw::input_brush();
                    if bg != 0 {
                        SetBkMode(a as isize, 1);
                        return bg;
                    }
                } else {
                    SetTextColor(
                        a as isize,
                        if GetDlgCtrlID(b) == 14 {
                            if bg < 0x888888 { 0x70acff } else { 0x003bab }
                        } else {
                            f
                        },
                    );
                }
                SetBkColor(a as isize, bg);
                return brush;
            }
            return DefWindowProcW(h, m, a, b);
        }
        WM_COPYDATA => {
            if b == 0 {
                return 0;
            }
            let cd = &*(b as *const COPYDATASTRUCT);
            if cd.cbData > 16777216 || cd.lpData.is_null() {
                return 0;
            }
            id = cd.dwData;
            data = std::slice::from_raw_parts(cd.lpData.cast::<u8>(), cd.cbData as usize).to_vec()
        }
        WM_COMMAND | WM_HOTKEY | WM_TIMER | WM_CLOSE | WM_DROPFILES | WM_CONTEXTMENU
        | WM_ACTIVATEAPP | WM_KEYDOWN | WM_SETTINGCHANGE | TRAY => {}
        WAKE => return 0,
        _ if (WM_APP + 1..=WM_APP + 30).contains(&m) => {}
        _ => return DefWindowProcW(h, m, a, b),
    }
    EVENTS.with_borrow_mut(|q| q.push_back((m, id, b, data)));
    PostMessageW(h, WAKE, 0, 0);
    1
}
struct App {
    input: Option<display::Input>,
    dim: (i32, i32),
    layout: Vec<(i32, i32, i32, i32)>,
    watch: watch::Watch,
    manual: bool,
    update: Option<std::sync::mpsc::Receiver<Option<[u32; 3]>>>,

    h: HWND,
    icon: HICON,
    font: HFONT,
    c: Ini,
    db: Db,
    items: Vec<Item>,
    all: Arc<Vec<Item>>,
    displayed: u32,
    search: worker::Worker,
    quick: Option<QuickAction>,
    hits: Vec<Item>,
    last: Option<Item>,
    lock: Option<Item>,
    query: String,
    request: u32,
    ev: String,
    delta: Option<Vec<std::path::PathBuf>>,
    scan: Option<std::thread::JoinHandle<Vec<Item>>>,
    rescan: bool,
    lua_test: Option<std::sync::mpsc::Receiver<String>>,
    plugin_stamp: Vec<(String, u64)>,
    workers: Vec<std::thread::JoinHandle<()>>,
    page: usize,
    editing: usize,
    back: usize,
    draft: Vec<Item>,
    controls: Vec<HWND>,
    keys: Vec<i32>,
    tray: bool,
    quit: bool,
    safe: bool,
    lua: script::Engine,
    plugins: Vec<plugins::Plugin>,
    history: usize,
}
pub unsafe fn start() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args == [update::MODE] {
        update::probe();
        return Ok(());
    }
    // SHGFI_SMALLICON also depends on the calling process's DPI awareness.
    use windows_sys::Win32::UI::HiDpi::*;
    if SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) == 0 {
        SetProcessDPIAware();
    }
    if args == [icons::MODE] {
        icons::serve();
        return Ok(());
    }
    env_init()?;
    windows_sys::Win32::System::Com::CoInitializeEx(null(), 2);
    let mutex = CreateMutexW(null(), 1, w("WonRun.Rust.SingleInstance").as_ptr());
    if GetLastError() == ERROR_ALREADY_EXISTS {
        for _ in 0..40 {
            let h = FindWindowW(w(CLASS).as_ptr(), null());
            if h != 0 {
                if args.is_empty() {
                    PostMessageW(h, WM_APP + 1, 0, 0);
                } else {
                    send(
                        h,
                        0,
                        2,
                        &w(&args.join("\n"))
                            .into_iter()
                            .flat_map(u16::to_le_bytes)
                            .collect::<Vec<_>>(),
                    )
                }
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(50))
        }
        anyhow::bail!("主窗口未响应")
    }
    fs::create_dir_all("config")?;
    let ini = if Path::new(CFG).exists() {
        read(CFG)?
    } else if Path::new("WonRun.ini").exists() {
        read("WonRun.ini")?
    } else {
        String::new()
    };
    let c = Ini::config(&ini);
    let migrate = Ini::parse(&ini).get("ConfigVersion").is_empty();
    if migrate && (Path::new(CFG).exists() || Path::new("config/wonrun.db").exists()) {
        backup(Path::new("config"), true)?;
    }
    if migrate || !Path::new(CFG).exists() {
        persist(&c)?
    }
    let fresh = !Path::new("config/wonrun.db").exists();
    let mut db = Db::open(Path::new("config/wonrun.db"))?;
    if fresh {
        let mut commands = vec![Item {
            dir: true,
            path: "*%Programs%|*%CommonPrograms%|*%Desktop%|*%CommonDesktop%".into(),
            inc: "*.lnk|*.exe|*.url".into(),
            depth: -1,
            ..Default::default()
        }];
        for (name, file) in [
            ("记事本", "notepad.exe"),
            ("计算器", "calc.exe"),
            ("任务管理器", "taskmgr.exe"),
            ("控制面板", "control.exe"),
            ("命令提示符", "cmd.exe"),
            ("画图", "mspaint.exe"),
        ] {
            commands.push(Item {
                name: name.into(),
                path: format!(r"%SystemRoot%\System32\{file}"),
                ..Default::default()
            })
        }
        db.save(&commands)?;
    }
    let class = w(CLASS);
    let inst = GetModuleHandleW(null());
    let icon = LoadIconW(inst, 1 as *const u16);
    let wc = WNDCLASSW {
        lpfnWndProc: Some(proc),
        hInstance: inst,
        lpszClassName: class.as_ptr(),
        hIcon: icon,
        hCursor: LoadCursorW(0, IDC_ARROW),
        hbrBackground: 6,
        ..zeroed()
    };
    RegisterClassW(&wc);
    let h = CreateWindowExW(
        WS_EX_ACCEPTFILES,
        class.as_ptr(),
        w("WonRun").as_ptr(),
        WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
        (GetSystemMetrics(0) - 680) / 2,
        (GetSystemMetrics(1) - 480) / 2,
        680,
        480,
        0,
        0,
        inst,
        null(),
    );
    anyhow::ensure!(h != 0, "CreateWindow {}", GetLastError());
    let safe = args
        .iter()
        .any(|s| matches!(s.as_str(), "-safe-mode" | "/safe-mode"));
    let mut app = App {
        input: None,
        dim: (700, 462),
        layout: vec![],
        watch: Default::default(),
        update: None,
        manual: false,
        h,
        icon,
        search: search_worker(h, &c),
        c,
        db,
        font: 0,
        items: vec![],
        all: Arc::default(),
        displayed: 0,
        quick: None,
        hits: vec![],
        last: None,
        lock: None,
        query: String::new(),
        request: 100,
        ev: String::new(),
        delta: None,
        scan: None,
        rescan: false,
        lua_test: None,
        plugin_stamp: vec![],
        workers: vec![],
        page: 0,
        editing: 0,
        back: 0,
        draft: vec![],
        controls: vec![],
        keys: vec![],
        tray: false,
        quit: false,
        safe,
        lua: script::Engine::new(h, safe)?,
        plugins: vec![],
        history: 0,
    };
    app.reload()?;
    app.home();
    if app.c.on("SaveWinPos") && !app.c.get("window/WinLeft").is_empty() {
        SetWindowPos(
            h,
            0,
            app.c.num("window/WinLeft").clamp(
                GetSystemMetrics(76),
                GetSystemMetrics(76) + GetSystemMetrics(78) - 80,
            ),
            app.c.num("window/WinTop").clamp(
                GetSystemMetrics(77),
                GetSystemMetrics(77) + GetSystemMetrics(79) - 35,
            ),
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER,
        );
    }
    if (!app.c.on("HideOnStart") && !args.iter().any(|a| a == "-min"))
        || (!app.tray && !app.keys.contains(&1))
    {
        app.show(true)
    }
    app.args(args)?;
    SetTimer(h, 6, 15000, None);
    SetTimer(h, 7, 60000, None);
    let taskbar = RegisterWindowMessageW(w("TaskbarCreated").as_ptr());
    let mut msg: MSG = zeroed();
    while !app.quit && GetMessageW(&mut msg, 0, 0, 0) > 0 {
        if msg.message == taskbar {
            app.tray = false;
            app.icon(app.c.on("ShowTrayIcon"))
        }
        let mut used = false;
        if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
            && (msg.hwnd == h || IsChild(h, msg.hwnd) != 0)
        {
            match app.keydown(msg.wParam) {
                Ok(v) => used = v,
                Err(e) => error(&e.to_string()),
            }
        }
        if !used && (app.page == 0 || IsDialogMessageW(h, &msg) == 0) {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        while let Some((m, a, b, d)) = EVENTS.with_borrow_mut(VecDeque::pop_front) {
            if app.quit {
                break;
            }
            if let Err(e) = app.event(m, a, b, d) {
                error(&e.to_string())
            }
        }
    }
    app.watch = Default::default();
    app.lua.hook("onExit");
    app.icon(false);
    app.unregister();
    app.clear();
    app.plugins.clear();
    if let Some(t) = app.scan.take()
        && t.is_finished()
    {
        let _ = t.join();
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    for t in app.workers {
        while !t.is_finished() && std::time::Instant::now() < deadline {
            Sleep(15)
        }
        if t.is_finished() {
            let _ = t.join();
        }
    }
    if app.c.on("SaveWinPos") {
        let mut r = zeroed();
        GetWindowRect(h, &mut r);
        app.c = Ini::config(&read(CFG)?);
        app.c.set("window", "WinLeft", &r.left.to_string());
        app.c.set("window", "WinTop", &r.top.to_string());
        persist(&app.c)?
    }
    DestroyWindow(h);
    draw::end();
    ReleaseMutex(mutex);
    CloseHandle(mutex);
    Ok(())
}
fn persist(c: &Ini) -> Result<()> {
    let temp = "config/WonRun.ini.new";
    fs::write(temp, c.dump())?;
    fs::rename(temp, CFG)?;
    Ok(())
}
impl App {
    fn shortcut_notice(&self) -> Option<String> {
        let unavailable: Vec<_> = KEYS[..2]
            .iter()
            .enumerate()
            .filter_map(|(i, name)| {
                let s = self.c.get(name);
                (!s.is_empty() && !self.keys.contains(&(i as i32 + 1))).then_some(s)
            })
            .collect();
        (!unavailable.is_empty())
            .then(|| format!("{} 未注册，可能已被占用", unavailable.join("、")))
    }

    unsafe fn icon(&mut self, on: bool) {
        if !on && !self.tray {
            return;
        }
        let mut n: NOTIFYICONDATAW = zeroed();
        n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        n.hWnd = self.h;
        n.uID = 1;
        n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        n.uCallbackMessage = TRAY;
        n.hIcon = self.icon;
        let tip = match self.shortcut_notice() {
            Some(reason) => format!("WonRun · {reason}。单击托盘图标打开"),
            None => "WonRun".to_owned(),
        };
        abi::copy(&tip, n.szTip.as_mut_ptr(), 128);
        let action = if !on {
            NIM_DELETE
        } else if self.tray {
            NIM_MODIFY
        } else {
            NIM_ADD
        };
        if Shell_NotifyIconW(action, &n) != 0 {
            self.tray = on;
            debug(&format!("Shell_NotifyIcon {on}"))
        }
    }
    unsafe fn unregister(&mut self) {
        for k in self.keys.drain(..) {
            UnregisterHotKey(self.h, k);
        }
    }
    unsafe fn register(&mut self) {
        self.unregister();
        for (i, s) in KEYS
            .iter()
            .map(|k| self.c.get(k))
            .chain(self.all.iter().map(|x| x.key.as_str()))
            .enumerate()
        {
            if (2..5).contains(&i) {
                continue;
            }
            if let Some((m, k)) = key(s) {
                if RegisterHotKey(self.h, i as i32 + 1, m, k) != 0 {
                    self.keys.push(i as i32 + 1)
                }
            }
        }
        self.icon(self.c.on("ShowTrayIcon"));
    }
    unsafe fn reload(&mut self) -> Result<()> {
        let next = Ini::config(&read(CFG)?);
        if next.0 != self.c.0 {
            self.search = search_worker(self.h, &next);
        }
        self.c = next;
        self.items = self.db.load()?;
        self.unregister();
        SetWindowPos(
            self.h,
            if self.c.on("StayOnTop") {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            },
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
        );
        if !self.safe && self.plugins.is_empty() {
            self.plugins = plugins::load(self.h);
            self.plugin_stamp = plugins::stamp();
            SetTimer(self.h, 3, 60000, None);
        }
        self.watch = watch::Watch::start(self.h, &self.items, !self.safe);
        if self.items.iter().any(|a| a.dir) {
            // Make explicit and scripted commands available while the first tree scan runs.
            if self.all.is_empty() {
                let commands: Vec<_> = self.items.iter().filter(|x| !x.dir).cloned().collect();
                self.commit(index(&commands, &self.c))?;
            } else {
                self.register();
            }
            SetTimer(
                self.h,
                2,
                self.c.num("ScanInterval").clamp(5, 86400) as u32 * 1000,
                None,
            );
        } else {
            KillTimer(self.h, 2);
        }
        self.reindex()?;
        Ok(())
    }
    unsafe fn reindex(&mut self) -> Result<()> {
        if self.scan.is_some() {
            self.rescan = true;
            return Ok(());
        }
        if self.items.iter().any(|a| a.dir) {
            let (items, c, h) = (self.items.clone(), self.c.clone(), self.h);
            let ready = self.watch.ready.take();
            self.scan = Some(std::thread::spawn(move || {
                if let Some(ready) = ready {
                    let _ = ready.recv();
                }
                let out = index(&items, &c);
                PostMessageW(h, WM_APP + 19, 0, 0);
                out
            }));
            Ok(())
        } else {
            self.commit(index(&self.items, &self.c))
        }
    }
    unsafe fn commit(&mut self, mut list: Vec<Item>) -> Result<()> {
        list.extend(self.lua.items());
        list.extend(plugins::items(&self.plugins, None));
        if list
            .iter()
            .map(|a| {
                (
                    (&a.name, &a.alias, a.pinned, a.indexed),
                    &a.path,
                    &a.args,
                    &a.key,
                    &a.gesture,
                    &a.desc,
                    &a.work,
                    a.id,
                    a.lua,
                    &a.callback,
                    &a.plugin,
                )
            })
            .eq(self.all.iter().map(|a| {
                (
                    (&a.name, &a.alias, a.pinned, a.indexed),
                    &a.path,
                    &a.args,
                    &a.key,
                    &a.gesture,
                    &a.desc,
                    &a.work,
                    a.id,
                    a.lua,
                    &a.callback,
                    &a.plugin,
                )
            }))
            && !list.is_empty()
            && !self.keys.is_empty()
        {
            return Ok(());
        }
        self.db.rebuild(&mut list)?;
        self.all = Arc::new(list);
        *plugins::BINDS.lock().unwrap() = self
            .all
            .iter()
            .filter(|x| !x.gesture.is_empty())
            .map(|x| (gesture(&x.gesture), x.name.clone()))
            .collect();
        self.register();
        if self.page == 0 && self.ctrl(10) != 0 && IsWindowVisible(self.h) != 0 {
            self.filter(false)?
        }
        Ok(())
    }
    unsafe fn show(&mut self, show: bool) {
        if show {
            self.fit(true, None);
            if self.page == 0 {
                self.lock = None;
                if GetWindowTextLengthW(self.ctrl(10)) != 0 {
                    set(self.ctrl(10), "");
                }
            }
            // Keep title shaping and non-client drawing out of a hidden login start.
            caption::configure(self.h);
            ShowWindow(self.h, SW_RESTORE);
            SetForegroundWindow(self.h);
            SetFocus(self.ctrl(if self.page == 0 { 10 } else { 20 }));
            if self.page == 0 {
                self.english(true);
                if let Err(e) = self.filter(false) {
                    error(&e.to_string());
                }
            }
            if self.c.on("PlayPopupNotify") {
                windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(0);
            }
            self.lua.hook("toggleMerry")
        } else {
            KillTimer(self.h, 1);
            self.request = self.request.wrapping_add(1);
            self.english(false);
            ShowWindow(self.h, SW_HIDE);
            self.lua.hook("onClose")
        }
    }
    unsafe fn toggle(&mut self) {
        self.show(IsWindowVisible(self.h) == 0 || IsIconic(self.h) != 0)
    }
    unsafe fn selected(&self) -> Option<Item> {
        if self.lock.is_none()
            && (self.displayed != self.request || self.query != title(self.ctrl(10)))
        {
            return None;
        }
        self.lock.clone().or_else(|| {
            self.hits
                .get(SendMessageW(self.ctrl(11), LB_GETCURSEL, 0, 0) as usize)
                .cloned()
        })
    }
    unsafe fn set_param_text(&self, name: &str, args: &str) {
        let edit = self.ctrl(10);
        set(edit, &format!("{name}>>{args}"));
        SetFocus(edit);
        // EM_SETSEL(-1, -1) deselects but leaves the caret at the start after WM_SETTEXT.
        let end = GetWindowTextLengthW(edit);
        SendMessageW(edit, 0xb1, end as usize, end as isize);
    }
    unsafe fn param(&mut self, a: Item) {
        self.quick = None;
        self.lock = Some(a.clone());
        self.hits = vec![a.clone()];
        self.render();
        self.history = 0;
        self.set_param_text(&a.name, "");
        set(self.ctrl(12), &format!("{}  >>  参数   ↑ ↓ 历史", a.name));
    }
    unsafe fn run(&mut self, a: Item, admin: bool) -> Result<()> {
        if a.remote {
            shell(&a.path, "", "", SW_SHOW, false)?;
            self.show(false);
            return Ok(());
        }
        let locked_input = self.lock.as_ref().map(|_| title(self.ctrl(10)));
        let param = a.launch_args(&self.query, locked_input.as_deref());
        let param = if a.required() && param.is_empty() {
            let Some(value) = script::input(self.h, &a.name, "输入参数", "") else {
                return Ok(());
            };
            value
        } else {
            param
        };
        let q = self.query.clone();
        let (mut path, mut args, flags) = a.prepare(
            &param,
            &if a.path.contains("{%c}") || a.args.contains("{%c}") {
                clip(self.h, None)
            } else {
                String::new()
            },
            &if a.path.contains("{%wt}") || a.args.contains("{%wt}") {
                title(GetForegroundWindow())
            } else {
                String::new()
            },
            GetForegroundWindow(),
        );
        path = expand(&path);
        if self.c.on("ExpandEnvVars") {
            args = expand(&args)
        }
        let mut work = expand(&a.work);
        if work.is_empty() && path.contains('\\') {
            work = Path::new(&path)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
        if flags.contains('?') && instance(&integration::resolve(&path)) {
            self.show(false);
            return Ok(());
        }
        if a.lua > 0 {
            self.lua.execute(&a, &param)?
        } else if a.path.to_ascii_lowercase().starts_with("--lua") {
            self.workers.retain(|t| !t.is_finished());
            let code = a.path[5..].to_owned();
            let args = a.args.clone();
            self.workers.push(std::thread::spawn(move || {
                if let Err(e) = script::worker(&code, &args) {
                    debug(&e.to_string())
                }
            }));
        } else if !a.plugin.is_empty() && a.path.is_empty() {
            anyhow::ensure!(
                self.plugins.iter().any(|pl| pl.name == a.plugin
                    && (*pl.api)
                        .run
                        .is_some_and(|f| f(w(&a.callback).as_ptr()) != 0)),
                "插件命令失败"
            )
        } else if matches!(path.to_lowercase().as_str(), "{win}d" | "{win}l") {
            press(&format!("Win+{}", &path[5..]))
        } else {
            let hide = flags.contains('@');
            if !self
                .lua
                .intercept(&path, &args, &work, if hide { "hide" } else { "" })?
            {
                if let Err(e) = shell(
                    &path,
                    &args,
                    &work,
                    if hide { SW_HIDE } else { SW_SHOWNORMAL },
                    admin || flags.contains(['*', '>']),
                ) {
                    if matches!(
                        e.downcast_ref::<std::io::Error>()
                            .and_then(|x| x.raw_os_error()),
                        Some(2 | 3)
                    ) {
                        self.lua.undefined(&a.path, &param)
                    }
                    return Err(e);
                }
            }
        }
        self.db.record(&a, &q, &param, &self.c)?;
        for x in Arc::make_mut(&mut self.all) {
            if x.stat() == a.stat() {
                x.last_run = timestamp() as i64;
                x.count += 1
            }
        }
        if a.lua < 1000000 {
            self.last = Some(a)
        } else {
            self.last = None
        }
        self.lock = None;
        if self.page == 0 {
            set(self.ctrl(10), "");
            self.filter(false)?
        }
        if IsWindowVisible(self.h) != 0 {
            self.show(false)
        }
        self.lua.hook("onRun");
        Ok(())
    }
    unsafe fn args(&mut self, args: Vec<String>) -> Result<()> {
        let mut paths = vec![];
        for a in args {
            match a.to_lowercase().as_str() {
                "-min" | "/min" => self.show(false),
                "-safe-mode" | "/safe-mode" => {}
                _ if Path::new(&a).exists() => {
                    let mut item = Item::file(&a);
                    if let Some(stem) = Path::new(&a).file_stem() {
                        item.name = stem.to_string_lossy().into_owned()
                    }
                    paths.push(item)
                }
                _ => {}
            }
        }
        if paths.len() == 1 {
            self.draft = self.items.clone();
            self.draft.extend(paths);
            self.edit(self.items.len(), 0)
        } else if !paths.is_empty() {
            let mut items = self.items.clone();
            items.extend(paths);
            self.db.save(&items)?;
            self.reload()?
        }
        Ok(())
    }
    unsafe fn event(&mut self, m: u32, a: usize, b: isize, d: Vec<u8>) -> Result<()> {
        match m {
            WM_CLOSE => {
                if self.page == 0 {
                    self.show(false)
                } else {
                    self.cancel()
                }
            }
            WM_ACTIVATEAPP
                if a == 0
                    && self.page == 0
                    && self.c.on("HideOnDeactivate")
                    && IsWindowVisible(self.h) != 0 =>
            {
                self.show(false)
            }
            WM_HOTKEY => match a {
                1 => self.toggle(),
                2 => {
                    if let Some(x) = self.last.clone() {
                        self.run(x, false)?
                    }
                }
                3 => self.config(),
                4 => self.manager(),
                5 => self.quit = true,
                _ => {
                    if let Some(x) = self.all.get(a.wrapping_sub(6)).cloned() {
                        self.run(x, false)?
                    }
                }
            },
            WM_COMMAND => self.action(a & 65535, a >> 16, b)?,
            WM_KEYDOWN => {
                self.keydown(a)?;
            }
            WM_CONTEXTMENU => self.menu()?,
            TRAY => match b as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => self.toggle(),
                WM_CONTEXTMENU | WM_RBUTTONUP => self.menu()?,
                _ => {}
            },
            WM_DROPFILES => {
                let mut v = vec![];
                let drop = a as isize;
                for i in 0..DragQueryFileW(drop, u32::MAX, null_mut(), 0) {
                    let mut buf = [0; 32768];
                    DragQueryFileW(drop, i, buf.as_mut_ptr(), 32768);
                    v.push(str16(&buf))
                }
                DragFinish(drop);
                self.args(v)?
            }
            WM_COPYDATA if a == 2 => {
                let s = str16(
                    &d.chunks_exact(2)
                        .map(|b| u16::from_le_bytes([b[0], b[1]]))
                        .collect::<Vec<_>>(),
                );
                self.args(s.lines().map(String::from).collect())?
            }
            WM_COPYDATA
                if self.c.get("Files/Mode") == "everything"
                    && a == self.request as usize
                    && self.page == 0
                    && self.lock.is_none()
                    && self.query == title(self.ctrl(10)) =>
            {
                if let Some(r) = results(&d) {
                    let start = self.hits.len();
                    won_run::quick::append(&mut self.hits, self.quick.as_ref(), r);
                    if self.hits.len() > start {
                        self.render_from(start)
                    }
                }
            }
            WM_TIMER => match a {
                1 => {
                    KillTimer(self.h, 1);
                    if self.c.get("Files/Mode") != "everything" {
                        return Ok(());
                    }
                    let (h, request, q, c) =
                        (self.h, self.request, self.ev.clone(), self.c.clone());
                    self.workers.retain(|t| !t.is_finished());
                    self.workers
                        .push(std::thread::spawn(move || everything(h, request, &q, &c)));
                }
                2 if self.scan.is_none() => self.reindex()?,
                3 if self.page != 4 && !self.safe => {
                    let stamp = plugins::stamp();
                    if self.plugin_stamp != stamp {
                        self.plugins.clear();
                        self.plugins = plugins::load(self.h);
                        self.plugin_stamp = stamp;
                        self.reindex()?
                    }
                }
                4 if self.lua_test.is_some() => {
                    let result = self.lua_test.as_ref().unwrap().try_recv();
                    if !matches!(result, Err(std::sync::mpsc::TryRecvError::Empty)) {
                        self.lua_test = None;
                        KillTimer(self.h, 4);
                        EnableWindow(self.ctrl(57), 1);
                        set(
                            self.ctrl(59),
                            &result.unwrap_or_else(|_| "测试线程中断".into()),
                        );
                    }
                }
                5 if self.scan.is_none() => {
                    KillTimer(self.h, 5);
                    let batch = self.watch.take();
                    if batch.plugins && !self.safe {
                        PostMessageW(self.h, WM_TIMER, 3, 0);
                    }
                    if batch.overflow {
                        self.reindex()?
                    } else if !batch.paths.is_empty() {
                        let paths: Vec<_> = batch.paths.into_iter().collect();
                        self.delta = Some(paths.clone());
                        let (items, h) = (self.items.clone(), self.h);
                        self.scan = Some(std::thread::spawn(move || {
                            let more = changed_files(&items, &paths);
                            PostMessageW(h, WM_APP + 19, 0, 0);
                            more
                        }));
                    }
                }
                6 => {
                    SetTimer(self.h, 6, 86400000, None);
                    if !self.safe && self.c.on("CheckUpdates") {
                        let stamp = read("config/last-check")
                            .ok()
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(0);
                        if timestamp().saturating_sub(stamp) >= 86400 {
                            let _ = fs::write("config/last-check", timestamp().to_string());
                            self.check_update(false);
                        }
                    }
                }
                7 => {
                    SetTimer(self.h, 7, 86400000, None);
                    if self.c.on("AutoBackup") {
                        self.workers.retain(|t| !t.is_finished());
                        self.workers.push(std::thread::spawn(|| {
                            if let Err(e) = backup(Path::new("config"), false) {
                                debug(&e.to_string())
                            }
                        }));
                    }
                }
                8 => {
                    KillTimer(self.h, 8);
                    self.reindex()?
                }
                _ => self.lua.tick(a),
            },
            WM_SETTINGCHANGE => {
                if IsWindowVisible(self.h) != 0 {
                    caption::configure(self.h);
                }
                self.style();
                self.fit(false, None);
                // Theme colors can change without a high-contrast policy change.
                RedrawWindow(self.h, null(), 0, RDW_INVALIDATE | RDW_FRAME);
            }
            WM_SIZE if a == SIZE_MINIMIZED as usize => self.english(false),
            WM_SIZE
                if a == SIZE_RESTORED as usize
                    && self.page == 0
                    && IsWindowVisible(self.h) != 0 =>
            {
                self.english(true)
            }
            WM_DISPLAYCHANGE => self.fit(false, None),
            WM_DPICHANGED if d.len() == 16 => {
                let n = |i: usize| i32::from_le_bytes(d[i..i + 4].try_into().unwrap());
                self.fit(
                    false,
                    Some(RECT {
                        left: n(0),
                        top: n(4),
                        right: n(8),
                        bottom: n(12),
                    }),
                )
            }
            _ if m == WM_APP + 21 => {
                SetTimer(self.h, 5, 160, None);
            }
            _ if m == WM_APP + 22 => {
                if a == 0 {
                    SetTimer(self.h, 8, 250, None);
                } else {
                    PostMessageW(self.h, WM_TIMER, 3, 0);
                }
            }
            _ if m == WM_APP + 25 => {
                let list = self.ctrl(11);
                if list != 0 {
                    InvalidateRect(list, null(), 0);
                }
            }
            _ if m == WM_APP + 24 => self.complete()?,
            _ if m == WM_APP + 23 => self.updated()?,
            _ if m == WM_APP + 1 => self.show(true),
            _ if m == WM_APP + 2 => self.quit = true,
            _ if m == WM_APP + 15 => {
                for s in plugins::pending() {
                    if !self.lua.gesture(&s) {
                        if let Some(x) = self
                            .all
                            .iter()
                            .find(|a| gesture(&a.gesture) == s)
                            .or_else(|| {
                                if Ini::parse(
                                    &read("plugins/gesture/gesture.ini").unwrap_or_default(),
                                )
                                .on("gesture/MatchMode")
                                {
                                    self.all
                                        .iter()
                                        .filter(|a| a.id > 0 && gesture(&a.gesture).starts_with(&s))
                                        .min_by_key(|a| a.gesture.len())
                                } else {
                                    None
                                }
                            })
                            .cloned()
                        {
                            self.run(x, false)?
                        }
                    }
                }
            }
            _ if m == WM_APP + 16 => self.reindex()?,
            _ if m == WM_APP + 17 => self.refresh()?,
            _ if m == WM_APP + 18 => self.config(),
            _ if m == WM_APP + 19 => {
                if let Some(t) = self.scan.take() {
                    let list = t.join().map_err(|_| anyhow::anyhow!("目录扫描中断"))?;
                    let delta = self.delta.take();
                    if self.rescan {
                        self.rescan = false;
                        self.reindex()?
                    } else if let Some(paths) = delta {
                        self.db.patch(Arc::make_mut(&mut self.all), &paths, list)?;
                        draw::invalidate_icons(&paths);
                        self.register();
                        if IsWindowVisible(self.h) != 0 {
                            self.filter(false)?;
                        }
                    } else {
                        self.commit(list)?
                    }
                }
            }
            _ if m == WM_APP + 20 && self.page == 2 => {
                let j = b as usize;
                if j < self.draft.len() && a < self.draft.len() && a != j {
                    let item = self.draft.remove(a);
                    self.draft.insert(j, item);
                    self.populate();
                    SendMessageW(self.ctrl(20), LB_SETSEL, 1, j as isize);
                }
            }
            _ => {}
        }
        Ok(())
    }
}
