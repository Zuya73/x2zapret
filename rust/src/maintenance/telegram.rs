//! Optional third-party program. Keep the legacy release pin and never launch a partial download.
use super::{Context, Report, files, transport};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
    process::Command,
};
const BYTES: u64 = 21_843_941;
const PIN: &str = "859575ced24c65fadfa189bef8c75611f3f0a149633e553320434625fa84d67a";
fn verified(file: &Path) -> Result<fs::File, String> {
    files::check(file)?;
    let handle = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(file)
        .map_err(files::error)?;
    if handle.metadata().map_err(files::error)?.len() != BYTES {
        return Err("Неверный размер TG WS Proxy".into());
    }
    let mut hash = Sha256::new();
    std::io::copy(&mut (&handle).take(BYTES + 1), &mut hash).map_err(files::error)?;
    if format!("{:x}", hash.finalize()) != PIN {
        return Err("Контрольная сумма TG WS Proxy не совпала".into());
    }
    Ok(handle)
}
pub(super) fn launch(ctx: &Context) -> Report {
    if !ctx.confirmed || ctx.cancelled() {
        return Err("Нет подтверждения запуска".into());
    }
    let dir = ctx.data.join("telegram-proxy-v1.12.0");
    files::create_dir(&dir)?;
    let path = dir.join("TgWsProxy_windows.exe");
    files::check(&path)?;
    if !path.exists() {
        let (mut output, tmp) = files::temporary(&dir)?;
        transport::get(
            ctx,
            false,
            "/Flowseal/tg-ws-proxy/releases/download/v1.12.0/TgWsProxy_windows.exe",
            BYTES,
            |buf| output.write_all(buf).map_err(files::error),
        )?;
        output.sync_all().map_err(files::error)?;
        drop(output);
        drop(verified(&tmp.0)?);
        if ctx.cancelled() {
            return Err("Отменено".into());
        }
        fs::rename(&tmp.0, &path).map_err(files::error)?;
    }
    let _guard = verified(&path)?;
    if ctx.cancelled() {
        return Err("Отменено".into());
    }
    let explorer = std::env::var_os("SystemRoot").ok_or("Не найдена папка Windows")?;
    Command::new(Path::new(&explorer).join("explorer.exe"))
        .arg(&path)
        .spawn()
        .map_err(files::error)?;
    Ok(
        "Запуск TG WS Proxy передан Проводнику. В меню значка выберите «Открыть в Telegram»."
            .into(),
    )
}
