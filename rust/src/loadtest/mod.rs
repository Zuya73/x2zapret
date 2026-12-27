//! Bounded CPU and RAM checks, optional read-only WMI telemetry.
mod ddr;
#[cfg(windows)]
mod probe;
pub(crate) mod thermal;
use ddr::Profile;
mod cpu;
mod ram;

use crate::api::{Action, Context, Report};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const DEFAULT_SECONDS: u64 = 10;
const MAX_SECONDS: u64 = 60;
const CAUTION: &str = "Нагрузка увеличивает нагрев и расход энергии. Сохраните документы. Порог 85 °C по доступным датчикам WMI LibreHardwareMonitor или OpenHardwareMonitor. Без датчика автостоп по нагреву недоступен. Строгий режим @80! требует датчик и задаёт порог 80 °C. Допустимо 50–95 °C. Следите за нагревом, остановка по Esc.";
type Checked<T> = Result<T, String>;

pub fn actions(id: &str) -> Vec<Action> {
    if id != "loadtest" {
        return Vec::new();
    }
    vec![
        ("info", "Ограничения", false),
        ("cpu", "Проверить CPU", true),
        ("ram", "RAM · авто", true),
        ("ddr3", "RAM · DDR3", true),
        ("ddr4", "RAM · DDR4", true),
        ("ddr5", "RAM · DDR5", true),
    ]
}

pub fn hint(id: &str) -> &'static str {
    if id != "loadtest" {
        return "";
    }
    "1–60 с | потоки CPU или МиБ RAM. Пример 10|128@80! требует датчик. По умолчанию 10 с, автостоп при 85 °C, если есть датчик."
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
    temperature: thermal::Display,
}
static ACTIVE: Mutex<Option<Status>> = Mutex::new(None);

/// Includes the measured phase only. Probing sensors is outside the load budget.
pub fn fraction() -> Option<f32> {
    let guard = ACTIVE.try_lock().ok()?;
    let status = guard.as_ref()?;
    Some((status.start.elapsed().as_secs_f32() / status.duration.as_secs_f32()).min(1.))
}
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
        "{} · {} · {}/{} с · {}%{}",
        status.label,
        status.temperature.label(),
        elapsed.as_secs(),
        status.duration.as_secs(),
        pct,
        phase
    ))
}

// Holding a reservation rather than a mutex across the test keeps UI reads non-blocking.
struct Session {
    start: Instant,
    deadline: Instant,
}
impl Session {
    fn new(label: String, seconds: u64, temperature: thermal::Display) -> Checked<Self> {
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
            temperature,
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

fn info(ctx: &Context) -> Report {
    let kind = Profile::detect(&thermal::detect(ctx)).name();
    check(ctx)?;
    let (default, maximum) = cpu::limits(cpu::available());
    let memory = ram::memory().map(|m| m.summary()).unwrap_or_else(|e| e);
    Ok(format!(
        "Длительность 1–60 с, по умолчанию 10 с.\nCPU · по умолчанию {default} потоков, доступно до {maximum}. При нескольких логических процессорах один оставляется системе.\nRAM · SMBIOS · {kind}. Авто выбирает профиль по типу модулей, при неизвестном типе до 128 МиБ. DDR3 до 64, DDR4 до 128, DDR5 до 256 МиБ. Вручную задайте 16–1024 МиБ в любом профиле. Те же шесть шаблонов, тайминги и частоты не меняются. Пример 10|128@80!. Используется не более четверти доступной памяти. {memory}\n{CAUTION}\nКороткая проверка выявляет лишь воспроизведённые расхождения. Она не доказывает исправность оборудования."
    ))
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
        return info(ctx);
    }
    let (params, policy) = thermal::parameters(input, false)?;
    let options = parse(params)?;
    let mut metric = None;
    let mut report = match action {
        "cpu" => {
            let count = cpu::count(options.limit, cpu::available())?;
            thermal::guarded(ctx, &["CPU"], 0, policy, |local, _, temp| {
                let session =
                    Session::new(format!("CPU · потоков {count}"), options.seconds, temp)?;
                let (text, blocks) = cpu::run(count, &session, local)?;
                metric = Some(("CPU", count as u64, 0, blocks));
                Ok(text)
            })
        }
        "ram" | "ddr3" | "ddr4" | "ddr5" => {
            ram::validate(options.limit)?;
            thermal::guarded(ctx, &["RAM"], 0, policy, |local, types, temp| {
                let detected = Profile::detect(types);
                let profile = Profile::select(action, detected);
                let memory = ram::memory()?;
                let mib = memory.choose_preset(options.limit, profile.preset())?;
                let label = if profile == Profile::Auto {
                    "Авто"
                } else {
                    profile.name()
                };
                let session =
                    Session::new(format!("RAM · {label} · {mib} МиБ"), options.seconds, temp)?;
                let (text, passes) = ram::run(mib, memory, &session, local)?;
                metric = Some(("RAM", 1, mib as u64, passes));
                Ok(format!(
                    "Профиль {label} · SMBIOS · {}. Частоты и тайминги не менялись.\n{text}",
                    detected.name()
                ))
            })
        }
        _ => Err("Неизвестная проверка.".into()),
    }?;
    if let Some((kind, workers, mib, count)) = metric {
        report.push_str(&crate::bench::record(
            ctx,
            kind,
            action,
            options.seconds,
            workers,
            mib,
            count,
        ));
    }
    Ok(report)
}

#[cfg(windows)]
pub(crate) fn graphics(
    ctx: &Context,
    action: &str,
    seconds: u64,
    temperature: thermal::Display,
    render: impl FnOnce(&Context) -> Report,
) -> Report {
    use std::sync::atomic::Ordering;
    let label = match action {
        "combined" => "CPU + GPU",
        "vram" => "VRAM",
        _ => "GPU",
    };
    let session = Session::new(label.into(), seconds, temperature)?;
    if action != "combined" {
        return render(ctx);
    }
    let count = cpu::limits(cpu::available()).0.min(2);
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("x2-combined".into())
            .spawn_scoped(scope, || {
                let result = cpu::run(count, &session, ctx);
                if result.is_err() {
                    ctx.cancel.store(true, Ordering::Release)
                }
                result
            })
            .map_err(|_| "Не удалось запустить совместную нагрузку.")?;
        let graphics = render(ctx);
        if graphics.is_err() {
            ctx.cancel.store(true, Ordering::Release)
        }
        let cpu = worker.join().map_err(|_| "Поток CPU остановлен.")?;
        let (cpu, gpu) = match (cpu, graphics) {
            (Ok((cpu, _)), Ok(gpu)) => (cpu, gpu),
            (Err(cpu), Err(gpu)) if cpu.contains("пользователем") => return Err(gpu),
            (Err(reason), _) | (_, Err(reason)) => return Err(reason),
        };
        Ok(format!(
            "Совместная нагрузка · косвенная проверка стабильности. Сбои возможны из-за питания, охлаждения, частот или драйверов. Определить исправность БП по этому тесту нельзя.\n{cpu}\n{gpu}"
        ))
    })
}

// CI uses fixed test vectors, not a time-driven workload. This does not require confirmation.
pub fn smoke(ctx: &Context) -> Report {
    check(ctx)?;
    let session = Session::new("Контрольные данные".into(), 1, Default::default())?;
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
        assert_eq!(actions("loadtest").len(), 6);
        assert!(actions("unknown").is_empty());
        for key in ["cpu", "ram", "ddr3", "ddr4", "ddr5"] {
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
        for key in ["cpu", "ram", "ddr3", "ddr4", "ddr5"] {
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
        let s = Session::new("RAM".into(), 10, Default::default()).unwrap();
        s.phase(3, "сверка");
        assert!(progress().unwrap().contains("проход 3"));
        assert!(Session::new("CPU".into(), 1, Default::default()).is_err());
        drop(s);
        assert!(progress().is_none());
        assert!(smoke(&ctx).unwrap().contains("64 КиБ"));
        assert!(progress().is_none());
    }
}
