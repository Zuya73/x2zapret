//! Stress-test policy, live mismatch telemetry and bounded local failure history.
//! A verification mismatch is recoverable only when explicitly selected. Device,
//! thermal, cancellation and OS errors always unwind the operation.
use crate::{
    api::{Context, Report},
    maintenance::{clock, files},
    settings,
};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Instant;
mod config;
pub use config::Sequence;

pub const CPU: [&str; 5] = ["Постоянная", "Переменная", "По потокам", "Кэш", "Матрицы"];
pub const RAM: [&str; 4] = ["Быстрый", "Баланс", "Экстрим", "Выдержка"];
#[derive(Clone)]
pub struct Options {
    pub cpu: usize,
    pub ram: usize,
    pub custom: Option<Sequence>,
    pub stop: bool,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            cpu: 0,
            ram: 0,
            custom: None,
            stop: true,
        }
    }
}
impl Options {
    pub fn label(&self, key: &str) -> String {
        match key {
            "cpu" => CPU.get(self.cpu).copied().unwrap_or("CPU").into(),
            "ram" | "ddr3" | "ddr4" | "ddr5" => {
                if let Some(seq) = &self.custom {
                    seq.description()
                } else {
                    RAM.get(self.ram).copied().unwrap_or("RAM").into()
                }
            }
            "gpu" => "GPU · вычисления".into(),
            "3d" => "GPU · 3D".into(),
            "combined" => "CPU + GPU".into(),
            _ => key.to_uppercase(),
        }
    }
}

const CAP: usize = 1000;
const DETAILS: usize = 32;
#[derive(Default)]
struct Details {
    first: Vec<String>,
    latest: Option<String>,
}
struct Log {
    start: Instant,
    limit: usize,
    count: AtomicUsize,
    lines: Mutex<Details>,
}
#[derive(Clone)]
pub(crate) struct Errors(Arc<Log>);
impl Errors {
    pub(crate) fn new(stop: bool) -> Self {
        Self(Arc::new(Log {
            start: Instant::now(),
            limit: if stop { 1 } else { CAP },
            count: AtomicUsize::new(0),
            lines: Mutex::default(),
        }))
    }
    pub(crate) fn count(&self) -> usize {
        self.0.count.load(Ordering::Acquire)
    }
    pub(crate) fn stopped(&self) -> bool {
        self.count() >= self.0.limit
    }
    pub(crate) fn mismatch(&self, detail: String) -> Result<(), String> {
        let mut lines = self
            .0
            .lines
            .lock()
            .map_err(|_| "Недоступен журнал ошибок.")?;
        let n = self.count();
        if n < self.0.limit {
            let line = format!(
                "#{} · +{:.3} с · {}",
                n + 1,
                self.0.start.elapsed().as_secs_f64(),
                detail.chars().take(400).collect::<String>()
            );
            if n < DETAILS {
                lines.first.push(line.clone());
            }
            // The on-screen counter must not freeze on the final retained row.
            lines.latest = Some(line);
            self.0.count.store(n + 1, Ordering::Release);
        }
        if self.stopped() {
            return Err(if self.0.limit == 1 {
                "Остановлено при первом несовпадении."
            } else {
                "Достигнут предел 1000 ошибок."
            }
            .into());
        }
        Ok(())
    }
    pub(crate) fn snapshot(&self) -> (usize, Option<String>) {
        // If a worker is writing, keep the count visible without blocking the UI.
        let lines = self.0.lines.try_lock().ok();
        (self.count(), lines.and_then(|rows| rows.latest.clone()))
    }
    #[cfg(test)]
    pub(crate) fn latest(&self) -> Option<String> {
        self.snapshot().1
    }
    fn finish(&self, ctx: &Context, heading: &str, result: Report) -> Report {
        let n = self.count();
        if n == 0 {
            return result.map(|s| format!("Ошибок проверки · 0\n{s}"));
        }
        let mut rows = self
            .0
            .lines
            .lock()
            .map_err(|_| "Недоступен журнал ошибок.")?
            .first
            .join("\n");
        if n > DETAILS {
            rows += &format!("\nПоказаны первые {DETAILS} из {n} ошибок.")
        }
        let entry = format!(
            "{} · {heading} · ошибок {n}\n{rows}",
            clock::format(clock::now())
        );
        let mut report = format!(
            "Проверка не пройдена. Ошибок · {n}\n{}\n{rows}",
            result.unwrap_or_else(|e| e)
        );
        if !ctx.data.as_os_str().is_empty() && append(ctx, entry).is_err() {
            report.push_str("\nНе удалось сохранить локальный журнал ошибок.");
        }
        Err(report)
    }
}
const JOURNAL: &str = "stress-errors-v1.json";
fn read(ctx: &Context) -> Result<Vec<String>, String> {
    let Some(data) = files::read(&ctx.data.join(JOURNAL))? else {
        return Ok(vec![]);
    };
    let entries: Vec<String> =
        serde_json::from_str(files::text(&data)?).map_err(|_| "Повреждён журнал ошибок.")?;
    if entries.len() > 20 || entries.iter().any(|e| e.len() > 65536) {
        return Err("Некорректный размер журнала.".into());
    }
    Ok(entries)
}
fn append(ctx: &Context, entry: String) -> Result<(), String> {
    let mut entries = read(ctx)?;
    if entries.len() == 20 {
        entries.remove(0);
    }
    entries.push(entry);
    settings::save(
        &ctx.data.join(JOURNAL),
        &serde_json::to_vec(&entries).map_err(settings::err)?,
    )
}
pub(crate) fn history(ctx: &Context) -> Report {
    let mut entries = read(ctx)?;
    entries.reverse();
    if entries.is_empty() {
        return Ok(
            "Нет записей о несовпадениях. Здесь сохраняются только ошибки сверки данных.".into(),
        );
    }
    Ok(entries.join("\n\n"))
}
pub(crate) fn run(id: &str, key: &str, input: &str, ctx: &Context, options: &Options) -> Report {
    let errors = Errors::new(options.stop);
    let result = match id {
        "loadtest" => crate::loadtest::run_with(id, key, input, ctx, options, &errors),
        "gpu-test" => crate::gpu::run_with_errors(id, key, input, ctx, &errors),
        _ => return Err("Неизвестная проверка".into()),
    };
    if key == "3d" {
        return result;
    }
    errors.finish(
        ctx,
        &format!("{} · {}", key.to_uppercase(), options.label(key)),
        result,
    )
}
#[cfg(test)]
mod tests;
