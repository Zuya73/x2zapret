use super::metrics;
use crate::api::{Context, Report};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemDirectoryW(buf: *mut u16, size: u32) -> u32;
}

fn system_dir() -> Result<PathBuf, String> {
    let mut buffer = [0u16; 32768];
    let len = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if len == 0 || len >= buffer.len() {
        return Err("Папка Windows недоступна.".into());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buffer[..len])))
}

// Fixed command text. User data is passed as validated environment values, never parsed as code.
fn powershell(
    script: &str,
    params: &[(&str, &str)],
    seconds: u64,
    measure: bool,
    ctx: &Context,
) -> Result<(String, bool), String> {
    let mutation = params.iter().any(|&(name, value)| {
        name == "X2_MODE" && matches!(value, "reset" | "flush" | "google" | "cloudflare" | "dhcp")
    });
    if ctx.cancelled() {
        return Err("Отменено.".into());
    }
    let base = system_dir()?;
    let mut cmd = Command::new(base.join(r"WindowsPowerShell\v1.0\powershell.exe"));
    let prelude = r#"
$ErrorActionPreference='Stop'
[Console]::OutputEncoding=[Text.UTF8Encoding]::new($false)
[Threading.Thread]::CurrentThread.CurrentCulture=[Globalization.CultureInfo]::InvariantCulture
$ProgressPreference='SilentlyContinue'
"#;
    cmd.args(["-NoLogo","-NoProfile","-NonInteractive","-Command"]).arg(format!("{prelude}\ntry {{\n{script}\n}} catch {{ [Console]::WriteLine($_.Exception.Message); exit 1 }}"))
        .current_dir(&base).creation_flags(0x08000000).stdin(Stdio::null()).stderr(Stdio::null()).stdout(Stdio::piped());
    for (name, value) in params {
        cmd.env(name, value);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Windows PowerShell недоступен. {e}"))?;
    let pipe = child.stdout.take().ok_or("Не удалось получить вывод.")?;
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        pipe.take(8 * 1024 * 1024)
            .read_to_end(&mut bytes)
            .map(|_| bytes)
    });
    let started = Instant::now();
    let mut partial = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Ok(s),
            Ok(None)
                if (mutation || !ctx.cancelled())
                    && started.elapsed() < Duration::from_secs(seconds) =>
            {
                thread::sleep(Duration::from_millis(60))
            }
            _ => {
                partial = true;
                let _ = child.kill();
                break child.wait();
            }
        }
    };
    let bytes = reader
        .join()
        .map_err(|_| "Потерян вывод диагностики.")?
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    if partial && mutation {
        return Err("Windows не завершила изменение настроек вовремя. Часть изменений могла примениться. Проверьте конфигурацию сети.".into());
    }
    if partial && (!measure || text.is_empty()) {
        return Err(if ctx.cancelled() {
            "Операция остановлена."
        } else {
            "Превышено время ожидания Windows."
        }
        .into());
    }
    if !partial && !status.map_err(|e| e.to_string())?.success() {
        return Err(if text.is_empty() {
            "Команда Windows не выполнена. Проверьте права и доступность PowerShell.".to_owned()
        } else {
            text
        });
    }
    Ok((text, partial))
}

pub(super) fn execute(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    if id == "traffic" && action == "processes" {
        Command::new(system_dir()?.join("resmon.exe"))
            .spawn()
            .map_err(|e| e.to_string())?;
        return Ok("Открыт «Монитор ресурсов». Выберите вкладку «Сеть» → «Процессы с сетевой активностью».".into());
    }
    if (matches!(id, "lag" | "stability" | "session") && action != "gateways")
        || action == "quality"
    {
        let (host, seconds, gateway) = metrics::plan(action, input)?;
        let params = [
            ("X2_HOST", host),
            ("X2_GATEWAY", gateway),
            ("X2_SEC", &seconds.to_string()),
            (
                "X2_PC",
                if matches!(id, "session" | "lag") {
                    "1"
                } else {
                    "0"
                },
            ),
        ];
        let (raw, partial) = powershell(
            include_str!("sample.ps1"),
            &params,
            seconds as u64 + 30,
            true,
            ctx,
        )?;
        return metrics::summarize(&raw, partial).map(|report| format!("Узел · {host}\n{report}"));
    }
    let mut arg = input;
    if matches!(action, "route" | "resolve") {
        arg = metrics::host(if input.is_empty() {
            if action == "route" {
                "1.1.1.1"
            } else {
                "discord.com"
            }
        } else {
            input
        })?;
    }
    if matches!(action, "dhcp" | "google" | "cloudflare") {
        let index = input
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0 && *n <= i32::MAX as u32)
            .ok_or("Укажите положительный индекс из «Текущие DNS».")?;
        if index.to_string() != input {
            return Err("Индекс должен состоять из цифр.".into());
        }
    }
    if matches!(action, "reset" | "flush" | "dhcp" | "google" | "cloudflare") && !ctx.confirmed {
        return Err("Нужно подтверждение операции.".into());
    }
    let params = [
        ("X2_MODE", action),
        (
            "X2_ARG",
            if matches!(
                action,
                "route" | "resolve" | "dhcp" | "google" | "cloudflare"
            ) {
                arg
            } else {
                ""
            },
        ),
    ];
    // Do not truncate a configuration change mid-command if a page closes.
    let limit = match action {
        "resolve" => 9,
        "route" => 35,
        "sites" => 55,
        "minute" => 75,
        _ => 60,
    };
    let (result, _) = powershell(include_str!("commands.ps1"), &params, limit, false, ctx)?;
    Ok(if result.is_empty() {
        "Нет результатов для активных подключений.".to_owned()
    } else if action == "dns" {
        result
            .lines()
            .map(metrics::describe_dns)
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hardware_sample_combines_providers_without_inventing_memory_usage() {
        // Run only the local sampling block with synthetic CIM data.
        let (_, block) = include_str!("sample.ps1")
            .split_once("$readHardware=")
            .unwrap();
        let (block, _) = block.split_once("$worker=$pending=").unwrap();
        let mock = r#"
function Get-CimInstance($ClassName,$Namespace) {
    if ($ClassName -eq 'Win32_OperatingSystem') { [pscustomobject]@{TotalVisibleMemorySize=100;FreePhysicalMemory=$null} }
    if ($ClassName -eq 'Sensor') {
        if ($Namespace -eq 'root/LibreHardwareMonitor') { [pscustomobject]@{Identifier='/intelcpu/0';Name='Package';Value=50} }
        else { [pscustomobject]@{Identifier='/gpu/0';Name='Core';Value=65} }
    }
}
"#;
        let script = format!("{mock}\n& {block}");
        let (line, _) =
            powershell(&script, &[], 15, false, &super::super::tests::context()).unwrap();
        assert_eq!(line, "—|—|—|50|65|—|—");
    }

    #[test]
    fn embedded_scripts_parse_without_running_them() {
        let ctx = super::super::tests::context();
        for script in [include_str!("sample.ps1"), include_str!("commands.ps1")] {
            let (value, _) = powershell(
                "[void][ScriptBlock]::Create($env:X2_SCRIPT); 'parsed'",
                &[("X2_SCRIPT", script)],
                15,
                false,
                &ctx,
            )
            .unwrap();
            assert_eq!(value, "parsed");
        }
    }
}
