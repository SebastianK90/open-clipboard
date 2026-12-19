use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=packaging/open-clipboard.ico");
    println!("cargo:rerun-if-env-changed=CARGO_PKG_VERSION");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let major = env::var("CARGO_PKG_VERSION_MAJOR").unwrap_or_else(|_| "0".into());
    let minor = env::var("CARGO_PKG_VERSION_MINOR").unwrap_or_else(|_| "0".into());
    let patch = env::var("CARGO_PKG_VERSION_PATCH").unwrap_or_else(|_| "0".into());
    let desc = env::var("CARGO_PKG_DESCRIPTION").unwrap_or_else(|_| "open-clipboard".into()).replace('"', "\"\"");

    let rc_content = format!(
        r#"1 ICON "open-clipboard.ico"

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "FileDescription", "{desc}\0"
            VALUE "FileVersion", "{version}\0"
            VALUE "InternalName", "open-clipboard\0"
            VALUE "OriginalFilename", "open-clipboard.exe\0"
            VALUE "ProductName", "open-clipboard\0"
            VALUE "ProductVersion", "{version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );

    let rc_path = out.join("open-clipboard.rc");
    fs::write(&rc_path, rc_content).expect("failed to write generated Windows .rc");
    let rc = rc_path.to_str().unwrap();

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let res = out.join("open-clipboard.res");
        let status = Command::new("rc.exe")
            .args(["/i", "packaging", "/fo", res.to_str().unwrap(), rc])
            .status()
            .expect("failed to run rc.exe to embed Windows resources");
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
            .expect("failed to run windres to embed Windows resources");
        assert!(status.success(), "{windres} failed");
        println!("cargo:rustc-link-arg-bins={}", obj.display());
    }
}
