//! Bounded hardware checks. Only the preview and CI functions use software WARP.
use crate::api::{Action, Context, Report};
use crate::stress::Errors;

#[cfg(windows)]
mod native;

pub fn actions(id: &str) -> Vec<Action> {
    if id != "gpu-test" {
        return Vec::new();
    }
    vec![
        ("adapters", "Видеокарты", false),
        ("gpu", "Проверить GPU", true),
        ("3d", "3D · Flux", true),
        ("vram", "Тест VRAM", true),
        ("combined", "CPU + GPU", true),
    ]
}
pub fn hint(_: &str) -> &'static str {
    "Карта | секунды | МиБ VRAM (16–128). Пример для VRAM 1|10|64@80! Свыше 30 с и для CPU + GPU нужны датчики."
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
        .filter(|v| (1..=900).contains(v))
        .ok_or("Укажите время от 1 до 900 секунд. Дольше 30 секунд только с датчиками.")?;
    Ok((card - 1, secs))
}

#[cfg(any(test, windows))]
fn preset(level: u32) -> Result<(u32, u32, f32), String> {
    match level {
        1 => Ok((960, 540, 48.)),
        2 => Ok((1280, 720, 72.)),
        3 => Ok((1920, 1080, 96.)),
        _ => Err("Выберите уровень 3D от 1 до 3.".into()),
    }
}
#[cfg(any(test, windows))]
fn strict(action: &str, seconds: u64) -> bool {
    action == "combined" || seconds > 30
}

#[cfg(any(test, windows))]
fn config(action: &str, s: &str) -> Result<(usize, u64, u32), String> {
    let (main, value) = if matches!(action, "3d" | "vram") && s.matches('|').count() == 2 {
        let (params, amount) = s
            .rsplit_once('|')
            .ok_or("Укажите карту|секунды|уровень или МиБ.")?;
        let n = amount
            .trim()
            .parse::<u32>()
            .map_err(|_| "Укажите целое число.")?;
        if action == "3d" {
            preset(n)?;
        } else if !(16..=128).contains(&n) {
            return Err("Выберите от 16 до 128 МиБ видеопамяти.".into());
        }
        (params, n)
    } else {
        (
            s,
            match action {
                "3d" => 2,
                "vram" => 64,
                _ => 0,
            },
        )
    };
    let (index, seconds) = options(main)?;
    Ok((index, seconds, value))
}

#[cfg(any(test, windows))]
fn check_memory(start: u32, inverse: bool, words: &[u32], errors: &Errors) -> Result<(), String> {
    if words.is_empty() {
        return Err("Пустой ответ VRAM.".into());
    }
    for (i, &word) in words.iter().enumerate() {
        let index = start.wrapping_add(i as u32);
        let v = index.wrapping_mul(0x9e3779b9).wrapping_add(0x55aa55aa);
        let expected = if inverse { !v } else { v };
        if word != expected {
            errors.mismatch(format!(
                "VRAM · несовпадение по смещению {} байт в буфере · ожидалось 0x{expected:08X}, получено 0x{word:08X}. Повторите на штатных настройках. Возможны проблемы с драйвером.",
                (u64::from(start) + i as u64) * 4
            ))?;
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
fn references(lanes: u32, ctx: &Context) -> Result<Vec<u32>, String> {
    let mut values = Vec::with_capacity(lanes as usize);
    for start in (0..lanes).step_by(1024) {
        if ctx.cancelled() {
            return Err("Отменено".into());
        }
        values.extend((start..lanes.min(start.saturating_add(1024))).map(reference));
    }
    Ok(values)
}

#[cfg(any(test, windows))]
fn compare(expected: &[u32], actual: &[u32], errors: &Errors) -> Result<(), String> {
    if expected.is_empty() || actual.len() != expected.len() {
        return Err("GPU вернул неполные данные.".into());
    }
    for (i, (a, b)) in expected.iter().zip(actual).enumerate() {
        if a != b {
            errors.mismatch(format!("Результат GPU расходится с эталоном в позиции {i} · ожидалось 0x{a:08X}, получено 0x{b:08X}. Повторите после охлаждения на штатных настройках. Причина может быть и в драйвере."))?;
        }
    }
    Ok(())
}
pub fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    run_with_errors(id, action, input, ctx, &Errors::new(true))
}
pub(crate) fn run_with_errors(
    id: &str,
    action: &str,
    input: &str,
    ctx: &Context,
    errors: &Errors,
) -> Report {
    if id != "gpu-test" || !matches!(action, "adapters" | "gpu" | "vram" | "combined" | "3d") {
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
        native::run(action, input, ctx, errors)
    }
    #[cfg(not(windows))]
    {
        let _ = (input, errors);
        Err("Нужна Windows с Direct3D 11.".into())
    }
}
#[cfg(windows)]
pub fn smoke(ctx: &Context) -> Report {
    native::smoke(ctx)
}

#[cfg(windows)]
pub fn preview() -> Result<Vec<u8>, String> {
    native::preview()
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
        assert!(check_memory(0, false, &data, &Errors::new(true)).is_ok());
        assert!(check_memory(1, true, &[!data[1]], &Errors::new(true)).is_ok());
        assert!(check_memory(1, true, &[!data[1] ^ 1], &Errors::new(true)).is_err());
        assert!(check_memory(0, false, &[], &Errors::new(true)).is_err());
    }
    #[test]
    fn mismatches_are_located_after_the_first_vram_chunk() {
        let start = 1024_u32 * 1024 / 4;
        for inverse in [true, false] {
            let errors = Errors::new(true);
            let expected = start.wrapping_mul(0x9e3779b9).wrapping_add(0x55aa55aa);
            let expected = if inverse { !expected } else { expected };
            let observed = expected ^ 1;
            assert!(check_memory(start, inverse, &[observed, 0], &errors).is_err());
            let note = errors.latest().unwrap();
            assert!(note.contains("1048576 байт"));
            assert!(note.contains(&format!("0x{expected:08X}")));
            assert!(note.contains(&format!("0x{observed:08X}")));
            assert_eq!(errors.count(), 1);
        }
    }
    #[test]
    fn bounded_3d_and_strict_duration() {
        assert_eq!(config("3d", "").unwrap(), (0, 10, 2));
        for n in 1..=3 {
            let (_, secs, q) = config("3d", &format!("2|900|{n}")).unwrap();
            assert!(strict("3d", secs));
            let (w, h, _) = preset(q).unwrap();
            assert_eq!(w * 9, h * 16);
        }
        for invalid in ["1|30|4", "1|10|0", "1|10|1|1", "1|901|1", "1|5|", "1|0|1"] {
            assert!(config("3d", invalid).is_err())
        }
        for action in ["3d", "gpu", "vram", "combined"] {
            assert!(strict(action, 31));
            assert_eq!(strict(action, 30), action == "combined");
        }
    }
    #[test]
    fn count_all_faults_if_requested_but_never_continue_on_invalid_buffers() {
        let errors = Errors::new(false);
        compare(&[0, 1, 2], &[0, 4, 8], &errors).unwrap();
        check_memory(0, false, &[0, 0], &errors).unwrap();
        assert_eq!(errors.count(), 4);
        assert!(compare(&[0], &[], &errors).is_err());
        assert_eq!(errors.count(), 4);
    }
    #[test]
    fn adapter_limits() {
        assert_eq!(options("").unwrap(), (0, 10));
        assert_eq!(options(" 2 | 30 ").unwrap(), (1, 30));
        for v in ["0", "-1|1", "1|901", "2|0", "1|2|3", "65", "1|", "a"] {
            assert!(options(v).is_err());
        }
    }
    #[test]
    fn bad_output_never_passes() {
        let values = (0..128).map(reference).collect::<Vec<_>>();
        assert_ne!(values[0], values[1]);
        assert!(compare(&values, &values, &Errors::new(true)).is_ok());
        let mut bad = values.clone();
        bad[127] ^= 1;
        assert!(compare(&values, &bad, &Errors::new(true)).is_err());
        assert!(compare(&values, &bad[..126], &Errors::new(true)).is_err());
        assert!(compare(&[], &[], &Errors::new(true)).is_err());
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
        assert!(run("gpu-test", "3d", "1|900|3", &c).is_err());
        assert_eq!(
            references(1025, &c).unwrap(),
            (0..1025).map(reference).collect::<Vec<_>>()
        );
        c.confirmed = true;
        c.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(references(1025, &c).unwrap_err(), "Отменено");
        assert_eq!(run("gpu-test", "gpu", "", &c).unwrap_err(), "Отменено");
    }
}
