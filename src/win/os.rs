use super::*;
pub fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn str16(s: &[u16]) -> String {
    String::from_utf16_lossy(s.split(|x| *x == 0).next().unwrap_or_default())
}
pub unsafe fn title(h: HWND) -> String {
    let mut b = vec![0; GetWindowTextLengthW(h).clamp(0, 1048576) as usize + 1];
    GetWindowTextW(h, b.as_mut_ptr(), b.len() as i32);
    str16(&b)
}
pub unsafe fn set(h: HWND, s: &str) {
    SetWindowTextW(h, w(s).as_ptr());
}
pub unsafe fn error(s: &str) {
    MessageBoxW(0, w(s).as_ptr(), w("WonRun").as_ptr(), MB_ICONERROR);
}
pub unsafe fn shell(p: &str, a: &str, d: &str, show: i32, admin: bool) -> Result<()> {
    let dir = w(d);
    let r = ShellExecuteW(
        0,
        w(if admin { "runas" } else { "open" }).as_ptr(),
        w(p).as_ptr(),
        w(a).as_ptr(),
        if d.is_empty() { null() } else { dir.as_ptr() },
        show,
    );
    if r <= 32 {
        return Err(std::io::Error::from_raw_os_error(r as i32).into());
    }
    Ok(())
}
pub unsafe fn folder(id: i32) -> String {
    let mut b = [0; 260];
    SHGetFolderPathW(0, id, 0, 0, b.as_mut_ptr());
    str16(&b)
}
pub unsafe fn env_init() -> Result<()> {
    let path = std::env::current_exe()?;
    let dir = path.parent().unwrap();
    std::env::set_current_dir(dir)?;
    let home = dir.to_string_lossy();
    for (k, v) in [
        ("WONRUN_HOME", &*home),
        ("WONRUN_ROOT", &home),
        ("WONRUN_CONFIG_PATH", &home),
        ("WONRUN_SYS", "x64"),
        ("WONRUN_EXPLORER", "explorer"),
        ("WONRUN_DRIVE", home.get(..2).unwrap_or("")),
    ] {
        std::env::set_var(k, v)
    }
    for (k, id) in [
        ("Desktop", 16),
        ("Programs", 2),
        ("CommonPrograms", 23),
        ("CommonDesktop", 25),
    ] {
        std::env::set_var(k, folder(id))
    }
    Ok(())
}
pub unsafe fn clip(h: HWND, put: Option<&str>) -> String {
    use windows_sys::Win32::System::{DataExchange::*, Memory::*};
    let mut out = String::new();
    if OpenClipboard(h) == 0 {
        return out;
    }
    if let Some(v) = put {
        let s = w(v);
        let mem = GlobalAlloc(GMEM_MOVEABLE, s.len() * 2);
        let p = GlobalLock(mem) as *mut u16;
        if !p.is_null() {
            std::ptr::copy_nonoverlapping(s.as_ptr(), p, s.len());
            GlobalUnlock(mem);
            EmptyClipboard();
            if SetClipboardData(13, mem as isize) == 0 {
                GlobalFree(mem);
            }
        }
    } else {
        let m = GetClipboardData(13) as *mut std::ffi::c_void;
        if !m.is_null() {
            let ptr = GlobalLock(m) as *const u16;
            if !ptr.is_null() {
                out = str16(std::slice::from_raw_parts(ptr, GlobalSize(m) / 2));
                GlobalUnlock(m);
            }
        }
    }
    CloseClipboard();
    out
}
pub unsafe fn press(s: &str) {
    if let Some((m, k)) = key(s) {
        let mut keys = vec![];
        for (bit, vk) in [(1, 18), (2, 17), (4, 16), (8, 91)] {
            if m & bit != 0 {
                keys.push(vk)
            }
        }
        keys.push(k as u8);
        for &x in &keys {
            keybd_event(x, 0, 0, 0)
        }
        for &x in keys.iter().rev() {
            keybd_event(x, 0, KEYEVENTF_KEYUP, 0)
        }
    }
}
pub unsafe fn instance(path: &str) -> bool {
    unsafe extern "system" fn visit(h: HWND, l: isize) -> i32 {
        let (target, found) = &mut *(l as *mut (String, bool));
        if IsWindowVisible(h) == 0 {
            return 1;
        }
        let s = process(h);
        if !s.is_empty()
            && (s.eq_ignore_ascii_case(target)
                || Path::new(&s)
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(target)))
        {
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
            *found = true;
            return 0;
        }
        1
    }
    let filename = Item::file(path).name;
    let mut data = (filename.clone(), false);
    EnumWindows(Some(visit), &mut data as *mut _ as isize);
    if data.1 {
        return true;
    }
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
    if snap == INVALID_HANDLE_VALUE {
        return false;
    }
    let mut e: PROCESSENTRY32W = zeroed();
    e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
    let mut ok = Process32FirstW(snap, &mut e);
    while ok != 0 {
        if str16(&e.szExeFile).eq_ignore_ascii_case(&filename) {
            CloseHandle(snap);
            MessageBoxW(
                0,
                w("程序已经在运行").as_ptr(),
                w("WonRun").as_ptr(),
                MB_ICONINFORMATION,
            );
            return true;
        }
        ok = Process32NextW(snap, &mut e)
    }
    CloseHandle(snap);
    false
}
pub unsafe fn process(h: HWND) -> String {
    let mut id = 0;
    GetWindowThreadProcessId(h, &mut id);
    let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
    let mut b = [0; 1024];
    let mut n = 1024;
    if p != 0 {
        QueryFullProcessImageNameW(p, 0, b.as_mut_ptr(), &mut n);
        CloseHandle(p);
    }
    str16(&b)
}
pub unsafe fn dialog(h: HWND, save: bool) -> Option<String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut f: OPENFILENAMEW = zeroed();
    let mut buf = [0; 32768];
    f.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    f.hwndOwner = h;
    f.lpstrFile = buf.as_mut_ptr();
    f.nMaxFile = 32768;
    f.Flags = OFN_NOCHANGEDIR
        | if save {
            OFN_OVERWRITEPROMPT
        } else {
            OFN_FILEMUSTEXIST
        };
    let ext = w("ini");
    if save {
        f.lpstrDefExt = ext.as_ptr()
    }
    let ok = if save {
        GetSaveFileNameW(&mut f)
    } else {
        GetOpenFileNameW(&mut f)
    };
    (ok != 0).then(|| str16(&buf))
}
pub unsafe fn everything(h: HWND, request: u32, q: &str, c: &Ini) {
    let ev = FindWindowW(w("EVERYTHING_TASKBAR_NOTIFICATION").as_ptr(), null());
    if ev == 0 {
        return;
    }
    let mut data: Vec<u8> = [
        h as u32,
        request,
        if c.on("everything/MatchPath") { 4 } else { 0 },
        0,
        500,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    data.extend(w(q).into_iter().flat_map(u16::to_le_bytes));
    send(ev, h, 2, &data)
}
pub unsafe fn send(dest: HWND, h: HWND, tag: usize, data: &[u8]) {
    let cd = COPYDATASTRUCT {
        dwData: tag,
        cbData: data.len() as u32,
        lpData: data.as_ptr() as *mut _,
    };
    SendMessageTimeoutW(
        dest,
        WM_COPYDATA,
        h as usize,
        &cd as *const _ as isize,
        SMTO_ABORTIFHUNG,
        1200,
        null_mut(),
    );
}
pub fn results(d: &[u8]) -> Option<Vec<Item>> {
    let word = |i| Some(u32::from_le_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize);
    let count = word(20)?;
    if count > 500 || 28 + count * 12 > d.len() {
        return None;
    }
    let string = |i| {
        let off = word(i)?;
        if off < 28 + count * 12 || off % 2 != 0 {
            return None;
        }
        let mut v = vec![];
        for x in d.get(off..)?.chunks_exact(2).take(32768) {
            let ch = u16::from_le_bytes([x[0], x[1]]);
            if ch == 0 {
                return Some(String::from_utf16_lossy(&v));
            }
            v.push(ch)
        }
        None
    };
    let mut out = vec![];
    for i in 0..count {
        let n = 32 + i * 12;
        let file = string(n)?;
        let dir = string(n + 4)?;
        let mut a = Item::file(&Path::new(&dir).join(&file).to_string_lossy());
        a.from_everything = true;
        a.name = format!("[E] {file}");
        out.push(a)
    }
    Some(out)
}
pub unsafe fn choose_dir(h: HWND) -> Option<String> {
    use std::ffi::c_void;
    #[repr(C)]
    struct Info {
        owner: isize,
        root: *const c_void,
        display: *mut u16,
        title: *const u16,
        flags: u32,
        callback: usize,
        param: isize,
        image: i32,
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHBrowseForFolderW(info: *const Info) -> *mut c_void;
        fn SHGetPathFromIDListW(p: *const c_void, path: *mut u16) -> i32;
    }
    let mut display = [0; 260];
    let mut info: Info = zeroed();
    info.owner = h;
    info.display = display.as_mut_ptr();
    info.flags = BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE;
    let p = SHBrowseForFolderW(&info);
    if p.is_null() {
        return None;
    }
    let mut buf = [0; 260];
    let ok = SHGetPathFromIDListW(p, buf.as_mut_ptr());
    windows_sys::Win32::System::Com::CoTaskMemFree(p.cast());
    (ok != 0).then(|| str16(&buf))
}
pub fn debug(s: &str) {
    if std::env::var_os("WONRUN_DEBUG").is_none() {
        return;
    }
    use std::io::Write;
    if let Ok(mut f) = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("wonrun_debug.log")
    {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        let _ = writeln!(f, "[{}] {s}", now.as_secs());
    }
}
