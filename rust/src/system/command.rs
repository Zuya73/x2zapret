use super::{Context, Report, check, io};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
pub(super) fn system_dir() -> Result<PathBuf, String> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(buf: *mut u16, size: u32) -> u32;
    }
    let mut buffer = [0u16; 32768];
    // SAFETY: the writable buffer has space for size UTF-16 code units.
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return Err("Нет доступа к системной папке Windows.".into());
    }
    Ok(std::ffi::OsString::from_wide(&buffer[..len]).into())
}
#[cfg(not(windows))]
pub(super) fn system_dir() -> Result<PathBuf, String> {
    Err("Для операции необходима Windows.".into())
}

pub(super) fn system(name: &str) -> Result<Command, String> {
    let dir = system_dir()?;
    let mut c = Command::new(dir.join(name));
    c.current_dir(&dir);
    Ok(c)
}
fn drain(mut pipe: impl Read + Send + 'static) -> thread::JoinHandle<std::io::Result<Vec<u8>>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        (&mut pipe).take(4 * 1024 * 1024).read_to_end(&mut bytes)?;
        std::io::copy(&mut pipe, &mut std::io::sink())?;
        Ok(bytes)
    })
}
fn decode(data: Vec<u8>) -> String {
    if data.starts_with(&[255, 254]) || data.get(1) == Some(&0) {
        String::from_utf16_lossy(
            &data
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes([p[0], p[1]]))
                .collect::<Vec<_>>(),
        )
    } else {
        String::from_utf8_lossy(&data).into_owned()
    }
    .trim_start_matches('\u{feff}')
    .trim()
    .to_string()
}

// Read-only queries can be stopped. Never kill a repair or installer midway through a system change.
pub(super) fn execute(cmd: &mut Command, ctx: &Context, timeout: u64, changing: bool) -> Report {
    check(ctx)?;
    if changing && !ctx.confirmed {
        return Err("Подтвердите изменения.".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(io)?;
    let stdout = drain(child.stdout.take().ok_or("Нет канала вывода.")?);
    let stderr = drain(child.stderr.take().ok_or("Нет канала ошибок.")?);
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(io)? {
            break status;
        }
        if !changing && (ctx.cancelled() || start.elapsed() >= Duration::from_secs(timeout)) {
            let _ = child.kill();
            let _ = child.wait();
            check(ctx)?;
            return Err("Превышено время ожидания Windows.".into());
        }
        thread::sleep(Duration::from_millis(100));
    };
    let read = |handle: thread::JoinHandle<std::io::Result<Vec<u8>>>| -> Report {
        let data = handle
            .join()
            .map_err(|_| "Не удалось прочитать вывод.")?
            .map_err(io)?;
        Ok(decode(data))
    };
    let output = read(stdout)?;
    let error = read(stderr)?;
    if !status.success() {
        if status.code() == Some(3010) && changing {
            return Ok("Изменения применены. Перезагрузите компьютер вручную.".into());
        }
        return Err(format!(
            "Код Windows {}. {}",
            status.code().unwrap_or(-1),
            if error.is_empty() { output } else { error }
        ));
    }
    Ok(if output.is_empty() {
        "Команда завершена с кодом 0.".into()
    } else {
        output
    })
}

pub(super) fn ps(script: &str, action: &str, input: &str, changing: bool, ctx: &Context) -> Report {
    let mut cmd = system(r"WindowsPowerShell\v1.0\powershell.exe")?;
    let dir = system_dir()?;
    let mut modules = vec![dir.join(r"WindowsPowerShell\v1.0\Modules")];
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        modules.push(Path::new(&program_files).join(r"WindowsPowerShell\Modules"))
    }
    cmd.env(
        "PSModulePath",
        std::env::join_paths(modules).map_err(|e| e.to_string())?,
    );
    // External text only travels as environment data. Scripts are compiled into the application.
    let source = format!(
        "$ErrorActionPreference='Stop'; $ProgressPreference='SilentlyContinue'; [Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)\n{script}"
    );
    cmd.args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &source,
    ])
    .env("X2_ACTION", action)
    .env("X2_INPUT", input);
    execute(&mut cmd, ctx, 90, changing)
}
