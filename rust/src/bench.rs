//! Numeric history only. Never copy free-form reports, command lines or paths into a support summary.
use crate::{
    api::{Action, Context, Report},
    maintenance::{clock, files},
    settings,
};
use serde::{Deserialize, Serialize};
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
}
impl Sample {
    fn valid(&self) -> bool {
        let s = &self.setup;
        matches!(s.kind.as_str(), "CPU" | "RAM" | "GPU" | "VRAM")
            && (1..=900).contains(&s.seconds)
            && s.workers <= 128
            && s.mib <= 32768
            && s.profile.len() <= 512
            && !s.profile.chars().any(char::is_control)
            && self.at <= 253402300799
    }
    fn line(&self, private: bool) -> String {
        let s = &self.setup;
        let mut line = format!("{} · {} с", s.kind, s.seconds);
        if !private {
            line = format!("{} · {line} · {}", clock::format(self.at), s.profile);
        }
        if s.kind == "CPU" {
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
        serde_json::from_slice(&bytes).map_err(|_| "Повреждена история тестов.")?;
    if rows.len() > LIMIT || !rows.iter().all(Sample::valid) {
        return Err("Проверьте данные истории тестов.".into());
    }
    Ok(rows)
}
fn compare(rows: &[Sample]) -> Report {
    let (last, earlier) = rows
        .split_last()
        .ok_or("Сначала завершите тест CPU, памяти или видеокарты.")?;
    let prev = earlier.iter().rev().find(|r| r.setup == last.setup).ok_or(
        "Повторите последний тест с такой же длительностью, профилем, объёмом и числом потоков.",
    )?;
    let delta = if prev.completed == 0 || last.completed == 0 {
        "Недостаточно полных проходов. Увеличьте длительность.".into()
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
    seconds: u64,
    workers: u64,
    mib: u64,
    completed: u64,
) -> String {
    if ctx.cancelled() || ctx.data.as_os_str().is_empty() {
        return String::new();
    }
    let row = Sample {
        at: clock::now(),
        setup: Setup {
            kind: kind.into(),
            profile: profile.into(),
            seconds,
            workers,
            mib,
        },
        completed,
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
                "X2AIR {} · {} / {}\nЗавершённых тестов в истории · {}\n",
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
