use super::*;
use std::fmt::Write;

const NAME: &str = "timeline-v1.json";
const EMPTY: &str = "Сначала запустите запись и дождитесь первых показаний.";
const GRAPH_KEY: &str =
    "На графиках «·» означает отсутствие данных за интервал, «×» — частичный пропуск.";

fn value(v: Option<f64>) -> String {
    v.map(|n| format!("{n:.1}")).unwrap_or_else(|| "—".into())
}

fn graph(iter: impl Iterator<Item = Option<f64>>, peak: f64) -> String {
    let points = iter.collect::<Vec<_>>();
    points
        .chunks(points.len().div_ceil(48).max(1))
        .map(|chunk| {
            let Some(x) = chunk.iter().copied().flatten().reduce(f64::max) else {
                return '·';
            };
            if chunk.iter().any(Option::is_none) {
                return '×';
            }
            ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█']
                [(x / peak.max(0.01) * 7.).round().clamp(0., 7.) as usize]
        })
        .collect()
}

impl Sample {
    pub(super) fn describe(&self) -> String {
        let [cpu, gpu, ram, t_cpu, t_gpu, f_cpu, f_gpu, disk, net, ping] = self.values.map(value);
        let ping = if self.timeout {
            "без ответа".into()
        } else {
            format!("{ping} мс")
        };
        format!(
            "CPU {cpu}% / {t_cpu}°C / {f_cpu} МГц · GPU {gpu}% / {t_gpu}°C / {f_gpu} МГц · ОЗУ {ram}% · диск {disk} мс · сеть {net} Мбит/с · пинг {ping}"
        )
    }
}

impl Summary {
    fn unanswered(&self) -> String {
        // A timeout is a measurement even if no reply contributed to the mean.
        if self.missed == 0 && self.mean[9].is_none() {
            "нет замеров пинга".into()
        } else {
            self.missed.to_string()
        }
    }
}

impl Archive {
    pub(super) fn open(ctx: &Context) -> Result<Self, String> {
        let Some(data) = files::read(&ctx.data.join(NAME))? else {
            return Ok(Self::default());
        };
        let bad = "Повреждена история регистратора. Сохраните копию timeline-v1.json и переместите файл из папки данных.";
        if data.len() > 512 * 1024 {
            return Err(bad.into());
        }
        let a: Self = serde_json::from_str(files::text(&data)?).map_err(|_| bad)?;
        let valid = |v: &Values| v.iter().flatten().all(|n| (0.0..=1e9).contains(n));
        if a.samples.is_empty()
            || a.runs.len() > MAX_RUNS
            || a.samples.len() > 200
            || a.runs.iter().any(|r| {
                r.start > r.end
                    || r.end > 253_402_300_799_999
                    || r.count == 0
                    || r.count > 200
                    || r.missed > r.count
                    || !valid(&r.mean)
                    || !valid(&r.peak)
            })
            || a.samples.iter().any(|s| !valid(&s.values))
            || !a.samples.iter().map(|s| s.at).is_sorted()
            || !a.runs.back().is_some_and(|r| {
                r.count == a.samples.len()
                    && a.samples[0].at >= r.start
                    && a.samples.back().unwrap().at == r.end
                    && r.end - a.samples[0].at <= WINDOW_MS
            })
        {
            return Err(bad.into());
        }
        Ok(a)
    }

    #[cfg(any(windows, test))]
    pub(super) fn save(&self, ctx: &Context) -> Result<(), String> {
        let data = serde_json::to_vec(self).map_err(|e| e.to_string())?;
        files::write(&ctx.data.join(NAME), &data, true)
    }

    // One summary per recording, including when a checkpoint was interrupted.
    #[cfg(any(windows, test))]
    pub(super) fn push(&mut self, start: u64, row: Sample) -> Result<(), String> {
        if row.at < start
            || self
                .runs
                .back()
                .is_some_and(|r| r.start == start && row.at <= r.end)
        {
            return Err("Изменились системные часы. Перезапустите запись.".into());
        }
        let end = row.at;
        if self.runs.back().is_some_and(|r| r.start == start) {
            self.runs.pop_back();
        } else {
            self.samples.clear();
            self.runs
                .retain(|r| r.end <= start && start - r.end <= 30 * DAY_MS);
            if self.runs.len() >= MAX_RUNS {
                self.runs.pop_front();
            }
        }
        self.samples.push_back(row);
        while self.samples.len() > 200 || end - self.samples[0].at > WINDOW_MS {
            self.samples.pop_front();
        }
        let mut r = Summary {
            start,
            end,
            count: self.samples.len(),
            missed: self.samples.iter().filter(|s| s.timeout).count(),
            ..Default::default()
        };
        for i in 0..LABELS.len() {
            let values = self.samples.iter().filter_map(|s| s.values[i]);
            r.peak[i] = values.clone().reduce(f64::max);
            let count = values.clone().count();
            if count != 0 {
                r.mean[i] = Some(values.sum::<f64>() / count as f64);
            }
        }
        self.runs.push_back(r);
        Ok(())
    }

    pub(super) fn latest(&self) -> Report {
        let r = self.runs.back().ok_or(EMPTY)?;
        let mut out = format!(
            "Последний замер · {}\nТочек · {} · от +{:.1} до +{:.1} с от старта записи\nСреднее / пик · графики имеют отдельный масштаб.\n{GRAPH_KEY}\n",
            stamp(r.end),
            r.count,
            (self.samples[0].at - r.start) as f64 / 1000.,
            (r.end - r.start) as f64 / 1000.
        );
        for (i, label) in LABELS.iter().enumerate() {
            if let Some(peak) = r.peak[i] {
                let _ = writeln!(
                    out,
                    "{label} · {} / {peak:.1}\n{}",
                    value(r.mean[i]),
                    graph(self.samples.iter().map(|s| s.values[i]), peak)
                );
            } else {
                let _ = writeln!(out, "{label} · нет данных");
            }
        }
        let _ = writeln!(
            out,
            "Запросов без ответа · {}\n\nШкала по времени от старта записи",
            r.unanswered()
        );
        for s in &self.samples {
            let _ = writeln!(
                out,
                "+{:.1} с · {}",
                (s.at - r.start) as f64 / 1000.,
                s.describe()
            );
        }
        Ok(out)
    }

    pub(super) fn history(&self, now: u64, days: u64) -> Report {
        let runs: Vec<_> = self
            .runs
            .iter()
            .filter(|r| r.end <= now && now - r.end <= days * DAY_MS)
            .collect();
        if runs.is_empty() {
            return Err("Нет записей за этот период.".into());
        }
        let mut out = format!(
            "Последние {days} дн. · записей {}\nСредние за последние пять минут каждой записи по порядку. Масштаб для каждого ряда свой.\n{GRAPH_KEY}\n",
            runs.len()
        );
        for (i, label) in LABELS.iter().enumerate() {
            if let Some(max) = runs.iter().filter_map(|r| r.mean[i]).reduce(f64::max) {
                let _ = writeln!(
                    out,
                    "{label} · максимум средних {max:.1}\n{}",
                    graph(runs.iter().map(|r| r.mean[i]), max)
                );
            }
        }
        for r in runs.iter().rev() {
            let _ = writeln!(out, "\n{} · точек {}", stamp(r.end), r.count);
            for (i, label) in LABELS.iter().enumerate() {
                if let Some(mean) = r.mean[i] {
                    let _ = writeln!(out, "{label} · {mean:.1}");
                }
            }
            let _ = writeln!(out, "Запросов без ответа · {}", r.unanswered());
        }
        Ok(out)
    }
    pub(super) fn compare(&self) -> Report {
        let mut runs = self.runs.iter().rev();
        let b = runs.next().ok_or(EMPTY)?;
        let a = runs.next().ok_or("Для сравнения нужна ещё одна запись.")?;
        let mut out = format!(
            "До · {} · точек {}\nПосле · {} · точек {}\nСреднее за последние 5 минут каждой записи. Сравнивайте одинаковые нагрузки и сервер.\n",
            stamp(a.end),
            a.count,
            stamp(b.end),
            b.count
        );
        for (i, label) in LABELS.iter().enumerate() {
            let (x, y) = (a.mean[i], b.mean[i]);
            let delta = match (x, y) {
                (Some(x), Some(y)) => format!("{:+.1}", y - x),
                _ => "нет пары".into(),
            };
            let _ = writeln!(out, "{label} · {} → {} ({delta})", value(x), value(y));
        }
        let _ = write!(out, "Без ответа · {} → {}", a.unanswered(), b.unanswered());
        Ok(out)
    }
}

// Allowlist for support export. Neither timestamps nor free text are returned.
pub fn summary(ctx: &Context) -> Report {
    let archive = Archive::open(ctx)?;
    let Some(r) = archive.runs.back() else {
        return Ok("Записей нет.".into());
    };
    let mut out = format!("Регистратор · точек {} · пики", r.count);
    for i in [0, 1, 2, 7, 9] {
        let _ = write!(out, " · {} {}", LABELS[i], value(r.peak[i]));
    }
    Ok(out)
}
