mod monitor;
use super::{Context, Report, check, command::ps, files, filtered, io, stamp, storage};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;

#[derive(Deserialize)]
struct Section {
    rows: Vec<Property>,
    warnings: Vec<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Property {
    device: String,
    property: String,
    value: String,
    sensitive: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Row {
    name: String,
    value: String,
    detail: String,
    status: String,
}
#[derive(Deserialize, Serialize)]
struct Metric {
    name: String,
    value: f64,
    unit: String,
    time: String,
}

fn json<T: serde::de::DeserializeOwned>(s: &str) -> Result<T, String> {
    serde_json::from_str(s).map_err(|e| format!("Windows вернула неполный отчёт: {e}"))
}
fn format_section(s: Section) -> String {
    let mut list = Vec::new();
    for row in s.rows.into_iter().filter(|r| !r.sensitive) {
        list.push(format!("{} · {}: {}", row.device, row.property, row.value))
    }
    list.extend(s.warnings);
    list.join("\n")
}
fn records(kind: &str, ctx: &Context) -> Result<Vec<Row>, String> {
    let query = match kind {
        "health" => include_str!("queries/health.ps1"),
        "smart" => include_str!("queries/drives.ps1"),
        "software" => include_str!("queries/software.ps1"),
        "errors" | "bsod" => include_str!("queries/errors.ps1"),
        "tasks" => include_str!("queries/tasks.ps1"),
        "driverlog" => include_str!("queries/driverlog.ps1"),
        "drivers" | "bad" => include_str!("queries/drivers.ps1"),
        _ => return Err("Нет такой категории диагностики.".into()),
    };
    let source = format!(
        "{}\n{query}\nConvertTo-Json -InputObject ($rows.ToArray()) -Compress -Depth 3",
        include_str!("queries/header.ps1")
    );
    json(&ps(&source, kind, "", false, ctx)?)
}

fn reports(ctx: &Context) -> Result<PathBuf, String> {
    let path = ctx.data.join("system-reports");
    fs::create_dir_all(&path).map_err(io)?;
    files::verified_path(&path)?;
    Ok(path)
}
fn history_files(id: &str, ctx: &Context) -> Result<Vec<PathBuf>, String> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(reports(ctx)?).map_err(io)?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if let Some(value) = name
            .strip_prefix(id)
            .and_then(|s| s.strip_prefix('-'))
            .and_then(|s| s.strip_suffix(".json"))
            && value.len() == 13
            && value.bytes().all(|c| c.is_ascii_digit())
            && entry.file_type().is_ok_and(|t| t.is_file())
        {
            paths.push(entry.path());
        }
    }
    paths.sort_unstable_by(|a, b| b.cmp(a));
    Ok(paths)
}
fn save<T: Serialize>(id: &str, items: &T, ctx: &Context) -> Result<(), String> {
    let encoded = serde_json::to_vec(items).map_err(|e| e.to_string())?;
    if encoded.len() > 4 * 1024 * 1024 {
        return Err("Слишком большой объём данных для истории.".into());
    }
    let path = reports(ctx)?.join(format!("{id}-{}.json", stamp()));
    let mut file = File::create_new(path).map_err(io)?;
    file.write_all(&encoded).map_err(io)?;
    file.sync_all().map_err(io)?;
    for old in history_files(id, ctx)?.iter().skip(30) {
        if files::verified_path(old).is_ok() {
            let _ = fs::remove_file(old);
        }
    }
    Ok(())
}
// Keep matching readings tied to their timestamp, even when the timestamp
// itself doesn't contain the sensor or drive name used as a filter.
fn history_match(snapshot: &str, header: &str, needle: &str) -> Option<String> {
    if header.to_lowercase().contains(needle) {
        return Some(snapshot.to_owned());
    }
    let mut matches = snapshot
        .lines()
        .filter(|s| s.to_lowercase().contains(needle));
    let first = matches.next()?;
    Some(
        [header, first]
            .into_iter()
            .chain(matches)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

fn history(id: &str, csv: bool, search: &str, ctx: &Context) -> Report {
    let mut lines = Vec::new();
    let mut paths = history_files(id, ctx)?;
    paths.truncate(30);
    if csv {
        // Decode one snapshot at a time instead of retaining 30 complete series.
        return monitor::export(
            paths.iter().rev().map(|path| monitor::read_series(path)),
            ctx,
        );
    }
    let needle = search.to_lowercase();
    let mut available = false;
    for path in &paths {
        check(ctx)?;
        files::verified_path(path)?;
        if path.metadata().map_err(io)?.len() > 4 * 1024 * 1024 {
            continue;
        }
        let data = fs::read_to_string(path).map_err(io)?;
        let matched = if id == "smart" {
            let Ok(snapshot) = json::<String>(&data) else {
                continue;
            };
            history_match(
                &snapshot,
                snapshot.lines().next().unwrap_or_default(),
                &needle,
            )
        } else if let Ok(series) = json::<Vec<Metric>>(&data) {
            history_match(
                &monitor::display(&series, ctx),
                &time_range(&series),
                &needle,
            )
        } else {
            continue;
        };
        available = true;
        lines.extend(matched);
    }
    if !available {
        return Ok("Снимков пока нет.".into());
    }
    Ok(filtered(&lines.join("\n\n"), ""))
}
fn field(value: &str) -> String {
    let prefix = if value.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", value.replace('"', "\"\""))
}
fn csv_row(output: &mut String, columns: [&str; 4]) {
    output.push_str(&columns.map(field).join(";"));
    output.push_str("\r\n");
}
fn pc_csv(output: &mut String, label: &str, section: Section) -> usize {
    let count = section.warnings.len();
    for row in section.rows.into_iter().filter(|r| !r.sensitive) {
        csv_row(output, [label, &row.device, &row.property, &row.value]);
    }
    for message in section.warnings {
        csv_row(output, [label, "Предупреждение", "", &message]);
    }
    count
}
fn save_csv(id: &str, data: &str, ctx: &Context) -> Report {
    if !ctx.confirmed {
        return Err("Подтвердите экспорт.".into());
    }
    check(ctx)?;
    let path = reports(ctx)?.join(format!("{id}-{}.csv", stamp()));
    let mut file = File::create_new(&path).map_err(io)?;
    let saved = file
        .write_all(data.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = saved {
        let _ = fs::remove_file(&path);
        return Err(io(e));
    }
    Ok(format!("Отчёт CSV сохранён.\n{}", path.display()))
}
pub(super) fn export_report(id: &str, ctx: &Context) -> Report {
    if !ctx.confirmed {
        return Err("Подтвердите экспорт.".into());
    }
    let mut data = String::from("\u{feff}");
    let mut warnings = 0;
    if id == "pc-health" {
        csv_row(&mut data, ["Раздел", "Устройство", "Свойство", "Значение"]);
        for (action, label, _) in super::actions("pc") {
            check(ctx)?;
            let raw = ps(include_str!("queries/pc.ps1"), action, "", false, ctx)?;
            warnings += pc_csv(&mut data, label, json(&raw)?);
        }
    } else {
        let (kind, header) = match id {
            "software" => (
                "software",
                ["Программа", "Версия", "Размер и дата", "Издатель"],
            ),
            "drivers" => (
                "drivers",
                [
                    "Устройство",
                    "Версия",
                    "Поставщик, производитель, дата и INF",
                    "Состояние",
                ],
            ),
            "recovery" => ("errors", ["Событие", "Код", "Сообщение", "Дата"]),
            _ => return Err("Неизвестный тип отчёта.".into()),
        };
        csv_row(&mut data, header);
        for row in records(kind, ctx)? {
            check(ctx)?;
            csv_row(&mut data, [&row.name, &row.value, &row.detail, &row.status]);
        }
    }
    let report = save_csv(id, &data, ctx)?;
    if warnings > 0 {
        return Ok(format!(
            "{report}\nПредупреждений поставщиков данных: {warnings}. Подробности в отчёте."
        ));
    }
    Ok(report)
}

fn time_range(series: &[Metric]) -> String {
    match (series.first(), series.last()) {
        (Some(a), Some(b)) if a.time != b.time => format!("{} → {}", a.time, b.time),
        (Some(a), _) => a.time.clone(),
        _ => String::new(),
    }
}

fn metrics(series: &[Metric], limits: &monitor::Limits) -> String {
    let mut groups = BTreeMap::<(&str, &str), (&str, Vec<f64>)>::new();
    for item in series {
        let (last_seen, values) = groups.entry((&item.name, &item.unit)).or_default();
        *last_seen = &item.time;
        values.push(item.value);
    }
    let mut rows = vec![time_range(series)];
    for ((name, unit), (last_seen, values)) in groups {
        let (min, max) = values
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| {
                (a.min(v), b.max(v))
            });
        let n = values.len();
        let last = values[n - 1];
        let id = monitor::code(name, unit);
        let mut row = format!("[{id}] {name} · {last:.1} {unit}");
        if series.last().is_some_and(|m| m.time != last_seen) {
            row.push_str(&format!(" · последнее показание {last_seen}"));
        }
        if n > 1 {
            let graph = values
                .chunks(n.div_ceil(48))
                .map(|slice| {
                    let v = slice.iter().sum::<f64>() / slice.len() as f64;
                    let index = if max == min {
                        3
                    } else {
                        (7.0 * (v - min) / (max - min)).round() as usize
                    };
                    ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][index.min(7)]
                })
                .collect::<String>();
            row.push_str(&format!(
                "  {graph}  мин. {min:.1} · сред. {:.1} · макс. {max:.1}",
                values.iter().sum::<f64>() / n as f64
            ));
        }
        if let Some(rule) = limits.get(&id) {
            let exceeded = values.iter().filter(|v| rule.triggered(**v)).count();
            row.push_str(&format!(
                " · порог {} · нарушений: {exceeded}/{n}",
                rule.label()
            ));
            if exceeded > 0 {
                row.insert_str(0, "Внимание · ");
            }
        }
        if unit == "°C" && max >= 90.0 && !name.starts_with("ACPI") {
            row.push_str(" · зафиксировано 90 °C или выше")
        }
        rows.push(row);
    }
    rows.push("Термозоны ACPI не равнозначны температуре процессора. Доступность датчиков зависит от оборудования и поставщика WMI.".into());
    rows.join("\n")
}
fn sample(count: usize, ctx: &Context) -> Result<Vec<Metric>, String> {
    if !(1..=30).contains(&count) {
        return Err("Число замеров вне допустимого диапазона.".into());
    }
    let output = ps(
        include_str!("queries/sample.ps1"),
        "sample",
        &count.to_string(),
        false,
        ctx,
    )?;
    let series: Vec<Metric> = json(&output)?;
    if series.is_empty() {
        return Err("Windows не передала показания датчиков.".into());
    }
    Ok(series)
}

pub(super) fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    if matches!(action, "limits" | "set-limit" | "unset-limit") {
        return monitor::configure(action, input, ctx);
    }
    if action == "trend" {
        return monitor::trends(input, ctx);
    }
    if action == "history" || action == "csv" {
        return history(id, action == "csv", input, ctx);
    }
    if matches!(action, "sample" | "observe" | "sensors") {
        let count = if action != "sensors" {
            if input.is_empty() {
                5
            } else {
                input
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (2..=30).contains(n))
                    .ok_or("Укажите число замеров от 2 до 30.")?
            }
        } else {
            1
        };
        let series = sample(count, ctx)?;
        let mut text = monitor::display(&series, ctx);
        if let Err(e) = save("sensors", &series, ctx) {
            text.push_str(&format!("\nИстория недоступна: {e}"))
        }
        if action == "observe" {
            let report = monitor::export(std::iter::once(Ok(&series)), ctx)
                .map_err(|e| format!("{text}\nЭкспорт не выполнен: {e}"))?;
            text.push_str(&format!("\n{report}"));
        }
        return Ok(text);
    }
    if id == "pc" || matches!(action, "disks" | "devices") {
        let output = ps(include_str!("queries/pc.ps1"), action, "", false, ctx)?;
        return Ok(filtered(&format_section(json(&output)?), input));
    }
    let mut lines = Vec::new();
    let bad_only = action == "bad" || (id == "pc-health" && action == "drivers");
    for row in records(action, ctx)? {
        check(ctx)?;
        if bad_only
            && !(row.name == "Неизвестное устройство"
                || row.status.starts_with("Код ")
                || matches!(row.status.as_str(), "Нет драйвера" | "Проверить подпись"))
        {
            continue;
        }
        if action == "bsod"
            && !matches!(
                row.name.as_str(),
                "Внезапная перезагрузка" | "Неожиданное отключение" | "Сбой Windows / BSOD"
            )
        {
            continue;
        }
        if action == "smart" && row.status == "NVME_LOG" {
            let log = row
                .detail
                .parse::<u32>()
                .ok()
                .and_then(storage::nvme)
                .unwrap_or_else(|| "Журнал NVMe недоступен".into());
            lines.push(format!("{} · {log}", row.name));
            continue;
        }
        let mut line = [row.name, row.value, row.detail, row.status]
            .into_iter()
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("  ·  ");
        if action == "health" {
            if line.contains("Мало места") {
                line.push_str(" · проверьте крупные файлы в разделе «Занятое место»")
            }
            if line.contains("Высокая загрузка") {
                line.push_str(" · посмотрите процессы в сведениях о ПК")
            }
        }
        lines.push(line);
    }
    if action == "health" {
        match sample(1, ctx) {
            Ok(s) => lines.push(monitor::display(&s, ctx)),
            Err(e) => lines.push(format!("Датчики недоступны: {e}")),
        }
        check(ctx)?;
    }
    if action == "smart" {
        lines.push("Пропущенные счётчики не считаются нулевыми. При предупреждении сохраните резервную копию данных.".into());
        if let Err(e) = save("smart", &lines.join("\n"), ctx) {
            lines.push(format!("История недоступна: {e}"))
        }
    }
    Ok(filtered(&lines.join("\n"), input))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn missing_capacity_counters_are_not_treated_as_zero_free_space() {
        let ctx = Context {
            data: Default::default(),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        };
        let mock = r#"
function Get-CimInstance($ClassName) {
    $free = if ($env:X2_ACTION -eq 'zero') {0} else {$null}
    switch ($ClassName) {
        'Win32_OperatingSystem' { [pscustomobject]@{LastBootUpTime=[datetime]::Today;TotalVisibleMemorySize=100;FreePhysicalMemory=$free} }
        'Win32_LogicalDisk' { [pscustomobject]@{DeviceID='D:';Size=100;FreeSpace=$free} }
    }
}
function Get-NetAdapter {}
function Get-WinEvent {}
"#;
        let query = format!(
            "{mock}\n{}\n{}\nConvertTo-Json -InputObject ($rows.ToArray()) -Compress",
            include_str!("queries/header.ps1"),
            include_str!("queries/health.ps1")
        );
        for (action, expected) in [
            ("missing", ["", ""]),
            ("zero", ["Высокая загрузка", "Мало места"]),
        ] {
            let rows: Vec<Row> = json(&ps(&query, action, "", false, &ctx).unwrap()).unwrap();
            for (name, status) in ["Память", "Диск D:"].into_iter().zip(expected) {
                let row = rows.iter().find(|r| r.name == name).unwrap();
                assert_eq!(row.status, status);
                assert_eq!(row.value == "Нет данных", action == "missing");
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn sampling_recovers_after_a_missing_provider_and_skips_unknown_memory() {
        let ctx = Context {
            data: Default::default(),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        };
        let mock = r#"
function Start-Sleep {}
function Get-CimInstance($ClassName,$Namespace) {
    switch ($ClassName) {
        'Win32_OperatingSystem' { [pscustomobject]@{TotalVisibleMemorySize=100;FreePhysicalMemory=$null} }
        'Win32_PerfFormattedData_PerfDisk_PhysicalDisk' { if ($index -ne 1) { [pscustomobject]@{DiskReadBytesPersec=1MB} } }
        'Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine' { if ($index -ne 1) { [pscustomobject]@{Name='3D';UtilizationPercentage=30} } }
        'Sensor' { if ($index -ne 1 -and $Namespace -eq 'root/LibreHardwareMonitor') { [pscustomobject]@{SensorType='Temperature';Name='CPU';Value=60} } }
    }
}
"#;
        let script = format!("{mock}\n{}", include_str!("queries/sample.ps1"));
        let rows: Vec<Metric> = json(&ps(&script, "sample", "6", false, &ctx).unwrap()).unwrap();
        assert!(!rows.iter().any(|r| r.name == "Занято памяти"));
        for unit in ["МиБ/с", "%", "°C"] {
            assert!(
                rows.iter().filter(|r| r.unit == unit).count() >= 2,
                "{unit}"
            );
        }
    }

    #[test]
    fn filtering_history_keeps_dates_only_for_matching_snapshots() {
        let dir = std::env::temp_dir().join(crate::maintenance::files::nonce());
        let ctx = Context {
            data: dir.clone(),
            bundle: dir.clone(),
            cancel: Default::default(),
            confirmed: false,
        };
        let folder = reports(&ctx).unwrap();
        for (i, model) in [(1, "SSD"), (2, "HDD"), (3, "SSD")] {
            let snapshot = format!("Снимок 12:0{i}\nДиск 0 · {model}\nДиск 1 · другой");
            fs::write(
                folder.join(format!("smart-100000000000{i}.json")),
                serde_json::to_string(&snapshot).unwrap(),
            )
            .unwrap();
        }
        assert_eq!(
            history("smart", false, "sSd", &ctx).unwrap(),
            "Снимок 12:03\nДиск 0 · SSD\n\nСнимок 12:01\nДиск 0 · SSD"
        );
        assert_eq!(
            history("smart", false, "NVMe", &ctx).unwrap(),
            "Совпадений нет."
        );
        let series = [("CPU", "12:04"), ("GPU", "12:05")].map(|(name, time)| Metric {
            name: name.into(),
            time: time.into(),
            unit: "%".into(),
            value: 42.0,
        });
        save("sensors", &series, &ctx).unwrap();
        for text in [
            history("sensors", false, "cpu", &ctx).unwrap(),
            monitor::trends("cpu", &ctx).unwrap(),
        ] {
            assert!(
                text.contains("12:04 → 12:05\n") && text.contains("CPU") && !text.contains("GPU")
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn report_excludes_sensitive_fields() {
        let raw = r#"{"rows":[{"Device":"CPU","Property":"Модель","Value":"5600","Sensitive":false},{"Device":"PC","Property":"Serial","Value":"personal","Sensitive":true}],"warnings":["warning"]}"#;
        let output = format_section(json(raw).unwrap());
        assert!(
            output.contains("5600") && output.contains("warning") && !output.contains("personal")
        );
    }
    #[test]
    fn csv_omits_private_fields_and_cannot_write_without_consent() {
        let section:Section=json(r#"{"rows":[{"Device":"CPU","Property":"Тип","Value":"=bad","Sensitive":false},{"Device":"SSD","Property":"Серия","Value":"secret","Sensitive":true}],"warnings":["partial"]}"#).unwrap();
        let mut output = String::new();
        assert_eq!(pc_csv(&mut output, "ПК", section), 1);
        assert!(
            output.contains("'=bad") && output.contains("partial") && !output.contains("secret")
        );
        let dir = std::env::temp_dir().join(format!("x2-csv-{}-{}", std::process::id(), stamp()));
        let mut ctx = Context {
            data: dir.clone(),
            bundle: dir.clone(),
            cancel: Default::default(),
            confirmed: false,
        };
        assert!(save_csv("pc-health", &output, &ctx).is_err());
        assert!(!dir.exists());
        ctx.confirmed = true;
        let result = save_csv("pc-health", &output, &ctx).unwrap();
        assert_eq!(
            fs::read_to_string(result.lines().last().unwrap()).unwrap(),
            output
        );
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn escape_csv_formula_and_quotes() {
        assert_eq!(field(" =1+1"), "\"' =1+1\"");
        assert_eq!(field("тест;\"x\""), "\"тест;\"\"x\"\"\"");
    }
    #[test]
    fn disconnected_sensor_retains_its_own_last_reading_time() {
        let series =
            [("GPU", "10:00"), ("GPU", "10:05"), ("CPU", "11:00")].map(|(name, time)| Metric {
                name: name.into(),
                time: time.into(),
                unit: "%".into(),
                value: 45.0,
            });
        let output = metrics(&series, &monitor::Limits::new());
        assert!(output.contains("GPU · 45.0 % · последнее показание 10:05"));
        assert_eq!(output.matches("последнее показание").count(), 1);
    }

    #[test]
    fn elevated_temperature_and_equal_samples() {
        let values = (0..4)
            .map(|_| Metric {
                name: "CPU".into(),
                time: "15:00".into(),
                unit: "°C".into(),
                value: 95.0,
            })
            .collect::<Vec<_>>();
        let output = metrics(&values, &monitor::Limits::new());
        assert!(
            output.contains("сред. 95.0") && output.contains("90 °C") && !output.contains("NaN")
        )
    }
}
