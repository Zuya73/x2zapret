use crate::{
    api::{Context, Report},
    maintenance::files,
};
use serde::{Deserialize, Serialize};
use std::fmt::Write;
use std::sync::Mutex;

static LOG: Mutex<()> = Mutex::new(());
const FILE: &str = "smart-history-v1.json";
const KEEP: usize = 64;

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Scan {
    when: String,
    pub disks: Vec<Drive>,
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct Drive {
    number: String,
    key: Option<String>,
    media: String,
    state: String,
    temp: Option<i32>,
    hours: Option<u64>,
    wear: Option<u32>,
    read: Option<u64>,
    write: Option<u64>,
}

fn valid(d: &Scan) -> bool {
    d.when.len() == 19
        && d.when
            .bytes()
            .all(|c| c.is_ascii_digit() || b" -:".contains(&c))
        && d.disks.len() <= 64
        && d.disks.iter().all(|v| {
            v.key
                .as_ref()
                .is_none_or(|k| k.len() == 64 && k.bytes().all(|c| c.is_ascii_hexdigit()))
                && [&v.number, &v.media, &v.state]
                    .iter()
                    .all(|s| s.len() <= 64 && !s.chars().any(|c| c.is_control()))
        })
}

fn load(ctx: &Context) -> Result<Vec<Scan>, String> {
    let Some(bytes) = files::read(&ctx.data.join(FILE))? else {
        return Ok(vec![]);
    };
    let scans: Vec<Scan> =
        serde_json::from_str(files::text(&bytes)?).map_err(|_| "История SMART повреждена.")?;
    if scans.len() > KEEP || !scans.iter().all(valid) {
        return Err("История SMART содержит неверные данные.".into());
    }
    Ok(scans)
}

fn unique<'a>(scan: &'a Scan, key: &str) -> Option<&'a Drive> {
    let mut found = scan.disks.iter().filter(|v| v.key.as_deref() == Some(key));
    let first = found.next()?;
    found.next().is_none().then_some(first)
}

fn common_counters(a: &Drive, b: &Drive) -> impl Iterator<Item = (&'static str, u64, u64)> {
    [
        ("Износ, п. п.", a.wear.map(u64::from), b.wear.map(u64::from)),
        ("Ошибки чтения", a.read, b.read),
        ("Ошибки записи", a.write, b.write),
        ("Часы работы", a.hours, b.hours),
    ]
    .into_iter()
    .filter_map(|(name, current, previous)| Some((name, current?, previous?)))
}

fn reading(d: &Drive) -> String {
    let value = |v: Option<u64>| v.map_or_else(|| "—".into(), |n| n.to_string());
    let state = match d.state.as_str() {
        "Healthy" => "штатно по Windows",
        "Warning" => "предупреждение Windows",
        "Unhealthy" => "неисправность по Windows",
        _ => "статус неизвестен",
    };
    let media = match d.media.as_str() {
        "SSD" => "SSD",
        "HDD" => "HDD",
        "SCM" => "SCM",
        _ => "тип не определён",
    };
    let temp = d.temp.filter(|n| (1..=150).contains(n)).map(|n| n as u64);
    format!(
        "Диск {} · {} · {}\nИзнос, % · {}   Температура, °C · {}   Часы · {}\nНеисправимые ошибки чтения / записи · {} / {}",
        d.number,
        media,
        state,
        value(d.wear.map(u64::from)),
        value(temp),
        value(d.hours),
        value(d.read),
        value(d.write)
    )
}

pub(super) fn summary(scan: &Scan, history: &[Scan]) -> String {
    let mut out = format!(
        "Состояние дисков · {}\nПрочерк означает, что контроллер не передал данные.\n",
        scan.when
    );
    if scan.disks.is_empty() {
        out.push_str("Windows не передала список дисков. Проверьте раздел SMART и доступ к службе хранилища.\n");
    }
    for d in &scan.disks {
        let _ = writeln!(out, "\n{}", reading(d));
        let errors = d.read.unwrap_or(0) > 0 || d.write.unwrap_or(0) > 0;
        if errors
            || matches!(d.state.as_str(), "Warning" | "Unhealthy")
            || d.wear.is_some_and(|v| v >= 100)
        {
            out.push_str("• Сохраните важные данные. До проверки накопителя утилитой производителя отложите нагрузочные тесты.\n");
        }
        if d.wear.is_some_and(|v| v >= 90) {
            out.push_str("• Высокий показатель износа, порог отчёта 90%. Сверьте ресурс по данным производителя.\n");
        }
        let Some(key) = d.key.as_deref().filter(|k| unique(scan, k).is_some()) else {
            out.push_str("Нет однозначного идентификатора. Сравнение пропущено.\n");
            continue;
        };
        let mut previous = history
            .iter()
            .rev()
            .filter_map(|s| unique(s, key).map(|d| (&s.when, d)))
            .peekable();
        if previous.peek().is_none() {
            out.push_str("Это первый замер накопителя.\n");
            continue;
        }
        // Windows can return the drive identity even when reading SMART fails.
        // Keep one common baseline date and skip snapshots with no shared data.
        let Some((date, before)) = previous.find(|(_, b)| common_counters(d, b).next().is_some())
        else {
            out.push_str("Нет общих доступных счётчиков.\n");
            continue;
        };
        let _ = writeln!(out, "Изменения с {date}");
        for (name, current, old) in common_counters(d, before) {
            if let Some(delta) = current.checked_sub(old) {
                let _ = writeln!(out, "{name} · +{delta}");
            } else {
                let _ = writeln!(
                    out,
                    "{name} · значение уменьшилось, возможен сброс счётчика"
                );
            }
        }
    }
    out
}

pub(super) fn record(ctx: &Context, scan: Scan) -> Report {
    if !valid(&scan) {
        return Err("Показания дисков некорректны.".into());
    }
    if scan.disks.is_empty() {
        return Ok(summary(&scan, &[]));
    }
    let _guard = LOG.try_lock().map_err(|_| "История SMART занята.")?;
    let mut previous = match load(ctx) {
        Ok(v) => v,
        Err(_) => {
            return Ok(format!(
                "{}\nИстория недоступна, сравнение пропущено. Исходный файл сохранён.",
                summary(&scan, &[]).replace("Это первый замер накопителя.\n", "")
            ));
        }
    };
    let mut out = summary(&scan, &previous);
    previous.push(scan);
    if previous.len() > KEEP {
        previous.remove(0);
    }
    let data =
        serde_json::to_vec(&previous).map_err(|_| "Не удалось сформировать историю SMART.")?;
    if ctx.cancelled() {
        return Err("Проверка остановлена.".into());
    }
    if files::write(&ctx.data.join(FILE), &data, true).is_err() {
        out.push_str("Не удалось сохранить снимок SMART.\n");
    }
    Ok(out)
}

pub(super) fn history(ctx: &Context) -> Report {
    let scans = load(ctx)?;
    if scans.is_empty() {
        return Ok("Сначала выполните «Проверить диски».".into());
    }
    let mut out = String::from(
        "История SMART · последние 64 проверки ПК или дисков. Сверяйте метку перед сравнением, номер диска может измениться.\n",
    );
    for scan in scans.iter().rev() {
        let _ = writeln!(out, "\n{}", scan.when);
        for drive in &scan.disks {
            let tag = drive
                .key
                .as_deref()
                .filter(|k| unique(scan, k).is_some())
                .map(|k| &k[..8])
                .unwrap_or("нет метки");
            let _ = writeln!(out, "{tag} · {}", reading(drive));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scan(wear: u32) -> Scan {
        Scan {
            when: "2026-12-27 21:00:00".into(),
            disks: vec![Drive {
                number: "1".into(),
                key: Some("F".repeat(64)),
                media: "SSD".into(),
                state: "Healthy".into(),
                wear: Some(wear),
                ..Default::default()
            }],
        }
    }
    #[test]
    fn compares_identity_instead_of_drive_number() {
        let previous = [scan(80)];
        let mut now = scan(91);
        now.disks[0].number = "2".into();
        let text = summary(&now, &previous);
        assert!(text.contains("+11") && text.contains("Высокий"));
        now.disks[0].number = "1".into();
        now.disks[0].key = Some("A".repeat(64));
        assert!(!summary(&now, &previous).contains("+11"));
        now.disks.extend(scan(91).disks);
        now.disks.extend(scan(91).disks);
        assert!(!summary(&now, &previous).contains("+11"));
    }
    #[test]
    fn skips_missing_smart_readings_without_losing_the_baseline_date() {
        let mut previous = [scan(5), scan(8), scan(0)];
        previous[1].when = "2026-12-28 10:00:00".into();
        previous[2].when = "2026-12-29 10:00:00".into();
        previous[2].disks[0].wear = None;
        let mut current = scan(11);
        current.when = "2026-12-30 10:00:00".into();
        let text = summary(&current, &previous);
        assert!(text.contains("Изменения с 2026-12-28 10:00:00"));
        assert!(text.contains("Износ, п. п. · +3"));
        let missing = summary(&current, &previous[2..]);
        assert!(missing.contains("Нет общих") && !missing.contains("первый замер"));
    }

    #[test]
    fn alert_on_errors_and_preserve_missing_values() {
        let mut now = scan(8);
        now.disks[0].read = Some(1);
        let text = summary(&now, &[scan(9)]);
        assert!(text.contains("сброс") && text.contains("Сохраните") && text.contains("1 / —"));
    }
    #[test]
    fn smart_bom_history_keeps_the_previous_baseline() {
        let ctx = Context {
            data: std::env::temp_dir().join(files::nonce()),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        };
        let rows = serde_json::to_string(&[scan(10)]).unwrap();
        files::write(
            &ctx.data.join(FILE),
            format!("\u{feff}{rows}").as_bytes(),
            false,
        )
        .unwrap();
        let previous = load(&ctx).unwrap();
        assert!(summary(&scan(11), &previous).contains("Износ, п. п. · +1"));
        assert!(history(&ctx).unwrap().contains("FFFFFFFF"));
        std::fs::remove_dir_all(ctx.data).unwrap();
    }

    #[test]
    fn corrupt_history_is_not_replaced() {
        let data = std::env::temp_dir().join(files::nonce());
        let ctx = Context {
            data: data.clone(),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        };
        record(&ctx, scan(10)).unwrap();
        assert!(record(&ctx, scan(11)).unwrap().contains("+1"));
        assert!(history(&ctx).unwrap().contains("FFFFFFFF"));
        files::write(&data.join(FILE), b"broken", true).unwrap();
        assert!(record(&ctx, scan(13)).unwrap().contains("Исходный файл"));
        assert_eq!(files::read(&data.join(FILE)).unwrap().unwrap(), b"broken");
        std::fs::remove_dir_all(data).unwrap();
    }
}
