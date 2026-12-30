#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(unsafe_op_in_unsafe_fn)]
#[cfg(windows)]
#[path = "../win/mod.rs"]
mod win;
#[cfg(windows)]
fn main() {
    unsafe {
        if let Err(e) = win::start() {
            win::error(&e.to_string());
            std::process::exit(1)
        }
    }
}
#[cfg(target_os = "macos")]
#[path = "../mac/mod.rs"]
mod mac;
#[cfg(target_os = "macos")]
fn main() {
    mac::run()
}
#[cfg(not(any(windows, target_os = "macos")))]
fn main() {
    eprintln!("Build WonRun for x86_64-pc-windows-gnu");
    std::process::exit(1)
}
