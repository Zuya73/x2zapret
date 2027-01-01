//! One-click Windows diagnostics. Only anonymised drive counters are persisted.
mod boot;
mod disks;

use crate::api::{Action, Context, Report};
use crate::system::command::ps;
use serde::Deserialize;
use std::fmt::Write;

pub fn actions(id: &str) -> Vec<Action> {
    if id != "health" {
        return vec![];
    }
    vec![
        ("overview", "Проверить ПК", false),
        ("boot", "Медленный запуск", false),
        ("background", "Что работает в фоне", false),
        ("storage", "Проверить диски", false),
        ("history", "История SMART", false),
    ]
}

pub fn hint(id: &str) -> &'static str {
    if id == "health" {
        "Выберите симптом. Ввод не нужен. При проверке ПК или дисков сохраняются до 64 локальных снимков SMART. Фоновые процессы измеряются 10 секунд."
    } else {
        ""
    }
}

#[derive(Deserialize)]
struct Snapshot {
    #[serde(flatten)]
    storage: disks::Scan,
    #[serde(flatten)]
    start: boot::Activity,
    used: Option<u32>,
    low: Option<u32>,
    unknown_volumes: Option<u32>,
    devices: Option<u32>,
}

fn read(mode: &str, ctx: &Context) -> Result<Snapshot, String> {
    let output = ps(include_str!("collect.ps1"), mode, "", false, ctx)?;
    if ctx.cancelled() {
        return Err("Проверка остановлена.".into());
    }
    serde_json::from_str(&output)
        .map_err(|_| "Не удалось прочитать данные диагностики Windows.".into())
}

fn overview(d: &Snapshot) -> String {
    let mut text = String::from("Проверка ПК\n");
    for (name, value, warning, tip) in [
        (
            "Занято памяти, %",
            d.used.filter(|v| *v <= 100),
            90,
            "Откройте «Что работает в фоне» и сравните рабочие наборы процессов.",
        ),
        (
            "Тома с запасом места ниже 10%",
            d.low,
            1,
            "Откройте «Занятое место» и проверьте крупные папки.",
        ),
        (
            "Устройства с кодом ошибки",
            d.devices,
            1,
            "Проверьте раздел «Драйверы». Устройство могло быть отключено вручную.",
        ),
    ] {
        if let Some(v) = value {
            let _ = writeln!(text, "{name} · {v}");
            if v >= warning {
                let _ = writeln!(text, "• {tip}");
            }
        } else {
            let _ = writeln!(text, "{name} · нет данных");
        }
    }
    if let Some(count) = d.unknown_volumes.filter(|n| *n > 0) {
        let _ = writeln!(text, "Томов без данных о свободном месте · {count}");
    }
    text
}

pub fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    if !actions(id).iter().any(|a| a.0 == action) {
        return Err("Нет такой проверки.".into());
    }
    if ctx.cancelled() {
        return Err("Проверка остановлена.".into());
    }
    if !input.trim().is_empty() {
        return Err("Оставьте поле ввода пустым.".into());
    }
    match action {
        "background" => crate::miner::run("miner", "background", "", ctx),
        "history" => disks::history(ctx),
        "boot" => Ok(boot::report(&read(action, ctx)?.start)),
        _ => {
            let d = read(action, ctx)?;
            let mut out = String::new();
            if action == "overview" {
                out = overview(&d);
                let _ = writeln!(out, "\n{}\n", boot::report(&d.start));
            }
            out.push_str(&disks::record(ctx, d.storage)?);
            Ok(out)
        }
    }
}

#[cfg(windows)]
pub fn smoke(ctx: &Context) -> Report {
    let data = read("overview", ctx)?;
    if data.used.is_none() && data.storage.disks.is_empty() && data.start.startup.is_none() {
        return Err("Не удалось прочитать ни один источник диагностики ПК.".into());
    }
    if overview(&data).is_empty()
        || boot::report(&data.start).is_empty()
        || disks::summary(&data.storage, &[]).is_empty()
    {
        return Err("Пустой отчёт диагностики ПК.".into());
    }
    Ok(format!(
        "Сводка получена. Доступны счётчики памяти · {}, список дисков · {}, история запуска · {}.",
        data.used.is_some(),
        !data.storage.disks.is_empty(),
        !data.start.boots.is_empty()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_and_no_external_input() {
        let ctx = Context {
            data: Default::default(),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        };
        assert!(actions("other").is_empty());
        for (key, _, _) in actions("health") {
            assert!(run("health", key, "x", &ctx).is_err());
        }
        ctx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        for (key, _, _) in actions("health") {
            assert!(
                run("health", key, "", &ctx)
                    .unwrap_err()
                    .contains("остановлена")
            );
        }
    }
    #[test]
    #[cfg(windows)]
    fn overview_distinguishes_unreadable_volumes_from_full_and_healthy_ones() {
        let ctx = Context {
            data: Default::default(),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        };
        let mock = r#"
function Get-PhysicalDisk {}
function Get-WinEvent {}
function Get-CimInstance($ClassName) {
    if ($ClassName -eq 'Win32_LogicalDisk') {
        [pscustomobject]@{Size=100;FreeSpace=$null}
        [pscustomobject]@{Size=$null;FreeSpace=0}
        if ($env:X2_INPUT -eq 'mixed') {
            [pscustomobject]@{Size=100;FreeSpace=0}
            [pscustomobject]@{Size=100;FreeSpace=10}
        }
    }
}
"#;
        let script = format!("{mock}\n{}", include_str!("collect.ps1"));
        for (input, expected) in [("missing", None), ("mixed", Some(1))] {
            let raw = ps(&script, "overview", input, false, &ctx).unwrap();
            let data: Snapshot = serde_json::from_str(&raw).unwrap();
            assert_eq!(data.low, expected);
            let text = overview(&data);
            assert!(text.contains("Томов без данных о свободном месте · 2"));
            assert_eq!(text.contains("крупные папки"), expected.is_some());
        }
    }
    #[test]
    fn partial_measurements_are_not_treated_as_healthy() {
        let data: Snapshot = serde_json::from_str(
            r#"{"when":"2026-12-27 21:00:00","disks":[],"boots":[],"delays":[],"used":94,"low":0}"#,
        )
        .unwrap();
        let text = overview(&data);
        assert!(
            text.contains("в фоне")
                && text.contains("нет данных")
                && !text.contains("крупные папки")
        );
    }
}
