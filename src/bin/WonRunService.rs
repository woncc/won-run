#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
#[path = "../service/mod.rs"]
mod service;
#[cfg(windows)]
fn main() {
    if let Err(e) = service::run() {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<_>>();
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(
                0,
                wide(&format!("{e:#}")).as_ptr(),
                wide("WonRun Index").as_ptr(),
                16,
            );
        }
        std::process::exit(1)
    }
}
#[cfg(not(windows))]
fn main() {}
