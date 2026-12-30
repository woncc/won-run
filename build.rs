use std::{env, path::PathBuf, process::Command};
fn main() {
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" {
        println!("cargo:rerun-if-changed=src/mac");
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("App.o");
        let sdk = Command::new("xcrun")
            .arg("--show-sdk-path")
            .output()
            .unwrap();
        let sdk = String::from_utf8(sdk.stdout).unwrap();
        let swift = Command::new("xcrun")
            .args(["--find", "swiftc"])
            .output()
            .unwrap();
        let swift = String::from_utf8(swift.stdout).unwrap();
        let libs = std::path::Path::new(swift.trim())
            .parent()
            .unwrap()
            .join("../lib/swift/macosx");
        assert!(
            Command::new("xcrun")
                .args([
                    "swiftc",
                    "-swift-version",
                    "5",
                    "-Osize",
                    "-target",
                    "arm64-apple-macosx14.0",
                    "-parse-as-library",
                    "-import-objc-header",
                    "src/mac/Bridge.h",
                    "-emit-object",
                    "src/mac/App.swift",
                    "-o"
                ])
                .arg(&out)
                .status()
                .unwrap()
                .success()
        );
        for flag in [
            out.display().to_string(),
            format!("-L{}", libs.display()),
            format!("-L{}/usr/lib/swift", sdk.trim()),
            "-Wl,-rpath,/usr/lib/swift".into(),
            "-Wl,-framework,Carbon".into(),
            "-Wl,-framework,AppKit".into(),
        ] {
            println!("cargo:rustc-link-arg-bin=WonRun={flag}");
        }
        return;
    }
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
