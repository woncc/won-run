use super::*;
use windows_sys::{
    Win32::System::{Com::*, Registry::*},
    core::GUID,
};
type Ptr = *mut std::ffi::c_void;
struct Object(Ptr);
impl Object {
    unsafe fn method(&self, n: usize) -> Ptr {
        *(*(self.0 as *const *const Ptr)).add(n)
    }
}
impl Drop for Object {
    fn drop(&mut self) {
        unsafe {
            let release: unsafe extern "system" fn(Ptr) -> u32 =
                std::mem::transmute(self.method(2));
            release(self.0);
        }
    }
}
// IShellLinkW and IPersistFile methods in their documented IUnknown vtable order.
unsafe fn link(path: &str, target: Option<&str>) -> Result<String> {
    let cls = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    let iid = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    let persist = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    let mut p = null_mut();
    anyhow::ensure!(
        CoCreateInstance(&cls, null_mut(), CLSCTX_INPROC_SERVER, &iid, &mut p) >= 0,
        "无法创建 ShellLink"
    );
    let obj = Object(p);
    let qi: unsafe extern "system" fn(Ptr, *const GUID, *mut Ptr) -> i32 =
        std::mem::transmute(obj.method(0));
    let mut file = null_mut();
    anyhow::ensure!(qi(p, &persist, &mut file) >= 0, "IPersistFile");
    let f = Object(file);
    if let Some(t) = target {
        let set_path: unsafe extern "system" fn(Ptr, *const u16) -> i32 =
            std::mem::transmute(obj.method(20));
        let save: unsafe extern "system" fn(Ptr, *const u16, i32) -> i32 =
            std::mem::transmute(f.method(6));
        anyhow::ensure!(
            set_path(p, w(t).as_ptr()) >= 0 && save(file, w(path).as_ptr(), 1) >= 0,
            "快捷方式保存失败"
        );
        Ok(t.to_owned())
    } else {
        let load: unsafe extern "system" fn(Ptr, *const u16, u32) -> i32 =
            std::mem::transmute(f.method(5));
        let get_path: unsafe extern "system" fn(Ptr, *mut u16, i32, Ptr, u32) -> i32 =
            std::mem::transmute(obj.method(3));
        let mut buf = [0; 32768];
        anyhow::ensure!(
            load(file, w(path).as_ptr(), 0) >= 0
                && get_path(p, buf.as_mut_ptr(), 32768, null_mut(), 4) == 0
                && buf[0] != 0,
            "快捷方式解析失败"
        );
        Ok(str16(&buf))
    }
}
pub unsafe fn resolve(p: &str) -> String {
    if p.to_ascii_lowercase().ends_with(".lnk") {
        if let Ok(t) = link(p, None) {
            return expand(&t);
        }
    }
    p.to_owned()
}
pub unsafe fn apply(old: &Ini, c: &Ini) -> Result<()> {
    let exe = std::env::current_exe()?.to_string_lossy().into_owned();
    if old.on("AddToSendTo") != c.on("AddToSendTo") {
        let dir = folder(9);
        anyhow::ensure!(!dir.is_empty(), "SendTo");
        let path = format!("{dir}\\WonRun.lnk");
        if Path::new(&path).exists() {
            anyhow::ensure!(
                resolve(&path).eq_ignore_ascii_case(&exe),
                "发送到已有其他 WonRun 快捷方式"
            );
            if !c.on("AddToSendTo") {
                fs::remove_file(path)?
            }
        } else if c.on("AddToSendTo") {
            link(&path, Some(&exe))?;
        }
    }
    let fast = |cfg: &Ini| cfg.on("AutoRun") && cfg.on("FastLogin");
    if old.on("AutoRun") != c.on("AutoRun") || fast(old) != fast(c) {
        if fast(c) {
            login(&exe, "create")?;
            if let Err(e) = run_key(&exe, false) {
                login(&exe, "remove")?;
                return Err(e);
            }
        } else {
            run_key(&exe, c.on("AutoRun"))?;
            if fast(old)
                && let Err(e) = login(&exe, "remove")
            {
                if c.on("AutoRun") {
                    run_key(&exe, false)?;
                }
                return Err(e);
            }
        }
    }
    Ok(())
}
fn login(exe: &str, action: &str) -> Result<()> {
    use std::os::windows::process::CommandExt;
    let mut buf = [0u16; 32768];
    let n = unsafe {
        windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(buf.as_mut_ptr(), 32768)
    };
    anyhow::ensure!(n > 0 && n < 32768, "系统目录不可用");
    let bin = Path::new(&str16(&buf)).join(r"WindowsPowerShell\v1.0\powershell.exe");
    let status = std::process::Command::new(bin)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("login.ps1"),
        ])
        .env("WONRUN_LOGIN_EXE", exe)
        .env("WONRUN_LOGIN_ACTION", action)
        .creation_flags(CREATE_NO_WINDOW)
        .status()?;
    anyhow::ensure!(
        status.success(),
        "无法更改本用户登录任务，请检查同名任务或策略。可取消快速登录启动后重试。"
    );
    Ok(())
}
unsafe fn run_key(exe: &str, enable: bool) -> Result<()> {
    let sub = w("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let name = w("WonRun");
    let mut h = 0;
    anyhow::ensure!(
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            null(),
            0,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            null(),
            &mut h,
            null_mut()
        ) == 0,
        "无法打开启动项"
    );
    let cmd = w(&format!("\"{exe}\" -min"));
    let mut data = vec![0u16; 32768];
    let mut size = 65536;
    let read = RegQueryValueExW(
        h,
        name.as_ptr(),
        null(),
        null_mut(),
        data.as_mut_ptr().cast(),
        &mut size,
    );
    let status = if read != ERROR_FILE_NOT_FOUND && (read != 0 || str16(&data) != str16(&cmd)) {
        ERROR_ALREADY_EXISTS
    } else if enable {
        RegSetValueExW(
            h,
            name.as_ptr(),
            0,
            REG_SZ,
            cmd.as_ptr().cast(),
            (cmd.len() * 2) as u32,
        )
    } else if read == 0 {
        RegDeleteValueW(h, name.as_ptr())
    } else {
        0
    };
    RegCloseKey(h);
    anyhow::ensure!(status == 0, "启动项未修改，错误 {status}");
    Ok(())
}
pub(super) unsafe fn shortcut() -> Result<()> {
    let dir = folder(2);
    anyhow::ensure!(!dir.is_empty());
    let path = format!("{dir}\\WonRun.lnk");
    let exe = std::env::current_exe()?.to_string_lossy().into_owned();
    anyhow::ensure!(
        !Path::new(&path).exists() || resolve(&path).eq_ignore_ascii_case(&exe),
        "已存在另一份 WonRun 快捷方式"
    );
    link(&path, Some(&exe))?;
    Ok(())
}
