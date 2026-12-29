use super::*;
use mlua::{Function, Lua, Value, Variadic};
use std::{collections::HashMap, rc::Rc};
type Shared<T> = Rc<RefCell<T>>;
pub struct Engine {
    l: Lua,
    h: HWND,
    list: Shared<Vec<Item>>,
    timers: Shared<HashMap<usize, (bool, Function)>>,
    bindings: Shared<HashMap<String, Function>>,
    disabled: Shared<Vec<i32>>,
}
impl Drop for Engine {
    fn drop(&mut self) {
        for k in self.timers.borrow().keys() {
            unsafe {
                KillTimer(self.h, *k);
            }
        }
    }
}
fn err(e: mlua::Error) -> anyhow::Error {
    anyhow::anyhow!("{e}")
}
impl Engine {
    pub unsafe fn new(h: HWND, safe: bool) -> Result<Self> {
        let engine = Self {
            l: Lua::unsafe_new(),
            h,
            list: Default::default(),
            timers: Default::default(),
            bindings: Default::default(),
            disabled: Default::default(),
        };
        engine.install().map_err(err)?;
        if !safe && Path::new("LuaEx/WonRun.lua").is_file() {
            if let Err(e) = engine
                .l
                .load(read("LuaEx/WonRun.lua")?)
                .set_name("WonRun.lua")
                .exec()
            {
                error(&e.to_string())
            }
        }
        Ok(engine)
    }
    pub fn items(&self) -> Vec<Item> {
        let mut items = self.list.borrow().clone();
        for id in self.disabled.borrow().iter() {
            if let Some(a) = items.get_mut((*id - 0xa800) as usize) {
                a.key.clear()
            }
        }
        items
    }
    pub fn hook(&self, n: &str) {
        if let Ok(f) = self.l.globals().get::<Function>(n) {
            if let Err(e) = f.call::<()>(()) {
                unsafe { error(&e.to_string()) }
            }
        }
    }
    pub fn query(&self, q: &str) -> Result<Vec<Item>> {
        let mut out = vec![];
        let l = &self.l;
        let count = l.named_registry_value::<usize>("query_count").unwrap_or(0);
        for i in 0..count {
            l.unset_named_registry_value(&format!("cmd{}", 1000000 + i))
                .map_err(err)?
        }
        l.set_named_registry_value("query_count", 0).map_err(err)?;
        if q.is_empty() {
            return Ok(out);
        }
        let Ok(f) = l.globals().get::<Function>("plugin_command") else {
            return Ok(out);
        };
        let Ok(tbl) = f.call::<mlua::Table>(q) else {
            return Ok(out);
        };
        for (_, t) in tbl.pairs::<Value, mlua::Table>().flatten() {
            let mut a = Item {
                id: -1,
                name: t.get("name").unwrap_or_default(),
                desc: t.get("desc").unwrap_or_default(),
                ..Item::default()
            };
            match t.get::<Value>("cmd") {
                Ok(Value::Function(callback)) => {
                    a.lua = 1000000 + out.len() as i32;
                    l.set_named_registry_value(&format!("cmd{}", a.lua), callback)
                        .map_err(err)?
                }
                Ok(Value::String(s)) => a.path = s.to_string_lossy(),
                _ => continue,
            }
            if a.name.is_empty() {
                a.name = if a.path.is_empty() {
                    "(插件命令)".into()
                } else {
                    a.path.clone()
                }
            }
            out.push(a)
        }
        l.set_named_registry_value("query_count", out.len())
            .map_err(err)?;
        Ok(out)
    }
    pub fn undefined(&self, name: &str, arg: &str) {
        if let Ok(f) = self.l.globals().get::<Function>("onUndefinedCommand") {
            let _ = f.call::<()>((name, arg));
        }
    }
    pub fn compare(&self, n: &str, q: &str) -> Option<bool> {
        self.l
            .globals()
            .get::<Function>("HookCompare")
            .ok()?
            .call((n, q))
            .ok()
    }
    pub fn intercept(&self, p: &str, a: &str, d: &str, s: &str) -> Result<bool> {
        if let Ok(f) = self.l.globals().get::<Function>("CmdCallFunc") {
            f.call::<()>((p, a, d, s)).map_err(err)?;
            return Ok(true);
        }
        Ok(false)
    }
    pub fn execute(&self, a: &Item, p: &str) -> Result<()> {
        if a.lua > 0 {
            let f = self
                .l
                .named_registry_value::<Function>(&format!("cmd{}", a.lua))
                .map_err(err)?;
            f.call::<()>((p, -1, 0)).map_err(err)
        } else {
            self.l
                .load(&a.path[5..])
                .call::<()>((p, a.id, 0))
                .map_err(err)
        }
    }
    pub fn tick(&self, id: usize) {
        let v = self.timers.borrow().get(&id).cloned();
        if let Some((one, f)) = v {
            if one {
                unsafe {
                    KillTimer(self.h, id);
                }
                self.timers.borrow_mut().remove(&id);
            }
            if let Err(e) = f.call::<()>(()) {
                unsafe { error(&e.to_string()) }
            }
        }
    }
    pub fn gesture(&self, s: &str) -> bool {
        let f = self.bindings.borrow().get(s).cloned();
        f.is_some_and(|x| x.call::<()>(("", 0, 0)).is_ok())
    }
    unsafe fn install(&self) -> mlua::Result<()> {
        let h = self.h;
        let l = &self.l;
        let g = l.globals();
        macro_rules! api {
            ($n:expr,$f:expr) => {
                g.set($n, l.create_function($f)?)?
            };
        }
        for k in [
            "WONRUN_HOME",
            "WONRUN_ROOT",
            "WONRUN_DRIVE",
            "WONRUN_SYS",
            "WONRUN_CONFIG_PATH",
            "WONRUN_EXPLORER",
            "Desktop",
            "Programs",
            "CommonDesktop",
            "CommonPrograms",
        ] {
            let value = std::env::var(k).unwrap_or_default();
            if k.starts_with("WONRUN_") {
                g.set(k.replace("WONRUN_", "ALMRUN_"), value.clone())?
            }
            g.set(k, value)?
        }
        api!("loadfile", |l, s: String| {
            match read(&s)
                .map_err(mlua::Error::external)
                .and_then(|code| l.load(code).set_name(s).into_function())
            {
                Ok(f) => Ok((Some(f), None::<String>)),
                Err(e) => Ok((None, Some(e.to_string()))),
            }
        });
        let list = self.list.clone();
        let dup = Ini::config(&read(CFG).unwrap_or_default()).on("DuplicateCMD");
        api!("AddCommand", move |l,
                                 (v, p, a): (
            Value,
            Option<String>,
            Option<String>
        )| {
            let mut list = list.borrow_mut();
            let id = list.len() as i32 + 1;
            let mut item = Item {
                id: -1,
                ..Item::default()
            };
            match v {
                Value::Table(t) => {
                    let get = |k: &str| t.get::<String>(k).unwrap_or_default();
                    item.name = get("name");
                    item.key = get("key");
                    item.desc = get("desc");
                    item.work = get("workDir");
                    item.gesture = gesture(&get("gesture"));
                    match t.get::<Value>("cmd")? {
                        Value::Function(f) => {
                            l.set_named_registry_value(&format!("cmd{id}"), f)?;
                            item.lua = id
                        }
                        Value::String(s) => (item.path, item.args) = split(&s.to_string_lossy()),
                        _ => return Ok(-1),
                    }
                }
                Value::String(n) => {
                    item.name = n.to_string_lossy();
                    item.path = p.unwrap_or_default();
                    item.args = a.unwrap_or_default()
                }
                _ => return Ok(-1),
            }
            if item.name.is_empty()
                || list.iter().any(|a| {
                    (!dup && a.name.eq_ignore_ascii_case(&item.name))
                        || (!item.gesture.is_empty() && a.gesture == item.gesture)
                        || (!item.key.is_empty() && key(&a.key) == key(&item.key))
                })
            {
                return Ok(-1);
            }
            list.push(item);
            PostMessageW(h, WM_APP + 16, 0, 0);
            Ok(0xa800 + id - 1)
        });
        for (n, enable) in [("EnableCommandKey", true), ("DisableCommandKey", false)] {
            let d = self.disabled.clone();
            api!(n, move |_, id: i32| {
                let mut d = d.borrow_mut();
                d.retain(|i| *i != id);
                if !enable {
                    d.push(id)
                }
                PostMessageW(h, WM_APP + 16, 0, 0);
                Ok(())
            });
        }
        let gestures = self.bindings.clone();
        api!("RegisterGesture", move |_, (s, f): (String, Function)| {
            let s = gesture(&s);
            if s.is_empty() {
                return Ok(false);
            }
            gestures.borrow_mut().insert(s, f);
            Ok(true)
        });
        let gestures = self.bindings.clone();
        api!("ClearGesture", move |_, ()| {
            gestures.borrow_mut().clear();
            Ok(())
        });
        let timers = self.timers.clone();
        api!(
            "SetTimer",
            move |_, (ms, once, f): (u32, bool, Function)| {
                let mut t = timers.borrow_mut();
                static NEXT: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(101);
                let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let id = SetTimer(h, id, ms, None);
                if id != 0 {
                    t.insert(id, (once, f));
                }
                Ok(id)
            }
        );
        let timers = self.timers.clone();
        api!("ClearTimer", move |_, id: usize| {
            timers.borrow_mut().remove(&id);
            KillTimer(h, id);
            Ok(())
        });
        api!("ReConfig", move |_, ()| {
            PostMessageW(h, WM_APP + 17, 0, 0);
            Ok(())
        });
        api!("TestConfig", move |_, ()| {
            PostMessageW(h, WM_APP + 18, 0, 0);
            Ok(())
        });
        api!("DbgLog", |_, s: Variadic<Value>| {
            let text = s
                .iter()
                .map(|v| v.to_string().unwrap_or_default())
                .collect::<Vec<_>>()
                .join(" ");
            debug(&text);
            Ok(())
        });
        api!("Config", |_, (k, v): (Value, Value)| {
            let mut c = Ini::config(&read(CFG).map_err(mlua::Error::external)?);
            if let Value::Table(t) = k {
                for pair in t.pairs::<Value, Value>() {
                    let (k, v) = pair?;
                    if !k.is_string() {
                        break;
                    }
                    c.set("lua", &k.to_string()?, &v.to_string()?)
                }
            } else if v.is_nil() {
                return Ok(Some(c.at("lua", &k.to_string()?).to_string()));
            } else {
                c.set("lua", &k.to_string()?, &v.to_string()?)
            }
            persist(&c).map_err(mlua::Error::external)?;
            Ok(None::<String>)
        });
        api!("ShellExecute", |_,
                              (p, a, d, s): (
            String,
            Option<String>,
            Option<String>,
            Option<String>
        )| Ok(shell(
            &expand(&p),
            &a.unwrap_or_default(),
            &d.unwrap_or_default(),
            match s.as_deref() {
                Some("max") => 3,
                Some("min") => 2,
                Some("hide") => 0,
                _ => 1,
            },
            false
        )
        .is_ok()));
        api!("Sleep", |_, ms: u32| {
            Sleep(ms);
            Ok(())
        });
        api!("EnterKey", |_, keys: Variadic<String>| {
            for k in keys.iter() {
                press(k)
            }
            Ok(())
        });
        api!("EnterText", |_, s: String| {
            Sleep(300);
            for ch in s.encode_utf16() {
                for flag in [0, KEYEVENTF_KEYUP] {
                    let input = INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wScan: ch,
                                dwFlags: KEYEVENTF_UNICODE | flag,
                                ..zeroed()
                            },
                        },
                    };
                    SendInput(1, &input, size_of::<INPUT>() as i32);
                }
            }
            Ok(())
        });
        api!("InputBox", move |_,
                               (msg, cap, default): (
            String,
            Option<String>,
            Option<String>
        )| Ok(input(
            h,
            &msg,
            &cap.unwrap_or("WonRun".into()),
            &default.unwrap_or_default()
        )));
        api!("MessageBox", move |_,
                                 (msg, cap, style): (
            String,
            Option<String>,
            Option<u32>
        )| Ok(MessageBoxW(
            h,
            w(&msg).as_ptr(),
            w(&cap.unwrap_or("WonRun".into())).as_ptr(),
            style.unwrap_or(0)
        )));
        api!("wxURL", |l, (url, proxy): (String, Option<String>)| l
            .create_string(urlget(&url, proxy)));
        api!("GetForegroundWindow", |_, ()| Ok(GetForegroundWindow()));
        api!("SetForegroundWindow", |_, h: isize| Ok(
            SetForegroundWindow(h) != 0
        ));
        api!("WinGetTitle", |_, ()| Ok(title(GetForegroundWindow())));
        api!("GetWindowText", |_, h: isize| Ok(title(h)));
        api!("SetWindowText", |_, (a, b): (String, String)| {
            set(find(&a), &b);
            Ok(())
        });
        api!("MoveWindow", |_, (a, x, y): (String, i32, i32)| Ok(
            SetWindowPos(find(&a), 0, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER) != 0
        ));
        api!("SetWindowSize", |_, (a, x, y): (String, i32, i32)| Ok(
            SetWindowPos(find(&a), 0, 0, 0, x, y, SWP_NOMOVE | SWP_NOZORDER) != 0
        ));
        api!("GetWindowRect", |_, h: isize| {
            let mut r = zeroed();
            GetWindowRect(h, &mut r);
            Ok((r.left, r.top, r.right - r.left, r.bottom - r.top))
        });
        api!("SetWindowPos", |_,
                              (h, x, y, a, b): (
            isize,
            i32,
            i32,
            i32,
            i32
        )| Ok(SetWindowPos(
            h,
            0,
            x,
            y,
            a,
            b,
            SWP_NOZORDER
        ) != 0));
        api!("SetTopMost", |_, (s, on): (String, Option<bool>)| Ok(
            SetWindowPos(
                find(&s),
                if on.unwrap_or(true) {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                },
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE
            ) != 0
        ));
        for (n, v) in [
            ("WinShow", 5),
            ("WinHide", 0),
            ("WinRestore", 9),
            ("WinMinimize", 6),
            ("WinMaximize", 3),
        ] {
            api!(n, move |_, s: String| Ok(ShowWindow(find(&s), v) != 0));
        }
        api!("WinClose", |_, s: String| Ok(PostMessageW(
            find(&s),
            WM_CLOSE,
            0,
            0
        ) != 0));
        api!("ShowWindow", |_, (h, v): (isize, Option<i32>)| Ok(
            ShowWindow(h, v.unwrap_or(5)) != 0
        ));
        api!("IsZoomed", |_, h: isize| Ok(IsZoomed(h) != 0));
        api!("IsIconic", |_, h: isize| Ok(IsIconic(h) != 0));
        api!("IsWindowVisible", |_, h: isize| Ok(IsWindowVisible(h) != 0));
        api!("FindWindowEx", |_,
                              (parent, class, t): (
            isize,
            Option<String>,
            Option<String>
        )| {
            let c = class.map(|s| w(&s));
            let t = t.map(|s| w(&s));
            Ok(FindWindowExW(
                parent,
                0,
                c.as_ref().map_or(null(), |v| v.as_ptr()),
                t.as_ref().map_or(null(), |v| v.as_ptr()),
            ))
        });
        api!("GetClipboardData", move |_, ()| Ok(clip(h, None)));
        api!("SetClipboardData", move |_, s: String| {
            clip(h, Some(&s));
            Ok(())
        });
        api!("GetCursorPos", |_, ()| {
            let mut p = zeroed();
            GetCursorPos(&mut p);
            Ok((p.x, p.y))
        });
        api!("SetCursorPos", |_, (x, y): (i32, i32)| Ok(SetCursorPos(
            x, y
        ) != 0));
        api!("GetCurrentDirectory", |_, ()| Ok(std::env::current_dir()?
            .to_string_lossy()
            .into_owned()));
        api!("GetTempPath", |_, ()| Ok(std::env::temp_dir()
            .to_string_lossy()
            .into_owned()));
        api!("GetHomeDir", |_, ()| Ok(folder(40)));
        api!("GetDesktopDir", |_, ()| Ok(folder(16)));
        api!("GetShellFolder", |_, id: Option<i32>| Ok(folder(
            id.unwrap_or(0)
        )));
        api!("FileExists", |_, s: String| Ok(Path::new(&s).is_file()));
        api!("DirExists", |_, s: String| Ok(Path::new(&s).is_dir()));
        api!("ListDir", |_,
                         (p, m, d): (
            String,
            Option<String>,
            Option<i32>
        )| {
            let mut out = vec![];
            let mut inc = m.unwrap_or_default();
            if inc.starts_with('.') {
                inc.insert(0, '*')
            }
            scan(
                Path::new(&p),
                &Item {
                    inc,
                    ..Item::default()
                },
                d.unwrap_or(0),
                &mut out,
            );
            Ok(out
                .into_iter()
                .take(50000)
                .map(|x| x.path)
                .collect::<Vec<_>>())
        });
        api!("GetEnv", |_, s: String| Ok(std::env::var(s).ok()));
        api!("SetEnv", |_, (k, v): (String, String)| {
            if !k.is_empty() && !k.contains(['=', '\0']) && !v.contains('\0') {
                std::env::set_var(k, v)
            }
            Ok(())
        });
        api!("EmptyRecycleBin", move |_, ()| Ok(SHEmptyRecycleBinW(
            h,
            null(),
            0
        ) == 0));
        l.load(include_str!("aliases.lua")).exec()
    }
}
unsafe fn find(s: &str) -> HWND {
    if s.is_empty() {
        GetForegroundWindow()
    } else {
        FindWindowW(null(), w(s).as_ptr())
    }
}
unsafe fn urlget(url: &str, proxy: Option<String>) -> Vec<u8> {
    use windows_sys::Win32::Networking::WinInet::*;
    let p = proxy.map(|s| w(&s));
    let session = InternetOpenW(
        w("WonRun").as_ptr(),
        if p.is_some() { 3 } else { 0 },
        p.as_ref().map_or(null(), |v| v.as_ptr()),
        null(),
        0,
    );
    if session.is_null() {
        return b"Error: InternetOpen".to_vec();
    }
    let handle = InternetOpenUrlW(
        session,
        w(url).as_ptr(),
        null(),
        0,
        INTERNET_FLAG_NO_CACHE_WRITE,
        0,
    );
    let mut out = vec![];
    if handle.is_null() {
        out = b"Error: InternetOpenUrl".to_vec()
    } else {
        let mut b = [0u8; 8192];
        let mut n = 0;
        while InternetReadFile(handle, b.as_mut_ptr().cast(), 8192, &mut n) != 0 && n != 0 {
            out.extend(&b[..n as usize]);
            if out.len() > 8388608 {
                out = b"Error: response too large".to_vec();
                break;
            }
        }
        InternetCloseHandle(handle);
    }
    InternetCloseHandle(session);
    out
}
pub unsafe fn input(h: HWND, msg: &str, caption: &str, default: &str) -> Option<String> {
    let inst = GetModuleHandleW(null());
    let win = CreateWindowExW(
        WS_EX_DLGMODALFRAME,
        w("STATIC").as_ptr(),
        w(caption).as_ptr(),
        WS_POPUP | WS_CAPTION | WS_SYSMENU,
        250,
        250,
        450,
        180,
        h,
        0,
        inst,
        null(),
    );
    let control = |class: &str, s: &str, x, y, width, style| {
        CreateWindowExW(
            0,
            w(class).as_ptr(),
            w(s).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            x,
            y,
            width,
            28,
            win,
            0,
            inst,
            null(),
        )
    };
    control("STATIC", msg, 12, 8, 420, 0);
    let pass = default.starts_with('*');
    let edit = control(
        "EDIT",
        if pass { "" } else { default },
        12,
        44,
        420,
        WS_BORDER | if pass { ES_PASSWORD as u32 } else { 0 },
    );
    let ok = control("BUTTON", "确定", 210, 91, 100, 0);
    let cancel = control("BUTTON", "取消", 320, 91, 100, 0);
    EnableWindow(h, 0);
    ShowWindow(win, SW_SHOW);
    SetFocus(edit);
    let mut m: MSG = zeroed();
    let mut result = None;
    while IsWindow(win) != 0 && GetMessageW(&mut m, 0, 0, 0) > 0 {
        if (m.message == WM_KEYDOWN && m.wParam == 13)
            || (m.message == WM_LBUTTONUP && m.hwnd == ok)
        {
            result = Some(title(edit));
            break;
        }
        if (m.message == WM_KEYDOWN && m.wParam == 27)
            || (m.message == WM_LBUTTONUP && m.hwnd == cancel)
        {
            break;
        }
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    EnableWindow(h, 1);
    DestroyWindow(win);
    result
}

pub unsafe fn worker(code: &str, args: &str) -> Result<()> {
    let engine = Engine::new(0, true)?;
    let l = &engine.l;
    l.globals().set("args", args).map_err(err)?;
    l.globals().set("cmdID", 0).map_err(err)?;
    l.load(code).exec().map_err(err)
}

// Match the temporary engine in AddCmdDlg. No references escape to the host.
pub unsafe fn test_code(code: &str) -> Result<()> {
    let engine = Engine::new(0, true)?;
    let l = &engine.l;
    let noop = l
        .create_function(|_, _: Variadic<Value>| Ok(()))
        .map_err(err)?;
    for name in "AddCommand addCommand EnableCommandKey enableCommandKey DisableCommandKey disableCommandKey ReConfig TestConfig ReloadScripts RunConfig SetTimer setTimer ClearTimer clearTimer RegisterGesture registerGesture ClearGesture clearGesture InputBox".split_whitespace(){
        l.globals().set(name,noop.clone()).map_err(err)?;
    }
    l.load(code).set_name("Lua test").exec().map_err(err)
}
