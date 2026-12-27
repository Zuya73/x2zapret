//! A bounded DirectCompute check. Only smoke() may select the CPU-backed WARP device.
use crate::api::{Action, Context, Report};

#[cfg(windows)]
mod native;

pub fn actions(id: &str) -> Vec<Action> {
    if id != "gpu-test" {
        return Vec::new();
    }
    vec![
        ("adapters", "Видеокарты", false),
        ("gpu", "Проверить GPU", true),
    ]
}
pub fn hint(_: &str) -> &'static str {
    "Сначала откройте «Видеокарты». Введите номер и секунды через |, например 1|10. По умолчанию первый адаптер, 10 с. Нагрузка Direct3D 11 до 30 с. Следите за температурой."
}
#[cfg(any(test, windows))]
fn options(s: &str) -> Result<(usize, u64), String> {
    let (card, secs) = match s.trim() {
        "" => ("1", "10"),
        v => v.split_once('|').unwrap_or((v, "10")),
    };
    let card = card
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|v| (1..=64).contains(v))
        .ok_or("Укажите номер видеокарты из списка.")?;
    let secs = secs
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|v| (1..=30).contains(v))
        .ok_or("Укажите время от 1 до 30 секунд.")?;
    Ok((card - 1, secs))
}

#[cfg(any(test, windows))]
fn reference(index: u32) -> u32 {
    let mut v = index + 1;
    for k in 0..256u32 {
        v = v.wrapping_mul(33).wrapping_add(index).wrapping_add(k + 1);
        v ^= v >> 13;
    }
    v
}

#[cfg(any(test, windows))]
fn compare(expected: &[u32], actual: &[u32]) -> Result<(), String> {
    if expected.is_empty() || actual.len() != expected.len() {
        return Err("GPU вернул неполные данные.".into());
    }
    if let Some(i) = expected.iter().zip(actual).position(|(a, b)| a != b) {
        return Err(format!(
            "Результат GPU расходится с эталоном в позиции {i}. Проверка остановлена. Повторите после охлаждения на штатных настройках. Причина может быть и в драйвере."
        ));
    }
    Ok(())
}
pub fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    if id != "gpu-test" || !matches!(action, "adapters" | "gpu") {
        return Err("Неизвестная проверка GPU.".into());
    }
    if action == "gpu" && !ctx.confirmed {
        return Err("Требуется подтверждение".into());
    }
    if ctx.cancelled() {
        return Err("Отменено".into());
    }
    #[cfg(windows)]
    {
        native::run(action, input, ctx)
    }
    #[cfg(not(windows))]
    {
        let _ = input;
        Err("Нужна Windows с Direct3D 11.".into())
    }
}
#[cfg(windows)]
pub fn smoke(ctx: &Context) -> Report {
    native::smoke(ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn adapter_limits() {
        assert_eq!(options("").unwrap(), (0, 10));
        assert_eq!(options(" 2 | 30 ").unwrap(), (1, 30));
        for v in ["0", "-1|1", "1|31", "2|0", "1|2|3", "65", "1|", "a"] {
            assert!(options(v).is_err());
        }
    }
    #[test]
    fn bad_output_never_passes() {
        let values = (0..128).map(reference).collect::<Vec<_>>();
        assert_ne!(values[0], values[1]);
        assert!(compare(&values, &values).is_ok());
        let mut bad = values.clone();
        bad[127] ^= 1;
        assert!(compare(&values, &bad).is_err());
        assert!(compare(&values, &bad[..126]).is_err());
        assert!(compare(&[], &[]).is_err());
    }
    #[test]
    fn confirmation_and_cancel() {
        let mut c = Context {
            data: Default::default(),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        };
        assert_eq!(
            run("gpu-test", "gpu", "", &c).unwrap_err(),
            "Требуется подтверждение"
        );
        c.confirmed = true;
        c.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(run("gpu-test", "gpu", "", &c).unwrap_err(), "Отменено");
    }
}
