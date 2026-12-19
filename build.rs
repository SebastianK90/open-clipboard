use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=packaging/open-clipboard.rc");
    println!("cargo:rerun-if-changed=packaging/open-clipboard.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc = "packaging/open-clipboard.rc";

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let res = out.join("open-clipboard.res");
        let status = Command::new("rc.exe")
            .args(["/i", "packaging", "/fo", res.to_str().unwrap(), rc])
            .status()
            .expect("failed to run rc.exe to embed Windows icon");
        assert!(status.success(), "rc.exe failed");
        println!("cargo:rustc-link-arg-bins={}", res.display());
    } else {
        let obj = out.join("open-clipboard-res.o");
        let windres = if Command::new("x86_64-w64-mingw32-windres").arg("--version").output().is_ok() {
            "x86_64-w64-mingw32-windres"
        } else {
            "windres"
        };
        let status = Command::new(windres)
            .args(["-I", "packaging", rc, "-O", "coff", "-o", obj.to_str().unwrap()])
            .status()
            .expect("failed to run windres to embed Windows icon");
        assert!(status.success(), "{windres} failed");
        println!("cargo:rustc-link-arg-bins={}", obj.display());
    }
}
