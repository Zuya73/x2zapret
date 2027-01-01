use super::{Context, Report, check, io};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(windows)]
pub(crate) fn system_dir() -> Result<PathBuf, String> {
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
pub(crate) fn system_dir() -> Result<PathBuf, String> {
    Err("Для операции необходима Windows.".into())
}

pub(crate) fn system(name: &str) -> Result<Command, String> {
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
#[cfg(windows)]
fn oem(data: &[u8]) -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MultiByteToWideChar(
            code: u32,
            flags: u32,
            input: *const u8,
            len: i32,
            output: *mut u16,
            capacity: i32,
        ) -> i32;
    }
    let size = i32::try_from(data.len()).ok()?;
    let mut wide = vec![0u16; data.len()];
    // SAFETY: input and output are disjoint, initialized and both contain size elements.
    // CP_OEMCP is used only for legacy Windows console output rejected by the UTF-8 decoder.
    let len = unsafe { MultiByteToWideChar(1, 0, data.as_ptr(), size, wide.as_mut_ptr(), size) };
    (len > 0).then(|| String::from_utf16_lossy(&wide[..len as usize]))
}
fn decode(data: Vec<u8>) -> String {
    // Localized UTF-16LE output can start with non-ASCII text. A space or
    // line break later in the report still has a zero high byte.
    let (pairs, _) = data.as_chunks::<2>();
    if data.starts_with(&[255, 254])
        || pairs
            .iter()
            .any(|&[lo, hi]| hi == 0 && (lo.is_ascii_graphic() || lo.is_ascii_whitespace()))
    {
        String::from_utf16_lossy(
            &pairs
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect::<Vec<_>>(),
        )
    } else {
        match String::from_utf8(data) {
            Ok(text) => text,
            Err(error) => {
                #[cfg(windows)]
                if let Some(text) = oem(error.as_bytes()) {
                    return text.trim().to_owned();
                }
                String::from_utf8_lossy(error.as_bytes()).into_owned()
            }
        }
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

pub(crate) fn ps(script: &str, action: &str, input: &str, changing: bool, ctx: &Context) -> Report {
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
    execute(
        &mut cmd,
        ctx,
        if action == "sample" { 240 } else { 90 },
        changing,
    )
}

#[test]
fn command_output_encodings() {
    let utf16 = "\u{feff}Проверка"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    assert_eq!(decode(utf16), "Проверка");
    assert_eq!(decode("\u{feff}Тест\r\n".as_bytes().to_vec()), "Тест");
    for text in ["Проверка диска\r\n", "完了\r\n", "OK\r\n"] {
        let raw = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(decode(raw), text.trim());
        assert_eq!(decode(text.as_bytes().to_vec()), text.trim());
    }
}

// Parse only. No script is executed, including those for shutdown, the registry and repairs.
#[cfg(all(test, windows))]
#[test]
fn windows_powershell_scripts_parse() {
    let ctx = Context {
        data: Default::default(),
        bundle: Default::default(),
        cancel: Default::default(),
        confirmed: false,
    };
    for group in [
        vec![include_str!("queries/pc.ps1")],
        vec![
            include_str!("queries/header.ps1"),
            include_str!("queries/health.ps1"),
            include_str!("queries/drivers.ps1"),
            include_str!("queries/driverlog.ps1"),
            include_str!("queries/drives.ps1"),
            include_str!("queries/software.ps1"),
            include_str!("queries/errors.ps1"),
            include_str!("queries/tasks.ps1"),
            include_str!("queries/sample.ps1"),
        ],
        vec![
            include_str!("queries/tray.ps1"),
            include_str!("queries/timer.ps1"),
            include_str!("queries/startup.ps1"),
            include_str!("queries/delay.ps1"),
        ],
    ] {
        let mut buffer = String::new();
        for script in group {
            assert!(!script.lines().any(|line| line.starts_with("'@")));
            buffer.push_str("$src=@'\n");
            buffer.push_str(script);
            buffer.push_str("\n'@\n$tokens=$null; $err=$null; [void][Management.Automation.Language.Parser]::ParseInput($src,[ref]$tokens,[ref]$err); if($err.Count){throw ($err -join ' ')}\n");
        }
        buffer.push_str("'Parsed'");
        assert_eq!(ps(&buffer, "validate", "", false, &ctx).unwrap(), "Parsed");
    }
}
