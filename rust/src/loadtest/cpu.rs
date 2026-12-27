//! CPU integrity tests. Hardware controls and CPU affinity remain unchanged.
mod cache;
mod matrix;
mod schedule;

use super::{Checked, Context, MAX_SECONDS, Session, check};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

pub(super) fn available() -> usize {
    thread::available_parallelism().map_or(1, usize::from)
}

pub(super) fn limits(logical: usize) -> (usize, usize) {
    let max = logical.saturating_sub(1).clamp(1, 8);
    ((logical / 2).clamp(1, max.min(4)), max)
}
pub(super) fn count(request: Option<usize>, logical: usize) -> Checked<usize> {
    let (default, maximum) = limits(logical);
    match request {
        Some(n) if !(1..=maximum).contains(&n) => {
            Err(format!("Выберите от 1 до {maximum} потоков CPU."))
        }
        _ => Ok(request.unwrap_or(default)),
    }
}

// Independently computed integer references, seeds 1..=8. The sum of 512 squared
// 16-bit integers always fits exactly in the 53-bit significand of an f64.
const REFERENCE: [(u64, u64); 8] = [
    (0xd60f738cb564d201, 733847330736),
    (0x3baa3edca22b9a02, 765924737731),
    (0xa1450a2c8ef26203, 740518543846),
    (0x06dfd57c7bb92a04, 712367066458),
    (0x6c7aa0cc687ff205, 739436839979),
    (0xd2156c1c5546ba06, 756890036471),
    (0x37b0376c420d8207, 672507830724),
    (0x9d4b02bc2ed44a08, 673149255670),
];
fn calculate(seed: u64) -> (u64, f64) {
    let mut state = black_box(seed);
    let mut sum = 0.0;
    for _ in 0..512 {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let x = (state >> 48) as f64;
        sum += x * x;
    }
    black_box((state, sum))
}
fn verify(slot: usize, actual: (u64, f64)) -> Checked<()> {
    let expected = REFERENCE[slot];
    if actual.0 != expected.0 {
        return Err("не совпал целочисленный результат".into());
    }
    if actual.1.to_bits() != (expected.1 as f64).to_bits() {
        return Err("не совпала сумма квадратов с плавающей точкой".into());
    }
    Ok(())
}
fn batch(start: usize) -> Checked<()> {
    for i in 0..REFERENCE.len() {
        let slot = (start + i) % REFERENCE.len();
        verify(slot, calculate((slot + 1) as u64))
            .map_err(|detail| format!("эталон {} · {detail}", slot + 1))?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Plan {
    Steady,
    Variable,
    Cycle,
    Cache,
    Math,
}

impl Plan {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Steady => "постоянная",
            Self::Variable => "переменная",
            Self::Cycle => "по очереди",
            Self::Cache => "кэш и ОЗУ",
            Self::Math => "матрицы FP64",
        }
    }

    fn unit(self) -> &'static str {
        match self {
            Self::Cache => "блоков по 32 КиБ",
            Self::Math => "матриц 16 × 16",
            _ => "наборов по 512 шагов",
        }
    }

    fn note(self, workers: usize) -> &'static str {
        match self {
            Self::Steady => "Сверка целочисленных результатов и сумм квадратов FP64.",
            Self::Variable => {
                "Целевая активность каждого потока менялась между 25, 50, 75 и 100%. Фактическая загрузка зависит от планировщика."
            }
            Self::Cycle if workers == 1 => {
                "Выбран один поток. Для чередования укажите два или больше, если они доступны."
            }
            Self::Cycle => {
                "Рабочие потоки загружались по очереди. Распределение по ядрам определяет система."
            }
            Self::Cache => {
                "На поток выделено 2 МиБ. Сверка данных на участках 32 КиБ и 2 МиБ. Выделить конкретный уровень кэша или неисправный модуль памяти по этому тесту нельзя."
            }
            Self::Math => {
                "Матричное умножение FP64. Каждый элемент сверяется с независимым целочисленным эталоном."
            }
        }
    }
}

pub(super) fn smoke(ctx: &Context, session: &Session) -> Checked<()> {
    check(ctx)?;
    if session.expired() {
        return Err("Время самопроверки CPU истекло.".into());
    }
    let counts = measure(1, session, ctx, Plan::Steady, true)?;
    if counts.as_slice() != [REFERENCE.len() as u64] {
        return Err("Проверка рабочего потока CPU не завершена.".into());
    }
    matrix::check(0)?;
    cache::Buffer::new(0)?.step(0)?;
    check(ctx)
}

fn credit(
    result: Checked<u64>,
    errors: &crate::stress::Errors,
    plan: Plan,
    id: usize,
    step: u64,
) -> Checked<u64> {
    match result {
        Ok(count) => Ok(count),
        Err(detail) => {
            errors.mismatch(format!(
                "CPU · {} · поток {} · шаг {} · {detail}",
                plan.name(),
                id + 1,
                step + 1
            ))?;
            // Failed data never earns credit, also in continue-on-error mode.
            Ok(0)
        }
    }
}

struct Run<'a> {
    ctx: &'a Context,
    session: &'a Session,
    schedule: schedule::Schedule,
    plan: Plan,
    single: bool,
    one_batch: bool,
    halt: AtomicBool,
}

impl Run<'_> {
    fn worker(&self, id: usize) -> Checked<u64> {
        let mut buffer = if self.plan == Plan::Cache {
            Some(cache::Buffer::new(id)?)
        } else {
            None
        };
        let mut completed = 0;
        let mut step = 0;
        let mut active = Instant::now();
        let mut phase = None;
        let mut update = Duration::ZERO;
        let duration = self.session.deadline.duration_since(self.session.start);
        while !self.halt.load(Ordering::Acquire) && !self.session.errors.stopped() {
            check(self.ctx)?;
            let elapsed = self.session.start.elapsed();
            if elapsed >= duration {
                break;
            }
            let stage = self.schedule.stage(elapsed, id);
            // Only one worker publishes progress and only on a phase change.
            // Steady is also used concurrently with a GPU test. Leave its UI alone.
            if id == 0 && self.plan != Plan::Steady && elapsed >= update {
                let next = match self.plan {
                    Plan::Cache => cache::phase(step),
                    Plan::Math => ((step / matrix::STEPS) as usize + 1, "16 × 16"),
                    _ => (stage.pass, stage.label),
                };
                if phase != Some(next) {
                    self.session.phase(next.0, next.1);
                    phase = Some(next);
                }
                update = elapsed + Duration::from_millis(40);
            }
            if !stage.active {
                thread::sleep(Duration::from_millis(4).min(duration - elapsed));
                active = Instant::now();
                continue;
            }
            let result = if let Some(cache) = buffer.as_mut() {
                cache.step(step)
            } else if self.plan == Plan::Math {
                matrix::check(step + id as u64)
            } else {
                batch(id + (step % REFERENCE.len() as u64) as usize).map(|_| REFERENCE.len() as u64)
            };
            completed += credit(result, &self.session.errors, self.plan, id, step)?;
            step += 1;
            if self.one_batch {
                break;
            }
            if self.single && active.elapsed() >= Duration::from_millis(8) {
                thread::sleep(Duration::from_millis(2));
                active = Instant::now();
            }
        }
        // With a very late start a worker might only have checked the hot
        // buffer. Do not mark the entire cache profile as completed in that case.
        let min_steps = match self.plan {
            Plan::Cache => cache::STEPS,
            Plan::Math => matrix::STEPS,
            _ => 1,
        };
        if step < min_steps && !self.halt.load(Ordering::Acquire) && !self.session.errors.stopped()
        {
            check(self.ctx)?;
            return Err(format!(
                "CPU · {} · поток {} не завершил первый проход. Увеличьте длительность.",
                self.plan.name(),
                id + 1
            ));
        }
        Ok(completed)
    }
}

// Stop the other workers promptly on any unrecoverable error, including a panic
// in a thread the coordinator hasn't joined yet.
struct StopOnFailure<'a>(&'a AtomicBool);
impl Drop for StopOnFailure<'_> {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.store(true, Ordering::Release);
        }
    }
}

fn measure(
    workers: usize,
    session: &Session,
    ctx: &Context,
    plan: Plan,
    one_batch: bool,
) -> Checked<Vec<u64>> {
    check(ctx)?;
    let logical = available();
    count(Some(workers), logical)?;
    let duration = session.deadline.duration_since(session.start);
    if duration.is_zero() || duration > Duration::from_secs(MAX_SECONDS) {
        return Err(format!(
            "Время проверки CPU должно быть в пределах {MAX_SECONDS} секунд."
        ));
    }
    let run = Run {
        ctx,
        session,
        plan,
        one_batch,
        single: logical == 1,
        schedule: schedule::Schedule::new(plan, workers, duration),
        halt: AtomicBool::new(false),
    };
    let counts = thread::scope(|scope| -> Checked<Vec<u64>> {
        let mut threads = Vec::with_capacity(workers);
        let mut failure = None;
        for id in 0..workers {
            let run = &run;
            if ctx.cancelled() || run.halt.load(Ordering::Acquire) || session.errors.stopped() {
                break;
            }
            let job = thread::Builder::new()
                .name(format!("x2-check-{}", id + 1))
                .spawn_scoped(scope, move || {
                    let _guard = StopOnFailure(&run.halt);
                    let result = run.worker(id);
                    if result.is_err() {
                        run.halt.store(true, Ordering::Release);
                    }
                    result
                });
            match job {
                Ok(thread) => threads.push(thread),
                Err(_) => {
                    run.halt.store(true, Ordering::Release);
                    failure = Some(format!("Не удалось создать поток CPU {}.", id + 1));
                    break;
                }
            }
        }
        let mut completed = Vec::with_capacity(workers);
        for (id, thread) in threads.into_iter().enumerate() {
            match thread.join() {
                Ok(Ok(n)) => completed.push(n),
                result => {
                    let reason = match result {
                        Ok(Err(message)) => message,
                        _ => format!("Рабочий поток CPU {} неожиданно завершился.", id + 1),
                    };
                    failure.get_or_insert(reason);
                }
            }
        }
        if let Some(reason) = failure {
            return Err(reason);
        }
        Ok(completed)
    })?;
    check(ctx)?;
    if counts.len() != workers || counts.contains(&0) {
        return Err("Не все потоки успели завершить контрольный блок. Проверка неполная.".into());
    }
    Ok(counts)
}

#[cfg(windows)]
pub(super) fn run(workers: usize, session: &Session, ctx: &Context) -> Checked<(String, u64)> {
    run_plan(workers, session, ctx, Plan::Steady)
}

pub(super) fn run_plan(
    workers: usize,
    session: &Session,
    ctx: &Context,
    plan: Plan,
) -> Checked<(String, u64)> {
    if !ctx.confirmed {
        return Err("Сначала подтвердите запуск нагрузки CPU.".into());
    }
    let counts = measure(workers, session, ctx, plan, false)?;
    let total = counts.iter().sum::<u64>();
    let verdict = if session.errors.count() == 0 {
        "Расхождений не обнаружено."
    } else {
        "Обнаружены несовпадения. Повторите проверку на штатных частотах."
    };
    let per_thread = counts
        .iter()
        .enumerate()
        .map(|(i, n)| format!("№{} · {n}", i + 1))
        .collect::<Vec<_>>()
        .join("   ");
    Ok((
        format!(
            "CPU · {} · {:.2} с · потоков {workers}\nПроверено {}: {total}. {verdict}\nПо потокам · {per_thread}\n{}\nНабор инструкций ограничен. Привязка к ядрам не используется. Успешный прогон не гарантирует стабильность.",
            plan.name(),
            session.start.elapsed().as_secs_f64(),
            plan.unit(),
            plan.note(workers)
        ),
        total,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_and_responsive() {
        for (logical, default, max) in [
            (0, 1, 1),
            (1, 1, 1),
            (2, 1, 1),
            (6, 3, 5),
            (16, 4, 8),
            (256, 4, 8),
        ] {
            assert_eq!(limits(logical), (default, max));
            assert_eq!(count(None, logical).unwrap(), default);
            assert!(count(Some(max + 1), logical).is_err());
            assert!(count(Some(0), logical).is_err());
        }
    }
    #[test]
    fn mismatches_are_attributed_and_not_counted_as_work() {
        for stop in [true, false] {
            let errors = crate::stress::Errors::new(stop);
            let mismatch = verify(0, (0, 0.)).map(|_| 8);
            let result = credit(mismatch, &errors, Plan::Variable, 3, 14);
            assert_eq!(errors.count(), 1);
            let detail = errors.latest().unwrap();
            assert!(
                detail.contains("переменная")
                    && detail.contains("поток 4")
                    && detail.contains("шаг 15")
                    && detail.contains("целочисленный")
            );
            assert_eq!(errors.stopped(), stop);
            if stop {
                assert!(result.is_err());
            } else {
                assert_eq!(result.unwrap(), 0);
                assert_eq!(credit(Ok(8), &errors, Plan::Variable, 3, 15).unwrap(), 8);
                assert_eq!(errors.count(), 1);
            }
        }
    }

    #[test]
    fn references_detect_both_error_types() {
        batch(3).unwrap();
        let actual = calculate(1);
        assert!(verify(0, (actual.0 ^ 1, actual.1)).is_err());
        assert!(verify(0, (actual.0, actual.1 + 1.0)).is_err());
        assert!(verify(0, (actual.0, f64::NAN)).is_err());
    }
}
