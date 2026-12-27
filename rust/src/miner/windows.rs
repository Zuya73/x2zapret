use super::{Context, STATUS, assessment::Data};
use std::io::{BufRead, BufReader, Read};
use std::os::windows::{ffi::OsStringExt, process::CommandExt};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buf: *mut u16, size: u32) -> u32;
}

fn system_dir() -> Result<PathBuf, String> {
    let mut buffer = [0u16; 32768];
    // SAFETY: size is the number of writable UTF-16 elements in buffer.
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return Err("Папка Windows недоступна.".into());
    }
    Ok(std::ffi::OsString::from_wide(&buffer[..len]).into())
}

// Only our own read-only query can be stopped. No handle to inspected processes is used here.
struct Query(Child);
impl Drop for Query {
    fn drop(&mut self) {
        if !matches!(self.0.try_wait(), Ok(Some(_))) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

pub(super) fn read(seconds: u64, anonymous: bool, ctx: &Context) -> Result<Data, String> {
    let base = system_dir()?.join(r"WindowsPowerShell\v1.0");
    let mut command = Command::new(base.join("powershell.exe"));
    command
        .current_dir(&base)
        .creation_flags(0x0800_0000)
        .env("PSModulePath", base.join("Modules"))
        .env("X2_OBSERVE_SECONDS", seconds.to_string())
        .env("X2_OBSERVE_REDACT", if anonymous { "1" } else { "0" })
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("observe.ps1"),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if ctx.cancelled() {
        return Err("Проверка остановлена.".into());
    }
    let mut child = Query(
        command
            .spawn()
            .map_err(|_| "Не удалось запустить системный PowerShell.")?,
    );
    let stream = child.0.stdout.take().ok_or("Недоступен вывод счётчиков.")?;
    const LIMIT: u64 = 16 * 1024 * 1024;
    let reader = std::thread::Builder::new()
        .name("miner-metrics".into())
        .spawn(move || -> std::io::Result<Vec<u8>> {
            let mut reader = BufReader::new(stream.take(LIMIT + 1));
            let mut buffer = Vec::new();
            reader.read_until(b'\n', &mut buffer)?;
            if buffer.starts_with(b"BEGIN") {
                if let Ok(mut status) = STATUS.lock()
                    && let Some(s) = status.as_mut()
                {
                    s.started = Some(Instant::now());
                }
                buffer.clear();
            }
            reader.read_to_end(&mut buffer)?;
            Ok(buffer)
        })
        .map_err(|_| "Не удалось прочитать счётчики.")?;
    let deadline = Instant::now() + Duration::from_secs(seconds + 45);
    let state = loop {
        if ctx.cancelled() {
            break Err("Проверка остановлена.");
        }
        if Instant::now() >= deadline {
            break Err("Windows не ответила за отведённое время. Повторите проверку позже.");
        }
        match child.0.try_wait() {
            Ok(Some(s)) if s.success() => break Ok(()),
            Ok(Some(_)) => {
                break Err(
                    "Системные счётчики недоступны. Проверьте доступ к WMI и Windows PowerShell.",
                );
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => break Err("Не удалось дождаться данных Windows."),
        }
    };
    drop(child);
    let output = reader.join();
    state?;
    let bytes = output
        .map_err(|_| "Сбор статистики прерван.")?
        .map_err(|_| "Ошибка чтения данных Windows.")?;
    if bytes.len() as u64 > LIMIT {
        return Err("Слишком много данных для отчёта.".into());
    }
    serde_json::from_slice(&bytes).map_err(|_| "Не удалось распознать показания Windows.".into())
}
