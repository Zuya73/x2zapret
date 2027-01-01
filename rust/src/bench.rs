//! Numeric history only. Never copy free-form reports, command lines or paths into a support summary.
use crate::{
    api::{Action, Context, Report},
    maintenance::{clock, files},
    settings,
};
use serde::{Deserialize, Serialize};
use std::time::Duration;
const LIMIT: usize = 120;
const FILE: &str = "bench-v1.json";
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
struct Setup {
    kind: String,
    profile: String,
    seconds: u64,
    workers: u64,
    mib: u64,
}
#[derive(Serialize, Deserialize, Clone)]
struct Sample {
    at: u64,
    setup: Setup,
    completed: u64,
    // Older CFG samples only recorded the budget. Their stop condition is unknown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cfg_end: Option<CfgEnd>,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
enum CfgEnd {
    Timer,
    Cycles { elapsed_us: u64 },
}

pub(crate) struct Interval {
    seconds: u64,
    cfg_end: Option<CfgEnd>,
}
impl From<u64> for Interval {
    fn from(seconds: u64) -> Self {
        Self {
            seconds,
            cfg_end: None,
        }
    }
}
impl Interval {
    pub(crate) fn cfg(seconds: u64, reached_cycles: bool, elapsed: Duration) -> Self {
        let end = if reached_cycles {
            CfgEnd::Cycles {
                elapsed_us: elapsed.as_micros().max(1) as u64,
            }
        } else {
            CfgEnd::Timer
        };
        Self {
            seconds,
            cfg_end: Some(end),
        }
    }
}
impl Sample {
    fn is_cfg(&self) -> bool {
        self.setup.kind == "RAM" && self.setup.profile.contains(" · CFG ")
    }
    fn comparable(&self, other: &Self) -> bool {
        self.setup == other.setup
            && match (self.cfg_end, other.cfg_end) {
                (None, None) => !self.is_cfg(),
                (Some(CfgEnd::Timer), Some(CfgEnd::Timer)) => true,
                (Some(CfgEnd::Cycles { .. }), Some(CfgEnd::Cycles { .. })) => {
                    self.completed == other.completed
                }
                _ => false,
            }
    }
    fn valid(&self) -> bool {
        let s = &self.setup;
        matches!(s.kind.as_str(), "CPU" | "RAM" | "GPU" | "VRAM")
            && (1..=900).contains(&s.seconds)
            && s.workers <= 128
            && s.mib <= 32768
            && s.profile.len() <= 512
            && !s.profile.chars().any(char::is_control)
            && self.at <= 253402300799
            && (self.cfg_end.is_none() || self.is_cfg())
            && !matches!(self.cfg_end, Some(CfgEnd::Cycles { elapsed_us: 0 }))
    }
    fn line(&self, private: bool) -> String {
        let s = &self.setup;
        let mut line = match self.cfg_end {
            Some(CfgEnd::Cycles { elapsed_us }) if elapsed_us >= 1_000_000 => format!(
                "RAM · по циклам за {:.3} с · лимит {} с",
                elapsed_us as f64 / 1_000_000.,
                s.seconds
            ),
            Some(CfgEnd::Cycles { elapsed_us }) => format!(
                "RAM · по циклам за {:.3} мс · лимит {} с",
                elapsed_us as f64 / 1000.,
                s.seconds
            ),
            None if self.is_cfg() => {
                format!("RAM · лимит {} с · точное время неизвестно", s.seconds)
            }
            _ => format!("{} · {} с", s.kind, s.seconds),
        };
        if !private {
            line = format!("{} · {line} · {}", clock::format(self.at), s.profile);
        }
        if matches!(s.kind.as_str(), "CPU" | "RAM") {
            line += &format!(" · потоков {}", s.workers);
        }
        if s.mib > 0 {
            line += &format!(" · {} МиБ", s.mib);
        }
        let unit = if s.kind == "GPU" && s.profile.starts_with("3D ") {
            "кадров"
        } else if s.kind == "CPU" {
            match s.profile.as_str() {
                "CPU · кэш и ОЗУ" => "блоков",
                "CPU · матрицы FP64" => "матриц",
                _ => "наборов",
            }
        } else {
            "проходов"
        };
        format!("{line} · {unit} {}", self.completed)
    }
}
fn read(ctx: &Context) -> Result<Vec<Sample>, String> {
    let Some(bytes) = files::read(&ctx.data.join(FILE))? else {
        return Ok(Vec::new());
    };
    let rows: Vec<Sample> =
        serde_json::from_str(files::text(&bytes)?).map_err(|_| "Повреждена история тестов.")?;
    if rows.len() > LIMIT || !rows.iter().all(Sample::valid) {
        return Err("Проверьте данные истории тестов.".into());
    }
    Ok(rows)
}
fn compare(rows: &[Sample]) -> Report {
    let (last, earlier) = rows
        .split_last()
        .ok_or("Сначала завершите тест CPU, памяти или видеокарты.")?;
    if last.is_cfg() && last.cfg_end.is_none() {
        return Err(
            "В старом замере CFG нет фактического времени. Выполните два новых замера.".into(),
        );
    }
    let prev = earlier.iter().rev().find(|r| r.comparable(last)).ok_or(if last.is_cfg() {
        "Повторите CFG с теми же параметрами. Оба теста должны завершиться одинаково, по таймеру или по циклам."
    } else {
        "Повторите последний тест с такой же длительностью, профилем, объёмом и числом потоков."
    })?;
    let delta = if prev.completed == 0 || last.completed == 0 {
        "Недостаточно полных проходов. Увеличьте длительность.".into()
    } else if let (
        Some(CfgEnd::Cycles { elapsed_us: before }),
        Some(CfgEnd::Cycles { elapsed_us: after }),
    ) = (prev.cfg_end, last.cfg_end)
    {
        format!(
            "Изменение времени на то же число проходов · {:+.1}% (меньше — быстрее)",
            (after as f64 / before as f64 - 1.) * 100.
        )
    } else {
        format!(
            "Изменение объёма выполненной работы за тот же интервал · {:+.1}%",
            (last.completed as f64 / prev.completed as f64 - 1.) * 100.
        )
    };
    Ok(format!(
        "До   {}\nПосле   {}\n{delta}\nПроверьте, что оборудование, режим питания и фоновые программы совпадают. Для коротких тестов разброс может быть большим.",
        prev.line(false),
        last.line(false)
    ))
}
pub(crate) fn record(
    ctx: &Context,
    kind: &str,
    profile: &str,
    interval: impl Into<Interval>,
    workers: u64,
    mib: u64,
    completed: u64,
) -> String {
    if ctx.cancelled() || ctx.data.as_os_str().is_empty() {
        return String::new();
    }
    let interval = interval.into();
    let row = Sample {
        at: clock::now(),
        setup: Setup {
            kind: kind.into(),
            profile: profile.into(),
            seconds: interval.seconds,
            workers,
            mib,
        },
        completed,
        cfg_end: interval.cfg_end,
    };
    let append = || -> Report {
        if !row.valid() {
            return Err("Недопустимые параметры.".into());
        }
        let mut rows = read(ctx)?;
        if rows.len() == LIMIT {
            rows.remove(0);
        }
        rows.push(row);
        let bytes = serde_json::to_vec(&rows).map_err(settings::err)?;
        settings::save(&ctx.data.join(FILE), &bytes)?;
        Ok(if compare(&rows).is_ok() {
            "Есть сопоставимый замер. Откройте «Сравнение тестов»."
        } else {
            "Результат сохранён в разделе «Сравнение тестов»."
        }
        .into())
    };
    format!(
        "\n{}",
        append().unwrap_or_else(|e| format!("Не удалось сохранить историю. {e}"))
    )
}
pub fn actions(_: &str) -> Vec<Action> {
    vec![
        ("compare", "До и после", false),
        ("history", "История тестов", false),
        ("summary", "Для поддержки", false),
        ("cpu", "Сравнить CPU", false),
        ("ram", "Сравнить RAM", false),
        ("gpu", "Сравнить GPU", false),
        ("vram", "Сравнить VRAM", false),
        ("errors", "Ошибки тестов", false),
    ]
}
pub fn hint(_: &str) -> &'static str {
    "Последние 120 замеров на этом ПК. «Для поддержки» покажет сводку без путей, имён и адресов. Перед сохранением проверьте текст."
}
pub fn run(_: &str, action: &str, _: &str, ctx: &Context) -> Report {
    if action == "errors" {
        return crate::stress::history(ctx);
    }
    let mut rows = read(ctx)?;
    match action {
        "history" if rows.is_empty() => {
            Ok("История пока пуста. Запустите нагрузочный тест.".into())
        }
        "history" => Ok(rows
            .iter()
            .rev()
            .map(|r| r.line(false))
            .collect::<Vec<_>>()
            .join("\n")),
        "summary" => {
            let mut out = format!(
                "x2zapret {} · {} / {}\nЗавершённых тестов в истории · {}\n",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                rows.len()
            );
            for kind in ["CPU", "RAM", "GPU", "VRAM"] {
                if let Some(s) = rows.iter().rev().find(|s| s.setup.kind == kind) {
                    out += &format!("{}\n", s.line(true));
                }
            }
            out += &crate::timeline::summary(ctx)
                .unwrap_or_else(|_| "Нет сводки регистратора.".into());
            Ok(out)
        }
        "compare" => compare(&rows),
        "cpu" | "ram" | "gpu" | "vram" => {
            rows.retain(|r| r.setup.kind.eq_ignore_ascii_case(action));
            compare(&rows)
        }
        _ => Err("Неизвестный отчёт".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn benchmark_bom_history_keeps_the_previous_sample() {
        let ctx = Context {
            data: std::env::temp_dir().join(files::nonce()),
            bundle: Default::default(),
            confirmed: false,
            cancel: Default::default(),
        };
        let row = r#"[{"at":1,"setup":{"kind":"CPU","profile":"cpu","seconds":10,"workers":1,"mib":0},"completed":20}]"#;
        settings::save(&ctx.data.join(FILE), format!("\u{feff}{row}").as_bytes()).unwrap();
        let status = record(&ctx, "CPU", "cpu", 10, 1, 0, 21);
        assert!(status.contains("сопоставимый"), "{status}");
        assert!(run("bench", "cpu", "", &ctx).unwrap().contains("+5.0%"));
        std::fs::remove_dir_all(ctx.data).unwrap();
    }

    #[test]
    fn ram_history_shows_the_worker_count_used_for_matching() {
        let mut sample = Sample {
            at: 1,
            setup: Setup {
                kind: "RAM".into(),
                profile: "DDR4 · Баланс".into(),
                seconds: 10,
                workers: 1,
                mib: 128,
            },
            completed: 3,
            cfg_end: None,
        };
        let first = sample.clone();
        sample.setup.workers = 2;
        assert!(!first.comparable(&sample));
        for private in [false, true] {
            assert!(first.line(private).contains("потоков 1"));
            assert!(sample.line(private).contains("потоков 2"));
        }
    }

    #[test]
    fn cfg_compares_fixed_work_by_elapsed_time_and_timed_work_by_passes() {
        let c = Context {
            data: std::env::temp_dir().join(files::nonce()),
            bundle: Default::default(),
            confirmed: true,
            cancel: Default::default(),
        };
        let profile = "DDR4 · CFG 1234567890abcdef";
        // A v1 row has no way to distinguish an expired timer from a cycle limit.
        let old = r#"[{"at":1,"setup":{"kind":"RAM","profile":"DDR4 · CFG 1234567890abcdef","seconds":60,"workers":1,"mib":16},"completed":2}]"#;
        std::fs::create_dir(&c.data).unwrap();
        std::fs::write(c.data.join(FILE), old).unwrap();
        let compare_ram = || run("bench", "ram", "", &c);
        assert!(compare_ram().unwrap_err().contains("старом замере"));
        let add = |cycles, ms, passes| {
            let interval = Interval::cfg(60, cycles, Duration::from_millis(ms));
            record(&c, "RAM", profile, interval, 1, 16, passes)
        };
        assert!(add(true, 4000, 2).contains("сохранён"));
        assert!(compare_ram().is_err());
        add(false, 60000, 1);
        assert!(compare_ram().is_err());
        add(true, 2000, 2);
        let delta = compare_ram().unwrap();
        assert!(delta.contains("-50.0%") && delta.contains("2.000 с"));
        assert!(!delta.contains("за тот же интервал"));
        add(true, 14, 3);
        assert!(compare_ram().is_err());
        add(false, 60000, 2);
        let delta = compare_ram().unwrap();
        assert!(delta.contains("+100.0%") && delta.contains("за тот же интервал"));
        let history = run("bench", "history", "", &c).unwrap();
        assert!(history.contains("14.000 мс"));
        assert!(history.contains("лимит 60 с · точное время неизвестно"));
        assert_eq!(read(&c).unwrap().len(), 6);
        std::fs::remove_dir_all(c.data).unwrap();
    }

    #[test]
    fn pairs_only_matching_parameters_and_drops_personal_text() {
        let data = std::env::temp_dir().join(files::nonce());
        let c = Context {
            data,
            bundle: Default::default(),
            confirmed: true,
            cancel: Default::default(),
        };
        let add = |size, n| record(&c, "GPU", "Private Name 10.1.1.1", 10, 1, size, n);
        assert!(add(32, 10).contains("сохранён"));
        add(64, 20);
        assert!(run("bench", "compare", "", &c).is_err());
        add(32, 11);
        assert!(run("bench", "gpu", "", &c).unwrap().contains("+10.0%"));
        let text = run("bench", "summary", "", &c).unwrap();
        assert!(!text.contains("Private") && !text.contains("10.1.1.1") && text.contains("GPU"));
        c.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        add(32, 12);
        assert_eq!(read(&c).unwrap().len(), 3);
        std::fs::remove_dir_all(c.data).unwrap();
    }
}
