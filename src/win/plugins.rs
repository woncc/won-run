use super::*;
use abi::*;
use std::sync::Mutex;
pub static BINDS: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
static PENDING: Mutex<Vec<String>> = Mutex::new(Vec::new());
unsafe extern "C" fn main(h: isize) -> isize {
    h
}
unsafe extern "C" fn exec(h: isize, s: W) -> i32 {
    let seq = gesture(&string(s));
    if seq.is_empty() {
        return 0;
    }
    PENDING.lock().unwrap().push(seq);
    PostMessageW(h, WM_APP + 15, 0, 0)
}
pub fn pending() -> Vec<String> {
    std::mem::take(&mut *PENDING.lock().unwrap())
}
unsafe extern "C" fn hint(_: isize, s: W, p: *mut u16, n: u32) -> i32 {
    let seq = gesture(&string(s));
    if let Some((_, name)) = BINDS.lock().unwrap().iter().find(|x| x.0 == seq) {
        copy(name, p, n);
        return 1;
    }
    0
}
fn path(s: &str) -> String {
    if s.contains(['/', '\\', ':']) || s.starts_with('.') || s.is_empty() {
        return String::new();
    }
    format!(
        "{}\\plugins\\{s}\\",
        std::env::var("WONRUN_HOME").unwrap_or_default()
    )
}
unsafe extern "C" fn dir(_: isize, s: W, p: *mut u16, n: u32) {
    copy(&path(&string(s)), p, n)
}
unsafe extern "C" fn int(_: isize, s: W, a: W, b: W, d: i32) -> i32 {
    let name = string(s);
    let dir = path(&name);
    if dir.is_empty() {
        return d;
    }
    Ini::parse(&read(format!("{dir}{name}.ini")).unwrap_or_default())
        .at(&string(a), &string(b))
        .parse()
        .unwrap_or(d)
}
unsafe extern "C" fn log(_: isize, s: W) {
    debug(&string(s))
}
static HOST: Host = Host {
    ver: 3,
    main,
    exec,
    hint,
    int,
    log,
    dir,
};
pub struct Plugin {
    lib: isize,
    pub name: String,
    pub api: *mut Api,
}
impl Drop for Plugin {
    fn drop(&mut self) {
        unsafe {
            if let Some(stop) = (*self.api).stop {
                stop()
            }
            FreeLibrary(self.lib);
        }
    }
}
pub unsafe fn load(h: HWND) -> Vec<Plugin> {
    let mut v = vec![];
    for e in fs::read_dir("plugins").into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if Ini::parse(&read(CFG).unwrap_or_default()).at("plugins", &name) == "0"
            || name.starts_with('_')
        {
            continue;
        }
        let dll = e.path().join(format!("{name}.dll"));
        if !dll.is_file() {
            continue;
        }
        let lib = LoadLibraryExW(
            w(&std::path::absolute(dll).unwrap().to_string_lossy()).as_ptr(),
            0,
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
        );
        if lib == 0 {
            continue;
        }
        if let Some(ptr) = GetProcAddress(lib, c"AlmrunGetPlugin".as_ptr().cast()) {
            let get: unsafe extern "C" fn() -> *mut Api = std::mem::transmute(ptr);
            let api = get();
            if !api.is_null()
                && (*api).ver == 3
                && (*api).kinds & 31 != 0
                && (*api).apply.is_some()
                && (*api).stop.is_some()
                && string((*api).name).eq_ignore_ascii_case(&name)
                && (*api).init.is_some_and(|f| f(api, &HOST, h) != 0)
            {
                v.push(Plugin { lib, name, api });
                continue;
            }
        }
        FreeLibrary(lib);
    }
    v
}
pub unsafe fn items(plugins: &[Plugin], q: Option<&str>) -> Vec<Item> {
    let mut a = vec![];
    for pl in plugins {
        let api = &*pl.api;
        let mut p = null();
        let len = if let Some(s) = q {
            if s.is_empty()
                || api.kinds & 8 == 0
                || !api.query.is_some_and(|f| f(w(s).as_ptr(), &mut p) != 0)
            {
                continue;
            }
            1024
        } else if api.kinds & 4 != 0 {
            api.list.map_or(0, |f| f(&mut p)).min(100000)
        } else {
            0
        };
        if p.is_null() {
            continue;
        }
        for i in 0..len {
            let b = &*p.add(i as usize);
            if b.id.is_null() {
                break;
            }
            a.push((
                b.score,
                Item {
                    id: -2,
                    name: string(b.name),
                    desc: string(b.desc),
                    args: string(b.args),
                    path: string(b.path),
                    callback: string(b.id),
                    plugin: pl.name.clone(),
                    ..Item::default()
                },
            ))
        }
    }
    if q.is_some() {
        a.sort_by_key(|x| std::cmp::Reverse(x.0))
    }
    a.into_iter().map(|x| x.1).collect()
}

pub fn stamp() -> Vec<(String, u64)> {
    let mut out = vec![];
    for e in fs::read_dir("plugins").into_iter().flatten().flatten() {
        let s = e.file_name().to_string_lossy().into_owned();
        let path = e.path().join(format!("{s}.dll"));
        if let Ok(t) = path.metadata().and_then(|m| m.modified()) {
            out.push((
                s,
                t.duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64,
            ))
        }
    }
    out.sort();
    out
}
