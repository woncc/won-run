use super::*;
use windows_sys::Win32::Networking::WinInet::*;
pub(super) const LATEST: &str = "https://github.com/woncc/won-run/releases/latest";

pub(super) const MODE: &str = "--wonrun-check-release";

// Only the fixed GitHub endpoint runs in the short-lived process. Keep the
// scheduling, version comparison and prompts in the launcher.
pub(super) unsafe fn probe() {
    use std::io::Write;
    if let Some([a, b, c]) = latest() {
        let _ = writeln!(
            std::io::stdout().lock(),
            "/woncc/won-run/releases/tag/v{a}.{b}.{c}"
        );
    }
}

unsafe fn check() -> Option<[u32; 3]> {
    let Ok(output) =
        std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg(MODE).output())
    else {
        return latest();
    };
    if !output.status.success() {
        return None;
    }
    release_version(std::str::from_utf8(&output.stdout).ok()?.trim())
}

unsafe fn latest() -> Option<[u32; 3]> {
    let session = InternetOpenW(w("WonRun").as_ptr(), 0, null(), null(), 0);
    if session.is_null() {
        return None;
    }
    let ms = 6000u32;
    for opt in [
        INTERNET_OPTION_CONNECT_TIMEOUT,
        INTERNET_OPTION_RECEIVE_TIMEOUT,
        INTERNET_OPTION_SEND_TIMEOUT,
    ] {
        InternetSetOptionW(session, opt, (&ms as *const u32).cast(), 4);
    }
    let req = InternetOpenUrlW(
        session,
        w(LATEST).as_ptr(),
        null(),
        0,
        INTERNET_FLAG_NO_COOKIES
            | INTERNET_FLAG_NO_CACHE_WRITE
            | INTERNET_FLAG_RELOAD
            | INTERNET_FLAG_NO_AUTO_REDIRECT
            | INTERNET_FLAG_NO_UI,
        0,
    );
    let mut buf = [0u16; 512];
    let mut len = 1024;
    if !req.is_null() {
        HttpQueryInfoW(
            req,
            HTTP_QUERY_LOCATION,
            buf.as_mut_ptr().cast(),
            &mut len,
            null_mut(),
        );
        InternetCloseHandle(req);
    }
    InternetCloseHandle(session);
    release_version(&str16(&buf))
}
impl App {
    pub(super) unsafe fn check_update(&mut self, manual: bool) {
        if self.update.is_some() {
            self.manual |= manual;
            return;
        }
        self.manual = manual;
        let (tx, rx) = std::sync::mpsc::channel();
        self.update = Some(rx);
        let h = self.h;
        std::thread::spawn(move || {
            let _ = tx.send(check());
            PostMessageW(h, WM_APP + 23, 0, 0);
        });
    }
    pub(super) unsafe fn updated(&mut self) -> Result<()> {
        let Some(rx) = &self.update else {
            return Ok(());
        };
        let Ok(version) = rx.try_recv() else {
            return Ok(());
        };
        self.update = None;
        if !self.manual && !self.c.on("CheckUpdates") {
            return Ok(());
        }
        let current = release_version(concat!(
            "https://github.com/woncc/won-run/releases/tag/v",
            env!("CARGO_PKG_VERSION")
        ));
        if version > current {
            let [a, b, c] = version.unwrap();
            if MessageBoxW(
                self.h,
                w(&format!("发现 v{a}.{b}.{c}，打开 GitHub 发布页？")).as_ptr(),
                w("WonRun").as_ptr(),
                MB_YESNO | MB_ICONINFORMATION,
            ) == IDYES
            {
                shell(LATEST, "", "", SW_SHOW, false)?
            }
        } else if self.manual {
            MessageBoxW(
                self.h,
                w(if version.is_some() {
                    "当前没有更高的稳定版"
                } else {
                    "无法获取版本，请稍后重试"
                })
                .as_ptr(),
                w("WonRun").as_ptr(),
                MB_OK,
            );
        }
        Ok(())
    }
}
