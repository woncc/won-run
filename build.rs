use std::{env, path::PathBuf, process::Command};
fn main() {
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "windows" {
        return;
    }
    println!("cargo:rerun-if-changed=launcher.ico");
    println!("cargo:rerun-if-changed=launcher.rc");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("launcher.res");
    let status = if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        Command::new("rc.exe")
            .args(["/nologo", "/fo"])
            .arg(&out)
            .arg("launcher.rc")
            .status()
    } else {
        Command::new("x86_64-w64-mingw32-windres")
            .args(["-O", "coff", "launcher.rc"])
            .arg(&out)
            .status()
    };
    assert!(status.expect("Windows resource compiler").success());
    println!("cargo:rustc-link-arg-bin=WonRun={}", out.display());
}
