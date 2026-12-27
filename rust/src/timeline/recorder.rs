use super::*;
use crate::system::command;
use std::io::{BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::process::{Child, Stdio};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::time::{Duration, Instant};

struct Worker(Child);
impl Drop for Worker {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
        if let Ok(mut status) = STATUS.lock() {
            *status = None;
        }
    }
}

pub(super) fn stream(
    address: &str,
    ticks: u16,
    ctx: &Context,
    mut add: impl FnMut(Sample) -> Result<(), String>,
) -> Result<(), String> {
    let mut cmd = command::system(r"WindowsPowerShell\v1.0\powershell.exe")?;
    let child = cmd
        .creation_flags(0x0800_0000)
        .env(
            "PSModulePath",
            command::system_dir()?.join(r"WindowsPowerShell\v1.0\Modules"),
        )
        .env("X2_ECHO", address)
        .env("X2_TICKS", ticks.to_string())
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("record.ps1"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Не удалось запустить регистратор Windows.")?;
    let mut worker = Worker(child);
    let output = worker
        .0
        .stdout
        .take()
        .ok_or("Недоступен вывод регистратора.")?;
    let (writer, reader) = sync_channel(4);
    std::thread::Builder::new()
        .name("timeline".into())
        .spawn(move || {
            for line in BufReader::new(output.take(1024 * 1024))
                .lines()
                .map_while(Result::ok)
            {
                if writer.send(line).is_err() {
                    break;
                }
            }
        })
        .map_err(|_| "Ошибка чтения данных Windows.")?;
    let begin = Instant::now();
    let mut last = begin;
    while !ctx.cancelled() && begin.elapsed() < Duration::from_secs(1800) {
        if last.elapsed() >= Duration::from_secs(30) {
            return Err("Нет ответа от датчиков Windows.".into());
        }
        match reader.recv_timeout(Duration::from_millis(100)) {
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => break,
            Ok(line) => {
                last = Instant::now();
                let row: Sample = serde_json::from_str(&line)
                    .map_err(|_| "Не удалось прочитать замер Windows.")?;
                add(row)?;
            }
        }
    }
    Ok(())
}

pub(super) fn record(mut archive: Archive, address: &str, ctx: &Context) -> Report {
    static BUSY: Mutex<()> = Mutex::new(());
    let _guard = BUSY.try_lock().map_err(|_| "Регистратор уже запущен.")?;
    let start = now_ms();
    let mut saved = 0;
    let mut count = 0;
    let status = stream(address, 900, ctx, |sample| {
        let at = sample.at;
        archive.push(start, sample)?;
        count += 1;
        if at.saturating_sub(saved) >= 12000 {
            archive.save(ctx)?;
            saved = at;
        }
        if let Ok(mut status) = STATUS.lock() {
            *status = Some(format!(
                "Запись · {} с · {count} замеров · Стоп сохранит данные",
                (at - start) / 1000
            ));
        }
        Ok(())
    });
    if count == 0 {
        status?;
        return Err(if ctx.cancelled() {
            "Запись остановлена до первого замера."
        } else {
            "Нет показаний. Проверьте адрес сервера и доступность Windows PowerShell."
        }
        .into());
    }
    archive.save(ctx)?;
    status?;
    let note = if ctx.cancelled() {
        "Остановлено"
    } else if count < 900 && now_ms().saturating_sub(start) < 1_800_000 {
        "Сбор прерван Windows"
    } else {
        "Готово"
    };
    Ok(format!(
        "{note} · сохранены последние минуты.\n{}",
        archive.latest()?
    ))
}
