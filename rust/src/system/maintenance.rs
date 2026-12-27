use super::{Context, Report, check, command, files, filtered, io, stamp};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn minutes(input: &str) -> Result<u32, String> {
    let numeric = |s: &str| {
        if s.bytes().all(|c| c.is_ascii_digit()) {
            s.parse::<u32>().ok()
        } else {
            None
        }
    };
    let value = if let Some((h, m)) = input.split_once(':') {
        numeric(h).and_then(|h| h.checked_mul(60)).and_then(|h| {
            numeric(m)
                .filter(|m| *m < 60)
                .and_then(|m| h.checked_add(m))
        })
    } else {
        numeric(input)
    };
    value
        .filter(|v| (1..=10080).contains(v))
        .ok_or_else(|| "Укажите время от 1 минуты до 7 дней, например 45 или 1:30.".into())
}
pub(super) fn timer(action: &str, input: &str, ctx: &Context) -> Report {
    let change = action != "status";
    let delay = if matches!(action, "shutdown" | "restart" | "sleep") {
        minutes(input)?.to_string()
    } else {
        String::new()
    };
    command::ps(
        include_str!("queries/timer.ps1"),
        action,
        &delay,
        change,
        ctx,
    )
}

pub(super) fn startup(action: &str, input: &str, ctx: &Context) -> Report {
    match action {
        "delay" | "undelay" => {
            if !input.starts_with('\\')
                || input.ends_with('\\')
                || input.to_ascii_lowercase().starts_with("\\microsoft\\")
                || input[1..]
                    .split('\\')
                    .any(|p| matches!(p, "" | "." | "..") || p.contains(['*', '?', '/', '"']))
            {
                return Err(r"Укажите полный путь личной задачи, например \Моя задача.".into());
            }
            command::ps(include_str!("queries/delay.ps1"), action, input, true, ctx)
        }
        "entries" => command::ps(include_str!("queries/startup.ps1"), action, "", false, ctx),
        "enable" | "disable"
            if input.len() == 12 && input.bytes().all(|c| c.is_ascii_hexdigit()) =>
        {
            command::ps(
                include_str!("queries/startup.ps1"),
                action,
                input,
                true,
                ctx,
            )
        }
        _ => Err("Введите 12-значный код из списка программ.".into()),
    }
}
pub(super) fn drivers(action: &str, input: &str, ctx: &Context) -> Report {
    let path = Path::new(input.trim_matches('"'));
    let mut cmd = command::system("pnputil.exe")?;
    if action == "backup" {
        files::folder(path, true)?;
        let dest = path.join(format!("x2-drivers-{}", stamp()));
        fs::create_dir(&dest).map_err(io)?;
        let report = command::execute(cmd.args(["/export-driver", "*"]).arg(&dest), ctx, 0, true)?;
        Ok(format!(
            "Копия сторонних драйверов: {}\n{report}",
            dest.display()
        ))
    } else {
        files::verified_path(path)?;
        if !path.is_file()
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("inf"))
        {
            return Err("Выберите один локальный файл INF из резервной копии.".into());
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(1);
        }
        let _inf = options.open(path).map_err(io)?;
        files::verified_path(path)?;
        command::execute(
            cmd.arg("/add-driver").arg(path).arg("/install"),
            ctx,
            0,
            true,
        )
    }
}

fn package_ids(input: &str) -> Result<Vec<&str>, String> {
    let mut list = Vec::<&str>::new();
    for item in input.split(',').map(str::trim) {
        if item.len() > 128
            || !item.contains('.')
            || item.split('.').any(|part| {
                !part
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphanumeric)
                    || !part
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'+'))
            })
        {
            return Err(
                "Укажите точные ID пакетов WinGet через запятую, например Microsoft.PowerToys."
                    .into(),
            );
        }
        if !list.iter().any(|id| id.eq_ignore_ascii_case(item)) {
            list.push(item)
        }
    }
    if list.len() > 10 {
        return Err("За один раз можно выбрать до 10 пакетов.".into());
    }
    Ok(list)
}
fn winget(ctx: &Context) -> Result<PathBuf, String> {
    const FIND: &str = r#"
    $pkg=Get-AppxPackage -Name Microsoft.DesktopAppInstaller | Where-Object {$_.PublisherId -eq '8wekyb3d8bbwe'} | Select-Object -First 1
    if(!$pkg){throw 'Не найден Установщик приложений Microsoft.'}
    $pkg.InstallLocation
    "#;
    let location = command::ps(FIND, "", "", false, ctx)?;
    let dir = Path::new(&location);
    let allowed =
        PathBuf::from(std::env::var_os("ProgramFiles").ok_or("Не найдена папка программ.")?)
            .join("WindowsApps");
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    if !dir
        .parent()
        .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(allowed.as_os_str()))
        || !name.starts_with("Microsoft.DesktopAppInstaller_")
        || !name.ends_with("__8wekyb3d8bbwe")
    {
        return Err(
            "Не удалось подтвердить расположение WinGet. Проверьте установку App Installer.".into(),
        );
    }
    let exe = dir.join("winget.exe");
    files::verified_path(&exe)?;
    Ok(exe)
}
pub(super) fn packages(action: &str, input: &str, ctx: &Context) -> Report {
    if action == "leftovers" {
        if input.chars().count() < 3 {
            return Err("Для поиска остатков введите от трёх символов названия программы.".into());
        }
        let mut lines =
            vec!["Совпадения названий папок. Это не основание для удаления файлов.".to_owned()];
        for key in [
            "LOCALAPPDATA",
            "APPDATA",
            "ProgramData",
            "ProgramFiles",
            "ProgramFiles(x86)",
        ] {
            check(ctx)?;
            let Some(folder) = std::env::var_os(key) else {
                continue;
            };
            let Ok(entries) = fs::read_dir(folder) else {
                continue;
            };
            for item in entries.flatten() {
                if item
                    .file_name()
                    .to_string_lossy()
                    .to_lowercase()
                    .contains(&input.to_lowercase())
                    && item.file_type().is_ok_and(|t| t.is_dir())
                {
                    lines.push(item.path().display().to_string());
                }
            }
        }
        return Ok(lines.join("\n"));
    }
    let ids = if matches!(action, "upgrade" | "uninstall") {
        package_ids(input)?
    } else {
        vec![]
    };
    let exe = winget(ctx)?;
    let dir = command::system_dir()?;
    let make = || {
        let mut cmd = Command::new(&exe);
        cmd.current_dir(&dir);
        cmd
    };
    if matches!(action, "list" | "upgrades") {
        let mut cmd = make();
        cmd.args([
            if action == "list" { "list" } else { "upgrade" },
            "--source",
            "winget",
            "--disable-interactivity",
        ]);
        let text = command::execute(&mut cmd, ctx, 120, false)?;
        return Ok(filtered(&text, input));
    }
    if action == "export" {
        fs::create_dir_all(&ctx.data).map_err(io)?;
        files::verified_path(&ctx.data)?;
        let path = ctx.data.join(format!("winget-{}.json", stamp()));
        if path.try_exists().map_err(io)? {
            return Err("Путь к файлу уже занят.".into());
        }
        command::execute(
            make()
                .args([
                    "export",
                    "--source",
                    "winget",
                    "--disable-interactivity",
                    "--output",
                ])
                .arg(&path),
            ctx,
            0,
            true,
        )?;
        let json = fs::read_to_string(&path).map_err(io)?;
        let saved: serde_json::Value =
            serde_json::from_str(json.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
        if !saved["Sources"].is_array() {
            return Err("WinGet не вернул корректный экспорт.".into());
        }
        return Ok(format!("Список для winget import: {}", path.display()));
    }
    let mut results = Vec::new();
    for id in ids {
        if ctx.cancelled() {
            results.push("Очередь остановлена.".into());
            return Err(results.join("\n"));
        }
        let mut cmd = make();
        cmd.args([
            action,
            "--id",
            id,
            "--exact",
            "--source",
            "winget",
            "--interactive",
            "--disable-interactivity",
        ]);
        match command::execute(&mut cmd, ctx, 0, true) {
            Ok(text) => results.push(format!("{id} · {text}")),
            Err(e) => {
                results.push(format!(
                    "{id} · ошибка: {e}\nОставшиеся пакеты не изменены."
                ));
                return Err(results.join("\n"));
            }
        }
    }
    Ok(results.join("\n"))
}

pub(super) fn utility(id: &str, action: &str, ctx: &Context) -> Report {
    let (binary, args): (&str, &[&str]) = match (id, action) {
        ("recovery", "verify") => ("sfc.exe", &["/verifyonly"]),
        ("recovery", "sfc") => ("sfc.exe", &["/scannow"]),
        ("recovery", "check") => (
            "dism.exe",
            &["/Online", "/Cleanup-Image", "/ScanHealth", "/NoRestart"],
        ),
        ("recovery", "repair") => (
            "dism.exe",
            &["/Online", "/Cleanup-Image", "/RestoreHealth", "/NoRestart"],
        ),
        ("recovery", "restore") => ("rstrui.exe", &[]),
        ("recovery", "point") => ("SystemPropertiesProtection.exe", &[]),
        ("recovery", "events") => ("mmc.exe", &["eventvwr.msc"]),
        ("drivers", "manager") => ("mmc.exe", &["devmgmt.msc"]),
        ("startup" | "startup-basic", "scheduler") => ("mmc.exe", &["taskschd.msc"]),
        ("cleanup", "windows") => ("cleanmgr.exe", &[]),
        _ => {
            let uri = match (id, action) {
                ("software", "apps") => "ms-settings:appsfeatures",
                ("startup" | "startup-basic", "apps") => "ms-settings:startupapps",
                ("drivers", "optional") => "ms-settings:windowsupdate-optionalupdates",
                ("recovery", "update") => "ms-settings:windowsupdate",
                _ => return Err("Действие не найдено.".into()),
            };
            return command::ps(
                "Start-Process -FilePath $env:X2_INPUT; 'Открыты параметры Windows.'",
                action,
                uri,
                true,
                ctx,
            );
        }
    };
    let mut cmd = command::system(binary)?;
    cmd.args(args);
    if matches!(binary, "sfc.exe" | "dism.exe") {
        command::execute(&mut cmd, ctx, 0, true)
    } else {
        let mut child = cmd.spawn().map_err(io)?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok("Открыт инструмент Windows. Подтвердите нужные действия в его окне.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_timer_range() {
        for value in [
            "",
            "0",
            "0:60",
            "168:01",
            "10081",
            "4294967295:01",
            "+1",
            "-1",
            "1:1:0",
            "1.5",
        ] {
            assert!(minutes(value).is_err(), "{value}")
        }
        assert_eq!(minutes("1:30").unwrap(), 90);
        assert_eq!(minutes("168:00").unwrap(), 10080);
        assert_eq!(minutes("1").unwrap(), 1)
    }
    #[test]
    fn exact_package_ids_only() {
        assert_eq!(
            package_ids("X.Y, x.y, A.Program-x64").unwrap(),
            vec!["X.Y", "A.Program-x64"]
        );
        for id in [
            "A.B --all",
            "a.b|exit",
            "a.b,",
            "-a.b",
            "a..b",
            "a.123…",
            "a.",
            "foo",
            "a.b\n --force",
        ] {
            assert!(package_ids(id).is_err(), "{id}")
        }
    }
}

fn tray_command(path: &str) -> Report {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    let bytes = path.as_bytes();
    if !matches!(bytes,[a,b':',b'\\',..] if a.is_ascii_alphabetic())
        || !path.to_ascii_lowercase().ends_with(".exe")
        || path.contains('"')
        || path.chars().any(char::is_control)
    {
        return Err("Для автозапуска выберите локальную установку x2zapret.".into());
    }
    let command = format!("\"{path}\" --tray");
    if command.encode_utf16().count() > 260 {
        return Err("Путь к программе слишком длинный для автозапуска Windows.".into());
    }
    Ok(command)
}

pub(super) fn tray(action: &str, ctx: &Context) -> Report {
    let current = std::env::current_exe().map_err(io)?;
    let command = tray_command(
        current
            .to_str()
            .ok_or("Не удалось определить путь программы.")?,
    )?;
    let output = command::ps(
        include_str!("queries/tray.ps1"),
        if action == "tray-connect" {
            "tray-on"
        } else {
            action
        },
        &command,
        action != "tray-status",
        ctx,
    )?;
    let connect = if action == "tray-status" {
        crate::settings::load(&ctx.data)?["rustTrayConnect"] == true
    } else {
        let connect = action == "tray-connect";
        crate::settings::change(&ctx.data, "rustTrayConnect", serde_json::json!(connect))?;
        connect
    };
    tray_report(&output, connect)
}

// The selected mode and Windows' permission to run at sign-in are independent.
fn tray_report(state: &str, connect: bool) -> Report {
    let output = match state {
        "missing" => "Автозапуск x2zapret не настроен.",
        "off" => "Автозапуск этой установки x2zapret отключён.",
        "blocked" => {
            "Запуск заблокирован в параметрах автозагрузки Windows. Включите «x2zapret Rust» в списке программ."
        }
        "on" if connect => {
            "При входе в Windows клиент запустится в трее и попробует подключить текущий профиль. Для работы драйвера требуются права администратора."
        }
        "on" => {
            "Автозапуск включён для текущего пользователя. При входе x2zapret откроется в трее без подключения."
        }
        _ => return Err("Не удалось определить состояние автозапуска Windows.".into()),
    };
    Ok(output.into())
}

#[cfg(test)]
#[test]
fn startup_reports_blocked_and_missing_states_before_connection_mode() {
    assert_eq!(tray_report("blocked", true), tray_report("blocked", false));
    assert!(
        tray_report("blocked", true)
            .unwrap()
            .contains("заблокирован")
    );
    assert!(
        tray_report("missing", true)
            .unwrap()
            .contains("не настроен")
    );
    assert!(
        tray_report("on", true)
            .unwrap()
            .contains("попробует подключить")
    );
    assert!(
        tray_report("on", false)
            .unwrap()
            .contains("без подключения")
    );
    assert!(tray_report("", true).is_err());
}

#[cfg(test)]
#[test]
fn startup_is_bound_to_the_local_client_and_never_auto_connects() {
    assert_eq!(
        tray_command(r"\\?\C:\Program Files\x2zapret-rust.exe").unwrap(),
        r#""C:\Program Files\x2zapret-rust.exe" --tray"#
    );
    let unicode = r"D:\Мои программы\X2 [тест] & ПК\x2zapret-rust.exe";
    assert_eq!(
        tray_command(unicode).unwrap(),
        format!(r#""{unicode}" --tray"#)
    );
    let long = format!(r"D:\{}\x2zapret-rust.exe", "😀".repeat(120));
    assert!(tray_command(&long).is_err());
    for input in [
        r"\\server\app.exe",
        "fake.exe",
        r"C:\fake.cmd",
        r#"C:\tool.exe" --connect "fake.exe"#,
    ] {
        assert!(tray_command(input).is_err());
    }
}
