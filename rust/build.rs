#[path = "setup/pack.rs"]
mod pack;
use std::{env, path::PathBuf, process::Command};
fn main() {
    pack::generate();
    println!("cargo:rerun-if-changed=app.rc");
    println!("cargo:rerun-if-changed=../resources/branding/app.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let root = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
    let path = root.join(if msvc { "brand.res" } else { "brand.o" });
    let success = if msvc {
        let kits = PathBuf::from(env::var_os("ProgramFiles(x86)").expect("Windows SDK"))
            .join("Windows Kits/10/bin");
        let rc = std::fs::read_dir(kits)
            .unwrap()
            .filter_map(Result::ok)
            .map(|d| d.path().join("x64/rc.exe"))
            .filter(|p| p.is_file())
            .max()
            .expect("Windows SDK rc.exe");
        Command::new(rc)
            .args(["/nologo", "/fo"])
            .arg(&path)
            .arg("app.rc")
            .status()
    } else {
        Command::new("x86_64-w64-mingw32-windres")
            .args(["-i", "app.rc", "-O", "coff", "-o"])
            .arg(&path)
            .status()
    };
    assert!(success.expect("resource compiler").success());
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
