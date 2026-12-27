//! Bounded CPU and RAM checks, optional read-only WMI telemetry.
mod ddr;
#[cfg(windows)]
mod probe;
pub(crate) mod thermal;
use ddr::Profile;
mod cpu;
mod ram;

use crate::api::{Action, Context, Report};
use crate::stress::{Errors, Sequence};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const DEFAULT_SECONDS: u64 = 10;
const MAX_SECONDS: u64 = 900;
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
    "Секунды | потоки CPU или МиБ RAM. Например 30|128@75! для RAM. Свыше 60 с нужен датчик."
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
        .ok_or("Укажите длительность от 1 до 900 секунд.")? as u64;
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

// A peer may still be running while the coordinator waits for a join.
// Signal cancellation on both ordinary errors and unwinding.
#[cfg(any(windows, test))]
fn stop_on_failure<T>(ctx: &Context, task: impl FnOnce() -> Checked<T>) -> Checked<T> {
    struct Guard<'a>(Option<&'a Context>);
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            if let Some(ctx) = self.0 {
                ctx.cancel.store(true, std::sync::atomic::Ordering::Release);
            }
        }
    }
    let mut guard = Guard(Some(ctx));
    let result = task();
    if result.is_ok() {
        guard.0 = None;
    }
    result
}

struct Status {
    errors: Errors,
    label: String,
    start: Instant,
    duration: Duration,
    phase: &'static str,
    pass: usize,
    steps: usize,
    temperature: thermal::Display,
}
static ACTIVE: Mutex<Option<Status>> = Mutex::new(None);

/// Includes the measured phase only. Probing sensors is outside the load budget.
pub fn fraction() -> Option<f32> {
    let guard = ACTIVE.try_lock().ok()?;
    let status = guard.as_ref()?;
    Some((status.start.elapsed().as_secs_f32() / status.duration.as_secs_f32()).min(1.))
}
pub fn error_status() -> Option<(usize, Option<String>)> {
    let guard = ACTIVE.try_lock().ok()?;
    let status = guard.as_ref()?;
    Some(status.errors.snapshot())
}
pub fn progress() -> Option<String> {
    let guard = ACTIVE.try_lock().ok()?;
    let status = guard.as_ref()?;
    let elapsed = status.start.elapsed().min(status.duration);
    let pct = elapsed.as_millis() * 100 / status.duration.as_millis();
    let phase = if status.pass > 0 && status.steps > 0 {
        let index = status.pass - 1;
        format!(
            " · цикл {} · тест {}/{} · {}",
            index / status.steps + 1,
            index % status.steps + 1,
            status.steps,
            status.phase
        )
    } else if status.pass > 0 {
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
    errors: Errors,
    custom: Option<Sequence>,
    start: Instant,
    deadline: Instant,
}
impl Session {
    fn new(label: String, seconds: u64, temperature: thermal::Display) -> Checked<Self> {
        Self::configured(label, seconds, temperature, &Errors::new(true), None)
    }
    fn configured(
        label: String,
        seconds: u64,
        temperature: thermal::Display,
        errors: &Errors,
        custom: Option<Sequence>,
    ) -> Checked<Self> {
        let mut current = ACTIVE
            .lock()
            .map_err(|_| "Состояние проверки недоступно.")?;
        if current.is_some() {
            return Err("Дождитесь завершения активной проверки.".into());
        }
        let start = Instant::now();
        let duration = Duration::from_secs(seconds);
        *current = Some(Status {
            errors: errors.clone(),
            label,
            start,
            duration,
            phase: "",
            pass: 0,
            steps: 0,
            temperature,
        });
        Ok(Self {
            errors: errors.clone(),
            custom,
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
        "Длительность 1–900 с, по умолчанию 10 с. Дольше 60 с нужен температурный датчик проверяемого компонента.\nCPU · по умолчанию {default} потоков, доступно до {maximum}. При нескольких логических процессорах один оставляется системе.\nRAM · SMBIOS · {kind}. Авто выбирает профиль по типу модулей, при неизвестном типе до 128 МиБ. DDR3 до 64, DDR4 до 128, DDR5 до 256 МиБ. Это начальные объёмы быстрого режима. Частоты и тайминги не меняются.\nБыстрый · 6 проверок, 16–1024 МиБ. Баланс · 12 проверок, до половины свободной памяти. Экстрим · 18, до 75%. Выдержка · 20, до двух третей. Во всех трёх вручную до 32 ГиБ с резервом. Для ручного выбора введите секунды и МиБ, например 30|512.\nВ профиле CFG импортируется порядок шагов и число циклов. X2 подбирает собственные проверки, не загружает DLL или настройки Windows. Результаты не эквивалентны TM5.\nСтоп при ошибке относится только к несовпадениям. При отключении предел равен 1000, журнал сохраняет первые 32 записи. {memory}\n{CAUTION}\nКороткая проверка выявляет лишь воспроизведённые расхождения. Она не доказывает исправность оборудования."
    ))
}

pub fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    run_with(
        id,
        action,
        input,
        ctx,
        &Default::default(),
        &Errors::new(true),
    )
}
pub(crate) fn run_with(
    id: &str,
    action: &str,
    input: &str,
    ctx: &Context,
    settings: &crate::stress::Options,
    errors: &Errors,
) -> Report {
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
    let (params, mut policy) = thermal::parameters(input, false)?;
    let options = parse(params)?;
    if options.seconds > 60 {
        policy.require_sensor();
    }
    let mut profile_key = String::new();
    let mut metric = None;
    let mut report = match action {
        "cpu" => {
            use cpu::Plan::*;
            let plan = [Steady, Variable, Cycle, Cache, Math]
                .into_iter()
                .nth(settings.cpu)
                .ok_or("Недопустимый профиль CPU.")?;
            profile_key = if settings.cpu == 0 {
                "cpu".to_owned()
            } else {
                format!("CPU · {}", plan.name())
            };
            let count = cpu::count(options.limit, cpu::available())?;
            thermal::guarded(ctx, &["CPU"], 0, policy, |local, _, temp| {
                let session = Session::configured(
                    format!("CPU · {} · потоков {count}", plan.name()),
                    options.seconds,
                    temp,
                    errors,
                    None,
                )?;
                let (text, blocks) = cpu::run_plan(count, &session, local, plan)?;
                metric = Some(("CPU", options.seconds.into(), count as u64, 0, blocks));
                Ok(text)
            })
        }
        "ram" | "ddr3" | "ddr4" | "ddr5" => {
            use ram::Plan::*;
            let plan = if settings.custom.is_some() {
                Balanced
            } else {
                [Quick, Balanced, Extreme, Long]
                    .into_iter()
                    .nth(settings.ram)
                    .ok_or("Недопустимый профиль памяти.")?
            };
            ram::validate(options.limit, plan)?;
            thermal::guarded(ctx, &["RAM"], 0, policy, |local, types, temp| {
                let detected = Profile::detect(types);
                let profile = Profile::select(action, detected);
                let memory = ram::memory()?;
                let mib = memory.choose_plan(options.limit, profile.preset(), plan)?;
                let label = if profile == Profile::Auto {
                    "Авто"
                } else {
                    profile.name()
                };
                let session = Session::configured(
                    format!("RAM · {label} · {mib} МиБ"),
                    options.seconds,
                    temp,
                    errors,
                    settings.custom.clone(),
                )?;
                let result = ram::run(mib, memory, &session, local, plan)?;
                let interval = if let Some(seq) = &settings.custom {
                    profile_key = format!("{label} · CFG {}", seq.code);
                    crate::bench::Interval::cfg(
                        options.seconds,
                        result.reached_cycles,
                        result.elapsed,
                    )
                } else {
                    profile_key = format!("{label} · {}", plan.name());
                    options.seconds.into()
                };
                metric = Some((
                    "RAM",
                    interval,
                    result.workers as u64,
                    mib as u64,
                    result.passes,
                ));
                Ok(format!(
                    "Профиль {label} · SMBIOS · {}. Частоты и тайминги не менялись.\n{}",
                    detected.name(),
                    result.text
                ))
            })
        }
        _ => Err("Неизвестная проверка.".into()),
    }?;
    if errors.count() == 0
        && let Some((kind, interval, workers, mib, count)) = metric
    {
        report.push_str(&crate::bench::record(
            ctx,
            kind,
            &profile_key,
            interval,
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
    errors: &Errors,
    render: impl FnOnce(&Context) -> Report,
) -> Report {
    let label = match action {
        "combined" => "CPU + GPU",
        "vram" => "VRAM",
        "3d" => "GPU · 3D",
        _ => "GPU",
    };
    let session = Session::configured(label.into(), seconds, temperature, errors, None)?;
    if action != "combined" {
        return render(ctx);
    }
    let count = cpu::limits(cpu::available()).0.min(2);
    std::thread::scope(|scope| {
        let worker = std::thread::Builder::new()
            .name("x2-combined".into())
            .spawn_scoped(scope, || {
                stop_on_failure(ctx, || cpu::run(count, &session, ctx))
            })
            .map_err(|_| "Не удалось запустить совместную нагрузку.")?;
        let graphics = stop_on_failure(ctx, || render(ctx));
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
    fn peer_failure_cancels_load_even_during_unwind() {
        let ctx = context();
        assert_eq!(stop_on_failure(&ctx, || Ok(42)), Ok(42));
        assert!(!ctx.cancelled());
        let error = stop_on_failure(&ctx, || Err::<(), _>("sensor lost".into()));
        assert_eq!(error.unwrap_err(), "sensor lost");
        assert!(ctx.cancelled());

        let ctx = context();
        let result = std::panic::catch_unwind(|| {
            stop_on_failure(&ctx, || -> Checked<()> { panic!("watcher failed") })
        });
        assert!(result.is_err());
        assert!(ctx.cancelled());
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
            "901",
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
