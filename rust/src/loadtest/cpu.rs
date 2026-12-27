use super::{Checked, Context, Session, check};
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
        verify(slot, calculate((slot + 1) as u64))?;
    }
    Ok(())
}
pub(super) fn smoke(ctx: &Context, session: &Session) -> Checked<()> {
    check(ctx)?;
    if session.expired() {
        return Err("Время самопроверки CPU истекло.".into());
    }
    let values = measure(1, session, ctx, true)?;
    if values.as_slice() != [1] {
        return Err("Проверка рабочего потока CPU не завершена.".into());
    }
    Ok(())
}

fn worker(
    id: usize,
    session: &Session,
    ctx: &Context,
    stop: &AtomicBool,
    single: bool,
    one_batch: bool,
) -> Checked<u64> {
    let mut completed = 0u64;
    let mut active = Instant::now();
    while !stop.load(Ordering::Relaxed) && !session.expired() {
        check(ctx)?;
        if let Err(detail) = batch(id + completed as usize % REFERENCE.len()) {
            stop.store(true, Ordering::Relaxed);
            return Err(format!(
                "CPU · поток {}, блок {}: {detail}. Проверка остановлена. Верните штатные частоты и проверьте охлаждение. По одному расхождению нельзя установить причину.",
                id + 1,
                completed + 1
            ));
        }
        completed += 1;
        if one_batch {
            break;
        }
        if single && active.elapsed() >= Duration::from_millis(8) {
            thread::sleep(Duration::from_millis(2));
            active = Instant::now();
        }
    }
    Ok(completed)
}

fn measure(count: usize, session: &Session, ctx: &Context, one_batch: bool) -> Checked<Vec<u64>> {
    check(ctx)?;
    let stop = AtomicBool::new(false);
    let single = available() == 1;
    let counts = thread::scope(|scope| -> Checked<Vec<u64>> {
        let mut threads = Vec::with_capacity(count);
        let mut failure = None;
        for id in 0..count {
            let halt = &stop;
            if ctx.cancelled() || halt.load(Ordering::Relaxed) {
                break;
            }
            let job = thread::Builder::new()
                .name(format!("x2-check-{id}"))
                .spawn_scoped(scope, move || {
                    worker(id, session, ctx, halt, single, one_batch)
                });
            match job {
                Ok(thread) => threads.push(thread),
                Err(_) => {
                    stop.store(true, Ordering::Relaxed);
                    failure = Some("Не удалось создать рабочий поток CPU.".to_owned());
                    break;
                }
            }
        }
        let mut completed = Vec::new();
        for thread in threads {
            match thread.join() {
                Ok(Ok(n)) => completed.push(n),
                result => {
                    stop.store(true, Ordering::Relaxed);
                    let reason = match result {
                        Ok(Err(message)) => message,
                        _ => "Рабочий поток CPU неожиданно завершился.".into(),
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
    if counts.len() != count || counts.contains(&0) {
        return Err("Не все потоки успели завершить контрольный блок. Проверка неполная.".into());
    }
    Ok(counts)
}

pub(super) fn run(count: usize, session: &Session, ctx: &Context) -> Checked<(String, u64)> {
    let counts = measure(count, session, ctx, false)?;
    let blocks = counts.iter().sum::<u64>() * REFERENCE.len() as u64;
    Ok((
        format!(
            "CPU · {:.2} с · потоков {count}\nПроверено наборов по 512 шагов: {blocks}. Целочисленные вычисления и суммы квадратов совпали с эталонами. Расхождений не обнаружено.\nТест не проверяет все инструкции или каждое ядро отдельно. Короткий прогон не гарантирует стабильность.",
            session.start.elapsed().as_secs_f64()
        ),
        blocks,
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
    fn references_detect_both_error_types() {
        batch(3).unwrap();
        let actual = calculate(1);
        assert!(verify(0, (actual.0 ^ 1, actual.1)).is_err());
        assert!(verify(0, (actual.0, actual.1 + 1.0)).is_err());
        assert!(verify(0, (actual.0, f64::NAN)).is_err());
    }
}
