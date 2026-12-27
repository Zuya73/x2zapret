//! Explicit, bounded CPU and RAM checks. No external executables, network or drivers.
mod cpu;
mod ram;

use crate::api::{Action, Context, Report};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const DEFAULT_SECONDS: u64 = 10;
const MAX_SECONDS: u64 = 60;
const CAUTION: &str = "Нагрузка увеличивает нагрев и расход энергии. Сохраните документы. Температура здесь не контролируется, автоматической остановки по нагреву нет. При перегреве остановите проверку.";
type Checked<T> = Result<T, String>;

pub fn actions(id: &str) -> Vec<Action> {
    if id != "loadtest" {
        return Vec::new();
    }
    vec![
        ("info", "Ограничения", false),
        ("cpu", "Проверить CPU", true),
        ("ram", "Проверить RAM", true),
    ]
}

pub fn hint(id: &str) -> &'static str {
    if id != "loadtest" {
        return "";
    }
    "Введите секунды (1–60) или секунды|лимит. CPU 10|2 — два потока, RAM 10|128 — 128 МиБ. Без ввода — 10 с. Следите за нагревом, термозащиты в тесте нет."
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Options {
    seconds: u64,
    limit: Option<usize>,
}
fn parse(input: &str) -> Checked<Options> {
    if input.len() > 48 || input.chars().any(char::is_control) {
        return Err("Некорректное поле ввода.".into());
    }
    let s = input.trim();
    if s.is_empty() {
        return Ok(Options {
            seconds: DEFAULT_SECONDS,
            limit: None,
        });
    }
    let (time, amount) = match s.split_once('|') {
        Some((t, n)) => (t.trim(), Some(n.trim())),
        None => (s, None),
    };
    let number = |text: &str| {
        if text.is_empty() || !text.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        text.parse::<usize>().ok()
    };
    let seconds = number(time)
        .filter(|n| (1..=MAX_SECONDS as usize).contains(n))
        .ok_or("Укажите длительность от 1 до 60 секунд.")? as u64;
    let limit = amount
        .map(|n| {
            number(n)
                .filter(|n| *n > 0)
                .ok_or("Укажите положительный целый лимит после |.")
        })
        .transpose()?;
    Ok(Options { seconds, limit })
}

fn check(ctx: &Context) -> Checked<()> {
    if ctx.cancelled() {
        Err("Проверка остановлена пользователем. Результат неполный.".into())
    } else {
        Ok(())
    }
}

struct Status {
    label: String,
    start: Instant,
    duration: Duration,
    phase: &'static str,
    pass: usize,
}
static ACTIVE: Mutex<Option<Status>> = Mutex::new(None);

pub fn progress() -> Option<String> {
    let guard = ACTIVE.try_lock().ok()?;
    let status = guard.as_ref()?;
    let elapsed = status.start.elapsed().min(status.duration);
    let pct = elapsed.as_millis() * 100 / status.duration.as_millis();
    let phase = if status.pass > 0 {
        format!(" · проход {} · {}", status.pass, status.phase)
    } else {
        String::new()
    };
    Some(format!(
        "{}{} · {} из {} с · {}% времени",
        status.label,
        phase,
        elapsed.as_secs(),
        status.duration.as_secs(),
        pct
    ))
}

// Holding a reservation rather than a mutex across the test keeps UI reads non-blocking.
struct Session {
    start: Instant,
    deadline: Instant,
}
impl Session {
    fn new(label: String, seconds: u64) -> Checked<Self> {
        let mut current = ACTIVE
            .lock()
            .map_err(|_| "Состояние проверки недоступно.")?;
        if current.is_some() {
            return Err("Дождитесь завершения активной проверки.".into());
        }
        let start = Instant::now();
        let duration = Duration::from_secs(seconds);
        *current = Some(Status {
            label,
            start,
            duration,
            phase: "",
            pass: 0,
        });
        Ok(Self {
            start,
            deadline: start + duration,
        })
    }
    fn phase(&self, pass: usize, phase: &'static str) {
        if let Ok(mut guard) = ACTIVE.lock()
            && let Some(s) = guard.as_mut()
        {
            s.pass = pass;
            s.phase = phase;
        }
    }
    fn expired(&self) -> bool {
        Instant::now() >= self.deadline
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if let Ok(mut guard) = ACTIVE.lock() {
            *guard = None;
        }
    }
}

fn info() -> String {
    let (default, maximum) = cpu::limits(cpu::available());
    let memory = ram::memory().map(|m| m.summary()).unwrap_or_else(|e| e);
    format!(
        "Длительность 1–60 с, по умолчанию 10 с.\nCPU · по умолчанию {default} потоков, доступно до {maximum}. При нескольких логических процессорах один оставляется системе.\nRAM · 16–1024 МиБ, по умолчанию до 128 МиБ. Используется не более четверти доступной памяти. {memory}\n{CAUTION}\nКороткая проверка выявляет лишь воспроизведённые расхождения. Она не доказывает исправность оборудования."
    )
}

pub fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    let (_, _, change) = actions(id)
        .into_iter()
        .find(|a| a.0 == action)
        .ok_or("Неизвестная проверка.")?;
    check(ctx)?;
    if change && !ctx.confirmed {
        return Err("Сначала подтвердите запуск нагрузки.".into());
    }
    if action == "info" {
        return Ok(info());
    }
    let options = parse(input)?;
    match action {
        "cpu" => {
            let count = cpu::count(options.limit, cpu::available())?;
            let session = Session::new(format!("CPU · потоков {count}"), options.seconds)?;
            cpu::run(count, &session, ctx)
        }
        "ram" => {
            ram::validate(options.limit)?;
            let memory = ram::memory()?;
            let mib = memory.choose(options.limit)?;
            let session = Session::new(format!("RAM · {mib} МиБ"), options.seconds)?;
            ram::run(mib, memory, &session, ctx)
        }
        _ => Err("Неизвестная проверка.".into()),
    }
}

// CI uses fixed test vectors, not a time-driven workload. This does not require confirmation.
pub fn smoke(ctx: &Context) -> Report {
    check(ctx)?;
    let session = Session::new("Контрольные данные".into(), 1)?;
    cpu::smoke(ctx, &session)?;
    ram::smoke(ctx, &session)?;
    check(ctx)?;
    Ok("CPU · контрольные суммы проверены. RAM · шаблоны проверены на 64 КиБ. Это самопроверка алгоритмов, без длительной нагрузки.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn context() -> Context {
        Context {
            bundle: Default::default(),
            data: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        }
    }
    #[test]
    fn bounded_decimal_options() {
        assert_eq!(
            parse(" ").unwrap(),
            Options {
                seconds: 10,
                limit: None
            }
        );
        assert_eq!(
            parse("60 | 1024").unwrap(),
            Options {
                seconds: 60,
                limit: Some(1024)
            }
        );
        assert_eq!(parse("1").unwrap().seconds, 1);
        for bad in [
            "0",
            "61",
            "1|0",
            "1|",
            "|2",
            "-1|1",
            "1|+1",
            "1|2|3",
            "1\n",
            "3.5",
            "9999999999999999999999",
        ] {
            assert!(parse(bad).is_err());
        }
    }

    #[test]
    fn invalid_unknown_unconfirmed_and_cancelled_never_start() {
        let mut ctx = context();
        assert_eq!(actions("loadtest").len(), 3);
        assert!(actions("unknown").is_empty());
        for key in ["cpu", "ram"] {
            assert!(
                run("loadtest", key, "", &ctx)
                    .unwrap_err()
                    .contains("подтвердите")
            );
        }
        assert!(run("loadtest", "unknown", "", &ctx).is_err());
        assert!(run("unknown", "cpu", "", &ctx).is_err());
        ctx.confirmed = true;
        for (key, value) in [("cpu", "1|9"), ("ram", "3|1025"), ("ram", "0")] {
            assert!(run("loadtest", key, value, &ctx).is_err());
        }
        ctx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        for key in ["cpu", "ram"] {
            assert!(
                run("loadtest", key, "", &ctx)
                    .unwrap_err()
                    .contains("остановлена")
            );
        }
        assert!(smoke(&ctx).is_err());
    }
    #[test]
    fn session_exclusion_and_progress_are_reset() {
        let ctx = context();
        let s = Session::new("RAM".into(), 10).unwrap();
        s.phase(3, "сверка");
        assert!(progress().unwrap().contains("проход 3"));
        assert!(Session::new("CPU".into(), 1).is_err());
        drop(s);
        assert!(progress().is_none());
        assert!(smoke(&ctx).unwrap().contains("64 КиБ"));
        assert!(progress().is_none());
    }
}
