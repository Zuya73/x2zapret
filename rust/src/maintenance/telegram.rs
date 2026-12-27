//! Optional third-party app. Never replace a cached EXE before verifying its replacement.
use super::{Context, ResultOf, cancelled, files, stage};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};

#[cfg(windows)]
const BYTES: u64 = 21_843_941;
#[cfg(windows)]
const PIN: &str = "859575ced24c65fadfa189bef8c75611f3f0a149633e553320434625fa84d67a";

fn verified(ctx: &Context, file: &Path, size: u64, pin: &str) -> ResultOf<Option<fs::File>> {
    files::check(file)?;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let mut handle = match options.open(file) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(files::error(e)),
    };
    if handle.metadata().map_err(files::error)?.len() != size {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    let mut bytes = vec![0; 65536];
    loop {
        cancelled(ctx)?;
        let n = handle.read(&mut bytes).map_err(files::error)?;
        if n == 0 {
            break;
        }
        hash.update(&bytes[..n]);
    }
    Ok((format!("{:x}", hash.finalize()) == pin).then_some(handle))
}

fn prepare(
    ctx: &Context,
    path: &Path,
    size: u64,
    pin: &str,
    download: impl FnOnce(&mut fs::File) -> ResultOf<()>,
) -> ResultOf<fs::File> {
    cancelled(ctx)?;
    if let Some(handle) = verified(ctx, path, size, pin)? {
        return Ok(handle);
    }
    let (mut output, tmp) = files::temporary(path.parent().ok_or("Нет папки прокси.")?)?;
    download(&mut output)?;
    output.sync_all().map_err(files::error)?;
    drop(output);
    stage("Проверяем TG WS Proxy…");
    let invalid = "Размер или SHA-256 TG WS Proxy не совпадает. Запуск отменён.";
    drop(verified(ctx, &tmp.0, size, pin)?.ok_or(invalid)?);
    cancelled(ctx)?;
    files::check(path)?;
    fs::rename(&tmp.0, path).map_err(files::error)?;
    verified(ctx, path, size, pin)?.ok_or_else(|| invalid.into())
}

#[cfg(windows)]
pub(super) fn launch(ctx: &Context) -> super::Report {
    use std::{ffi::OsString, io::Write, os::windows::ffi::OsStringExt, process::Command};
    use windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW;
    if !ctx.confirmed {
        return Err("Нет подтверждения запуска".into());
    }
    let dir = ctx.data.join("telegram-proxy-v1.12.0");
    let path = dir.join("TgWsProxy_windows.exe");
    stage("Готовим TG WS Proxy…");
    let _guard = prepare(ctx, &path, BYTES, PIN, |output| {
        let mut received = 0u64;
        super::transport::get(
            ctx,
            false,
            "/Flowseal/tg-ws-proxy/releases/download/v1.12.0/TgWsProxy_windows.exe",
            BYTES,
            |buf| {
                output.write_all(buf).map_err(files::error)?;
                received += buf.len() as u64;
                stage(format!(
                    "Скачиваем TG WS Proxy · {}%",
                    received * 100 / BYTES
                ));
                Ok(())
            },
        )
    })?;
    let mut root = [0u16; 32768];
    // SAFETY: the count is the actual buffer length in UTF-16 code units.
    let len = unsafe { GetWindowsDirectoryW(root.as_mut_ptr(), root.len() as u32) } as usize;
    if len == 0 || len >= root.len() {
        return Err("Не найдена папка Windows.".into());
    }
    let explorer = Path::new(&OsString::from_wide(&root[..len])).join("explorer.exe");
    cancelled(ctx)?;
    Command::new(explorer).arg(&path).spawn().map_err(|e| {
        format!(
            "Проводник недоступен ({e}). Запустите проверенный файл вручную: {}",
            path.display()
        )
    })?;
    Ok(format!(
        "Запуск TG WS Proxy передан Проводнику. В меню значка выберите «Открыть в Telegram».\nПапка прокси: {}",
        dir.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn proxy_reuses_valid_cache_and_recovers_after_corruption() {
        let ctx = super::super::tests::temp();
        let path = ctx.data.join("test.bin");
        let body = b"test";
        let digest = format!("{:x}", Sha256::digest(body));
        fs::write(&path, b"oops").unwrap();
        assert!(
            prepare(&ctx, &path, 4, &digest, |f| f
                .write_all(b"no")
                .map_err(files::error))
            .is_err()
        );
        assert_eq!(fs::read(&path).unwrap(), b"oops");
        drop(
            prepare(&ctx, &path, 4, &digest, |f| {
                f.write_all(body).map_err(files::error)
            })
            .unwrap(),
        );
        drop(
            prepare(&ctx, &path, 4, &digest, |_| {
                panic!("valid file redownloaded")
            })
            .unwrap(),
        );
        assert_eq!(fs::read(&path).unwrap(), body);
        fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
    }
}
