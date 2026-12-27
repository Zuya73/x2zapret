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
fn history(id: &str, csv: bool, search: &str, ctx: &Context) -> Report {
    let mut lines = Vec::new();
    let mut export = Vec::new();
    let mut paths = history_files(id, ctx)?;
    paths.truncate(30);
    if csv {
        paths.reverse();
    }
    for path in &paths {
        check(ctx)?;
        files::verified_path(path)?;
        if path.metadata().map_err(io)?.len() > 4 * 1024 * 1024 {
            continue;
        }
        let data = fs::read_to_string(path).map_err(io)?;
        if id == "smart" {
            if let Ok(snapshot) = json::<String>(&data) {
                lines.push(snapshot)
            }
        } else if let Ok(series) = json::<Vec<Metric>>(&data) {
            if csv {
                export.extend(series);
            } else {
                lines.push(monitor::display(&series, ctx))
            }
        }
    }
    if csv {
        return monitor::export(export.iter(), ctx);
    }
    if lines.is_empty() {
        return Ok("Снимков пока нет.".into());
    }
    Ok(filtered(&lines.join("\n\n"), search))
}
fn field(value: &str) -> String {
    let prefix = if value.trim_start().starts_with(['=', '+', '-', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", value.replace('"', "\"\""))
}
fn metrics(series: &[Metric], limits: &monitor::Limits) -> String {
    let mut groups = BTreeMap::<(&str, &str), Vec<f64>>::new();
    for item in series {
        groups
            .entry((&item.name, &item.unit))
            .or_default()
            .push(item.value)
    }
    let mut rows = vec![match (series.first(), series.last()) {
        (Some(a), Some(b)) if a.time != b.time => format!("{} → {}", a.time, b.time),
        (Some(a), _) => a.time.clone(),
        _ => String::new(),
    }];
    for ((name, unit), values) in groups {
        let (min, max) = values
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &v| {
                (a.min(v), b.max(v))
            });
        let n = values.len();
        let last = values[n - 1];
        let id = monitor::code(name, unit);
        let mut row = format!("[{id}] {name} · {last:.1} {unit}");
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
            let report = monitor::export(series.iter(), ctx)
                .unwrap_or_else(|e| format!("Экспорт не выполнен: {e}"));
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
    #[test]
    fn report_excludes_sensitive_fields() {
        let raw = r#"{"rows":[{"Device":"CPU","Property":"Модель","Value":"5600","Sensitive":false},{"Device":"PC","Property":"Serial","Value":"personal","Sensitive":true}],"warnings":["warning"]}"#;
        let output = format_section(json(raw).unwrap());
        assert!(
            output.contains("5600") && output.contains("warning") && !output.contains("personal")
        );
    }
    #[test]
    fn escape_csv_formula_and_quotes() {
        assert_eq!(field(" =1+1"), "\"' =1+1\"");
        assert_eq!(field("тест;\"x\""), "\"тест;\"\"x\"\"\"");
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
