use crate::api::{Context, Report};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
const MAX: u64 = 64 * 1024 * 1024;

pub(super) fn read(input: &str, ctx: &Context) -> Report {
    let path = Path::new(input.trim_matches('"'));
    if !path.is_absolute()
        || input.trim_matches('"').starts_with(['\\', '/']) && cfg!(windows)
        || !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("csv"))
    {
        return Err("Укажите полный путь к локальному CSV PresentMon.".into());
    }
    let meta = path.metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > MAX {
        return Err("Выберите обычный файл до 64 МиБ.".into());
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(MAX + 1)
        .read_to_string(&mut text)
        .map_err(|_| "Не удалось прочитать файл. Используйте UTF-8.")?;
    if text.len() as u64 > MAX {
        return Err("Размер превышает 64 МиБ.".into());
    }
    parse(&text, ctx)
}

// PresentMon writes one frame per line. Quoted commas and doubled quotes may occur in application names.
pub(crate) fn fields(line: &str, sep: char) -> Result<Vec<Cow<'_, str>>, String> {
    if line.len() > 65536 {
        return Err("Слишком длинная строка CSV.".into());
    }
    // Ordinary unquoted captures have millions of cells. Borrow them from the input.
    if !line.contains('"') {
        let row: Vec<_> = line.split(sep).take(257).map(Cow::Borrowed).collect();
        return if row.len() <= 256 {
            Ok(row)
        } else {
            Err("Слишком много столбцов CSV.".into())
        };
    }
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    let mut field = String::new();
    let mut row = Vec::new();
    while let Some(c) = chars.next() {
        if c == '"' {
            if quoted && chars.peek() == Some(&'"') {
                field.push('"');
                chars.next();
            } else {
                quoted = !quoted;
            }
        } else if c == sep && !quoted {
            row.push(Cow::Owned(std::mem::take(&mut field)));
            if row.len() >= 256 {
                return Err("Слишком много столбцов CSV.".into());
            }
        } else {
            field.push(c);
        }
    }
    if quoted {
        return Err("Незакрытые кавычки в CSV.".into());
    }
    row.push(Cow::Owned(field));
    Ok(row)
}

// After splitting the row, a decimal comma can also come from a quoted CSV field.
pub(crate) fn number(cell: &str) -> Option<f64> {
    let value = cell.trim();
    if value.contains(',') {
        value.replace(',', ".").parse().ok()
    } else {
        value.parse().ok()
    }
}

pub(super) fn parse(text: &str, ctx: &Context) -> Report {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    let first = lines.next().ok_or("Пустая таблица.")?;
    let sep = if first.contains(';') { ';' } else { ',' };
    let names = fields(first, sep)?;
    let index = |name: &str| {
        names
            .iter()
            .position(|v| v.trim().eq_ignore_ascii_case(name))
    };
    let duration = index("FrameTime")
        .or_else(|| index("MsBetweenPresents"))
        .ok_or("Нет FrameTime или MsBetweenPresents в миллисекундах.")?;
    let keys = [
        index("Application"),
        index("ProcessID"),
        index("SwapChainAddress"),
    ];
    let mut groups = BTreeMap::<[Cow<'_, str>; 3], Vec<f64>>::new();
    let mut skipped = 0;
    for (i, line) in lines.enumerate() {
        if ctx.cancelled() {
            return Err("Импорт отменён.".into());
        }
        if i >= 1_000_000 {
            return Err("В записи больше миллиона кадров.".into());
        }
        let cells = fields(line, sep)?;
        if cells.len() != names.len() {
            skipped += 1;
            continue;
        }
        let Some(ms) = number(&cells[duration]).filter(|n| (0.001..=60_000.0).contains(n)) else {
            skipped += 1;
            continue;
        };
        // Never truncate stream identity. Shorten only the label for display.
        let key = keys.map(|index| index.map(|i| cells[i].clone()).unwrap_or_default());
        groups.entry(key).or_default().push(ms);
        if groups.len() > 512 {
            return Err("Слишком много потоков. Выберите запись одной игры.".into());
        }
    }
    if groups.is_empty() {
        return Err("Не найдено допустимых значений времени кадра.".into());
    }
    let mut streams = groups.into_iter().collect::<Vec<_>>();
    streams.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
    let mut result = format!(
        "PresentMon · потоков {} · пропущено строк {skipped}\n1% и 0,1% low — FPS по среднему времени самых медленных кадров. Для оценки нужны 100 и 1 000 кадров соответственно.\n",
        streams.len()
    );
    for (i, ([name, pid, chain], mut times)) in streams.into_iter().enumerate() {
        if ctx.cancelled() {
            return Err("Импорт отменён.".into());
        }
        let short = name.rsplit(['\\', '/']).next().unwrap_or("");
        let label = [short, pid.as_ref(), chain.as_ref()]
            .into_iter()
            .map(|s| {
                s.chars()
                    .filter(|c| !c.is_control())
                    .take(256)
                    .collect::<String>()
            })
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let count = times.len();
        let slow = times.iter().filter(|&&v| v > 1000. / 30.).count();
        let graph = peaks(&times);
        // Only the slowest 1% and 0.1% need partitioning. Avoid sorting all frames.
        let maximum = times.iter().copied().fold(0., f64::max);
        if count >= 100 {
            let one = count.div_ceil(100);
            times.select_nth_unstable_by(one - 1, |a, b| b.total_cmp(a));
            if count >= 1000 {
                times[..one]
                    .select_nth_unstable_by(count.div_ceil(1000) - 1, |a, b| b.total_cmp(a));
            }
        }
        let fps = |n: usize| 1000. * n as f64 / times[..n].iter().sum::<f64>();
        let low = |scale| {
            if count >= scale {
                format!("{:.1}", fps(count.div_ceil(scale)))
            } else {
                "—".to_owned()
            }
        };
        let avg = fps(count);
        result.push_str(&format!("\nПоток {}  {label}\n{count} кадров · средний FPS {avg:.1} · 1% low {} · 0,1% low {}\nМаксимум {:.2} мс · дольше 33,3 мс — {slow}\n",i+1,low(100),low(1000),maximum));
        result.push_str(&format!("Пики времени кадра по порядку\n{graph}\n"));
        if count >= 100 && fps(count.div_ceil(100)) < avg * 0.65 {
            result.push_str(
                "Есть просадки. Сравните с нагрузкой CPU/GPU и повторите без фоновых загрузок.\n",
            );
        }
    }
    Ok(result)
}
fn peaks(times: &[f64]) -> String {
    let max = times.iter().copied().fold(0., f64::max);
    times
        .chunks(times.len().div_ceil(64))
        .map(|chunk| {
            let v = chunk.iter().copied().fold(0., f64::max);
            ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'][(v / max * 7.).round() as usize]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::tests::context;
    use super::*;
    #[test]
    fn streams_are_separate() {
        let text = "\u{feff}Application,SwapChainAddress,FrameTime\n\"one, two.exe\",1,16\n\"one, two.exe\",2,25\nother,0,NaN\n";
        let result = parse(text, &context()).unwrap();
        assert!(
            result.contains("потоков 2")
                && result.contains("FPS 62.5")
                && result.contains("FPS 40.0")
                && result.contains("пропущено строк 1")
        );
        assert!(
            parse("MsBetweenPresents;Application\n16,0;game", &context())
                .unwrap()
                .contains("FPS 62.5")
        );
    }
    #[test]
    fn quoted_decimal_commas_do_not_drop_frames_or_merge_columns() {
        let csv = "Application,FrameTime\ngame.exe,\"16,5\"\ngame.exe,23.5\ngame.exe,10,5";
        let s = parse(csv, &context()).unwrap();
        assert!(s.contains("2 кадров · средний FPS 50.0"));
        assert!(s.contains("пропущено строк 1"));
    }
    #[test]
    fn slowest_frames_are_time_weighted() {
        let text = format!("FrameTime\n{}{}120\n", "10\n".repeat(990), "20\n".repeat(9));
        let s = parse(&text, &context()).unwrap();
        assert!(s.contains("FPS 98.0") && s.contains("1% low 33.3") && s.contains("0,1% low 8.3"));
        assert!(s.contains('█'));
    }
    #[test]
    fn all_streams_get_a_plot_and_keep_full_identity() {
        let prefix = "x".repeat(300);
        let mut csv = String::from("Application,FrameTime\n");
        for i in 0..10 {
            csv.push_str(&format!("{prefix}\\game{i}.exe,10\n"));
        }
        let result = parse(&csv, &context()).unwrap();
        assert_eq!(result.matches("Пики времени").count(), 10);
        assert!(result.contains("game9.exe") && !result.contains(&prefix));
    }
    #[test]
    fn rejects_bad_csv() {
        for data in ["", "Wrong\n1", "FrameTime\n0\nNaN\n-inf", "FrameTime\n\"10"] {
            assert!(parse(data, &context()).is_err());
        }
    }
}
