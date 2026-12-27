// The caller supplies only disposable sandbox files. No API in this module contacts a server.
use super::{Context, ResultOf, backup, files};
use std::{fs, path::Path};

#[cfg(windows)]
pub(super) fn package(ctx: &Context, zip: &Path, digest: &str, root: &Path) -> ResultOf<()> {
    use super::{VERSION, cancelled, unpack};
    use sha2::{Digest, Sha256};
    let expected = format!("x2zapret-rust-{VERSION}-win-x64.zip");
    if zip.file_name().and_then(|v| v.to_str()) != Some(expected.as_str()) {
        return Err("The portable ZIP name does not match the client version".into());
    }
    // With an incorrect checksum the extractor must reject the real archive before writing anything.
    let mut wrong = digest.to_owned();
    wrong.replace_range(..1, if digest.starts_with('0') { "1" } else { "0" });
    let bad = root.join("invalid.zip");
    // Valid local header signature and matching hash, but no ZIP directory.
    let mut bytes = [0u8; 4096];
    bytes[..4].copy_from_slice(b"PK\x03\x04");
    files::write(&bad, &bytes, false)?;
    for (name, archive, sha) in [
        ("hash", zip, wrong),
        (
            "structure",
            bad.as_path(),
            format!("{:X}", Sha256::digest(bytes)),
        ),
    ] {
        let target = root.join(name);
        fs::create_dir(&target).map_err(files::error)?;
        let result = unpack::extract(ctx, archive, &sha, &target);
        cancelled(ctx)?;
        if result.is_ok()
            || fs::read_dir(&target)
                .map_err(files::error)?
                .next()
                .is_some()
        {
            return Err(format!("ZIP negative check failed: {name}"));
        }
    }
    Ok(())
}

pub(super) fn backups(ctx: &Context, exported: &Path, name: &str) -> ResultOf<()> {
    let execute = |key: &str, arg: &str| backup::run(key, arg, ctx);
    let bytes = fs::read_to_string(exported).map_err(files::error)?;
    let dir = exported.parent().ok_or("Missing smoke directory")?;
    let bad = dir.join("invalid.json");
    let arg = bad.to_str().ok_or("Non-UTF8 smoke path")?;
    let before = execute("history", "")?;
    let settings = ctx.data.join("settings.json");
    let original = files::read(&settings)?;
    let saved = ctx.data.join("backups").join(name);
    let good = files::read(&saved)?.ok_or("Missing smoke snapshot")?;
    for data in [
        bytes.replacen("Dark", "Light", 1),
        bytes.replacen(r#""format":1"#, r#""format":2"#, 1),
        bytes.trim_end_matches('}').to_owned(),
        r#"{"theme":"Dark"}"#.into(),
    ] {
        files::write(&bad, data.as_bytes(), true)?;
        if execute("import", arg).is_ok() {
            return Err("Invalid backup imported".into());
        }
        files::write(&saved, data.as_bytes(), true)?;
        if execute("compare", name).is_ok() || execute("restore", name).is_ok() {
            return Err("Invalid local backup accepted".into());
        }
    }
    files::write(&saved, &good, true)?;
    let recovery = ctx.data.join("test-recovery.json");
    files::write(&recovery, b"{}", false)?;
    if execute("restore", name).is_ok() || files::read(&recovery)?.as_deref() != Some(&b"{}"[..]) {
        return Err("Restore ignored recovery marker".into());
    }
    fs::remove_file(recovery).map_err(files::error)?;
    if execute("history", "")? != before
        || files::read(&settings)? != original
        || execute("compare", name).is_err()
    {
        return Err("Rejected operation changed the smoke data".into());
    }
    Ok(())
}
