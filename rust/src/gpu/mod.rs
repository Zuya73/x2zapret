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
        ("vram", "Тест VRAM", true),
        ("combined", "CPU + GPU", true),
    ]
}
pub fn hint(_: &str) -> &'static str {
    "Карта|секунды (1–30). VRAM 1|10|64 (16–128 МиБ). Пример 1|10@80! требует датчик. Для CPU + GPU датчики обязательны."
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
fn config(action: &str, s: &str) -> Result<(usize, u64, u32), String> {
    let (main, mib) = if action == "vram" {
        if s.matches('|').count() == 2 {
            let (params, amount) = s.rsplit_once('|').ok_or("Укажите карту|секунды|МиБ.")?;
            let n = amount
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|n| (16..=128).contains(n))
                .ok_or("Выберите от 16 до 128 МиБ видеопамяти.")?;
            (params, n)
        } else {
            (s, 64)
        }
    } else {
        (s, 0)
    };
    let (index, seconds) = options(main)?;
    Ok((index, seconds, mib))
}

#[cfg(any(test, windows))]
fn check_memory(start: u32, inverse: bool, words: &[u32]) -> Result<(), String> {
    if words.is_empty() {
        return Err("Пустой ответ VRAM.".into());
    }
    for (i, &word) in words.iter().enumerate() {
        let index = start + i as u32;
        let v = index.wrapping_mul(0x9e3779b9).wrapping_add(0x55aa55aa);
        let expected = if inverse { !v } else { v };
        if word != expected {
            return Err(format!(
                "VRAM · несовпадение по смещению {} байт в буфере. Повторите на штатных настройках. Возможны проблемы с драйвером.",
                index * 4
            ));
        }
    }
    Ok(())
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
    if id != "gpu-test" || !matches!(action, "adapters" | "gpu" | "vram" | "combined") {
        return Err("Неизвестная проверка GPU.".into());
    }
    if action != "adapters" && !ctx.confirmed {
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
    fn vram_defaults_limits_and_corruption() {
        assert_eq!(config("vram", "").unwrap(), (0, 10, 64));
        assert_eq!(config("vram", "2|30|128").unwrap(), (1, 30, 128));
        for v in ["1|1|0", "1|10|129", "1|10|", "1|10|16|0"] {
            assert!(config("vram", v).is_err())
        }
        assert!(config("gpu", "1|10|16").is_err());
        let data = [0x55aa55aa, 0xf3e1cf63];
        assert!(check_memory(0, false, &data).is_ok());
        assert!(check_memory(1, true, &[!data[1]]).is_ok());
        assert!(check_memory(1, true, &[!data[1] ^ 1]).is_err());
        assert!(check_memory(0, false, &[]).is_err());
    }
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
