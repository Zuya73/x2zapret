use super::*;
use crate::live::frames::{fields, number};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write;
use std::io::Read;
use std::path::Path;

pub(super) fn read(input: &str, archive: &Archive, ctx: &Context) -> Report {
    let (path, offset) = offset(input)?;
    let path = Path::new(path.trim().trim_matches('"'));
    #[cfg(windows)]
    if !matches!(path.components().next(),Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
    {
        return Err("Выберите локальный диск.".into());
    }
    if !path.is_absolute()
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("csv"))
    {
        return Err("Введите полный путь к CSV PresentMon.".into());
    }
    files::check(path)?;
    const LIMIT: u64 = 64 * 1024 * 1024;
    let meta = path.metadata().map_err(files::error)?;
    if !meta.is_file() || meta.len() > LIMIT {
        return Err("Нужен файл до 64 МиБ.".into());
    }
    let mut csv = String::new();
    std::fs::File::open(path)
        .map_err(files::error)?
        .take(LIMIT + 1)
        .read_to_string(&mut csv)
        .map_err(|_| "Проверьте кодировку UTF-8.")?;
    if csv.len() as u64 > LIMIT {
        return Err("Слишком большой файл.".into());
    }
    analyze(&csv, offset, archive, ctx)
}

fn offset(input: &str) -> Result<(&str, i64), String> {
    let Some((path, offset)) = input.rsplit_once('|') else {
        return Ok((input, 0));
    };
    let seconds = offset
        .trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|n| (-86400.0..=86400.).contains(n))
        .ok_or("Сдвиг задаётся в секундах до 24 часов.")?;
    Ok((path, (seconds * 1000.).round() as i64))
}

#[derive(Default)]
struct Stream {
    frames: usize,
    slow: usize,
    matched: usize,
    unanswered: usize,
    peaks: Vec<(f64, u64, Option<usize>)>,
    tags: [usize; 7],
}
const FLAGS: [(usize, f64, &str); 7] = [
    (0, 90., "CPU ≥90%"),
    (1, 95., "GPU ≥95%"),
    (2, 90., "ОЗУ ≥90%"),
    (3, 90., "CPU ≥90°C"),
    (4, 90., "GPU ≥90°C"),
    (7, 30., "диск ≥30 мс"),
    (9, 100., "пинг ≥100 мс"),
];
const MATCH_MS: u64 = 2500;
impl Stream {
    fn add(&mut self, at: u64, ms: f64, archive: &Archive) {
        self.frames += 1;
        if ms < 50. {
            return;
        }
        self.slow += 1;
        let rows = &archive.samples;
        // A slow reading can hide another valid sample on the same side of the frame.
        let first = rows.partition_point(|s| s.at < at.saturating_sub(MATCH_MS));
        let index = (first..rows.len())
            .take_while(|&i| rows[i].at <= at + MATCH_MS)
            .filter(|&i| rows[i].usable_for_matching())
            .min_by_key(|&i| (rows[i].at.abs_diff(at), rows[i].at < at));
        // A sensor gap must not hide the slowest frames in the capture.
        let pos = self.peaks.partition_point(|&(n, _, _)| n >= ms);
        if pos < 12 {
            self.peaks.insert(pos, (ms, at, index));
            self.peaks.truncate(12);
        }
        let Some(index) = index else {
            return;
        };
        let row = &rows[index];
        self.matched += 1;
        self.unanswered += usize::from(row.timeout);
        for (i, (field, limit, _)) in FLAGS.iter().enumerate() {
            if row.values[*field].is_some_and(|v| v >= *limit) {
                self.tags[i] += 1;
            }
        }
    }
}

pub(super) fn analyze(text: &str, offset: i64, archive: &Archive, ctx: &Context) -> Report {
    let r = archive
        .runs
        .back()
        .ok_or("Сначала запишите игровую сессию.")?;
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let first = lines.next().ok_or("Пустая таблица.")?;
    let sep = if first.contains(';') { ';' } else { ',' };
    let names = fields(first, sep)?;
    let index = |name: &str| {
        names
            .iter()
            .position(|v| v.trim().eq_ignore_ascii_case(name))
    };
    let frame = index("FrameTime")
        .or_else(|| index("MsBetweenPresents"))
        .ok_or("Нет FrameTime или MsBetweenPresents.")?;
    let (time, factor) = index("TimeInSeconds")
        .map(|i| (i, 1000.))
        .or_else(|| {
            index("CPUStartTime")
                .or_else(|| index("CPUStartTime(ms)"))
                .map(|i| (i, 1.))
        })
        .ok_or("Нужно относительное время в TimeInSeconds или CPUStartTime (мс).")?;
    let keys = [
        index("Application"),
        index("ProcessID"),
        index("SwapChainAddress"),
    ];
    let mut groups = BTreeMap::<[Cow<'_, str>; 3], Stream>::new();
    let first_at = archive.samples[0].at.saturating_sub(MATCH_MS);
    let mut ignored = 0;
    for (i, line) in lines.enumerate() {
        if ctx.cancelled() {
            return Err("Импорт отменён.".into());
        }
        if i >= 1_000_000 {
            return Err("В записи больше миллиона строк.".into());
        }
        let row = fields(line, sep)?;
        if row.len() != names.len() {
            ignored += 1;
            continue;
        }
        let Some(ms) = number(&row[frame]).filter(|n| (0.001..=60000.).contains(n)) else {
            ignored += 1;
            continue;
        };
        let Some(delta) = number(&row[time])
            .map(|n| n * factor)
            .filter(|n| (0.0..=172_800_000.).contains(n))
        else {
            ignored += 1;
            continue;
        };
        let Some(at) = r.start.checked_add_signed(offset + delta.round() as i64) else {
            continue;
        };
        if at < first_at || at > r.end + MATCH_MS {
            continue;
        }
        let key = keys.map(|index| index.map(|i| row[i].clone()).unwrap_or_default());
        groups.entry(key).or_default().add(at, ms, archive);
        if groups.len() > 512 {
            return Err("Слишком много потоков. Выберите запись одной игры.".into());
        }
    }
    let streams = groups.len();
    let ([app, pid, _], s) = groups.into_iter().max_by_key(|(_, s)| s.frames).ok_or(
        "Кадры не попали в последние пять минут. Проверьте столбцы времени и сдвиг запуска CSV.",
    )?;
    let name = app
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect::<String>();
    let pid = pid
        .parse::<u32>()
        .ok()
        .map_or_else(|| "—".into(), |n| n.to_string());
    let mut out = format!(
        "Самый активный из {streams} потоков · {name} · PID {pid}\nСдвиг CSV {offset} мс · некорректных строк {ignored}\nКадров в окне {} · от 50 мс {} · рядом с замером {}\n",
        s.frames, s.slow, s.matched
    );
    if s.matched > 0 {
        out.push_str("Число медленных кадров, рядом с которыми отмечены высокие значения\n");
        for (i, (_, _, label)) in FLAGS.iter().enumerate() {
            if s.tags[i] > 0 {
                let _ = writeln!(out, "{label} · {}", s.tags[i]);
            }
        }
        if s.unanswered > 0 {
            let _ = writeln!(out, "Пинг без ответа · {}", s.unanswered);
        }
        if s.tags.iter().all(|n| *n == 0) && s.unanswered == 0 {
            out.push_str("Среди доступных значений превышений нет.\n")
        }
        out.push_str("\nЧто проверить при повторе\n");
        if s.tags[0] > 0 || s.tags[2] > 0 {
            out.push_str("Закройте фоновые задачи и сравните тот же участок игры.\n");
        }
        if s.tags[1] > 0 {
            out.push_str("Снизьте разрешение рендера и сравните длительность кадров.\n");
        }
        if s.tags[3] > 0 || s.tags[4] > 0 {
            out.push_str("Сопоставьте температуру с падением частоты на шкале записи.\n");
        }
        if s.tags[5] > 0 {
            out.push_str("Проверьте SMART, дождитесь окончания обновлений и загрузок.\n");
        }
        if s.tags[6] > 0 || s.unanswered > 0 {
            out.push_str("В разделе «Почему лагает» сравните пинг до шлюза и сервера. Сервер может ограничивать ответы.\n");
        }
        if s.tags.iter().all(|n| *n == 0) && s.unanswered == 0 {
            out.push_str("Сверьте время с журналами «Вылеты и сбои» и WHEA. Короткий пик нагрузки может пройти между замерами.\n");
        }
    } else if s.slow > 0 {
        out.push_str(
            "Замеры пропущены или датчики отвечали слишком долго. Проверьте сдвиг записи CSV.\n",
        );
    }
    if !s.peaks.is_empty() {
        out.push_str("\nСамые медленные кадры и ближайшие показания\n");
        for (ms, at, index) in s.peaks {
            let time = (at as i64 - r.start as i64) as f64 / 1000.;
            let _ = write!(out, "{ms:.1} мс · кадр {time:+.2} с");
            if let Some(index) = index {
                let row = &archive.samples[index];
                let _ = writeln!(
                    out,
                    " · замер {:+.2} с\n{}",
                    (row.at - r.start) as f64 / 1000.,
                    row.describe()
                );
            } else {
                out.push_str(" · нет подходящего замера\n");
            }
        }
    }
    out.push_str("\nДопуск ±2,5 с. Одна точка может соответствовать нескольким кадрам. Пропуски не считаются превышениями. Сверьте сдвиг запуска и повторите тест. Совпадение по времени не устанавливает причину фриза.");
    Ok(out)
}
