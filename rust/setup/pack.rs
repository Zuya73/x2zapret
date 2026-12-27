//! Generate a deterministic file table from the validated portable release.
//! No payload is embedded during a normal build of the desktop application.
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

fn gather(root: &Path, dir: &Path, files: &mut BTreeMap<String, PathBuf>) {
    for entry in fs::read_dir(dir).expect("Cannot read setup payload") {
        let path = entry.expect("Cannot list setup payload").path();
        let meta = fs::symlink_metadata(&path).expect("Cannot inspect setup payload");
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            assert_eq!(meta.file_attributes() & 0x400, 0, "Reparse point: {path:?}");
        }
        assert!(!meta.is_symlink(), "Link in setup payload: {path:?}");
        if meta.is_dir() {
            gather(root, &path, files);
        } else {
            assert!(meta.is_file(), "Unexpected setup entry: {path:?}");
            let key = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/");
            assert!(
                matches!(
                    key.as_str(),
                    "x2zapret-rust.exe" | "README.md" | "LICENSE.txt" | "THIRD-PARTY-NOTICES.txt"
                ) || (key.starts_with("parity-") && key.ends_with(".md") && !key.contains('/'))
                    || key.starts_with("resources/")
                    || key.starts_with("vendor/"),
                "Not part of the portable package: {key}"
            );
            assert!(files.insert(key, path).is_none());
        }
    }
}

pub fn generate() {
    println!("cargo:rerun-if-env-changed=X2_PAYLOAD_DIR");
    println!("cargo:rerun-if-changed=setup/pack.rs");
    let mut files = BTreeMap::new();
    if let Some(dir) = env::var_os("X2_PAYLOAD_DIR") {
        let root = PathBuf::from(dir);
        assert!(root.is_absolute(), "X2_PAYLOAD_DIR must be absolute");
        println!("cargo:rerun-if-changed={}", root.display());
        gather(&root, &root, &mut files);
        for key in [
            "x2zapret-rust.exe",
            "vendor/zapret/bin/winws2.exe",
            "resources/catalogs/strategies.json",
            "resources/branding/app.ico",
            "LICENSE.txt",
            "THIRD-PARTY-NOTICES.txt",
        ] {
            assert!(
                files.contains_key(key),
                "Required setup entry missing: {key}"
            );
        }
    }
    let mut body = String::from("&[\n");
    for (name, path) in files {
        let hash = Sha256::digest(fs::read(&path).expect("Cannot hash setup payload"));
        writeln!(
            body,
            "({name:?}, include_bytes!({path:?}) as &[u8], \"{hash:x}\"),"
        )
        .unwrap();
    }
    body.push_str("]\n");
    let generated = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("x2_payload.rs");
    fs::write(generated, body).expect("Cannot write setup file table");
}
