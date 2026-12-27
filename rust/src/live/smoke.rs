//! Windows CI reads local state only. Never copy adapter names, IPs, or raw errors into build logs.
use crate::api::{Context, Report};

#[cfg(windows)]
pub fn smoke(ctx: &Context) -> Report {
    let simulation = synthetic(ctx)?;
    let windows = super::devices::smoke()?;
    let local = diagnostics(ctx, super::run)?;
    Ok(format!(
        "{simulation}\n{windows}\n{local}\nПропущено · внешние проверки, замер скорости и изменение сетевых настроек"
    ))
}

// No files, previous session state, hardware access or external requests. Use the same
// parsers and statistics as the user-facing reports and publish only fixed summaries.
fn synthetic(ctx: &Context) -> Report {
    if ctx.cancelled() {
        return Err("Проверка остановлена.".into());
    }
    let csv = format!(
        "Application,ProcessID,SwapChainAddress,FrameTime\n{}{}demo,1,1,120\ndemo,1,2,25\ndemo,1,2,NaN\n",
        "demo,1,1,10\n".repeat(990),
        "demo,1,1,20\n".repeat(9)
    );
    let fps = super::frames::parse(&csv, ctx)?;
    for marker in [
        "потоков 2",
        "пропущено строк 1",
        "FPS 98.0",
        "1% low 33.3",
        "0,1% low 8.3",
        "FPS 40.0",
    ] {
        if !fps.contains(marker) {
            return Err("PresentMon · неверный разбор потоков или расчёт FPS.".into());
        }
    }
    let rows = ["10", "20", "—", "—", "30", "40"]
        .iter()
        .enumerate()
        .map(|(i, rtt)| format!("T{i}|{rtt}|2|95|60|99|91|80|12|23|{}\n", i * 1000))
        .collect::<String>();
    let report = super::metrics::summarize(&rows, false)?;
    for marker in [
        "ответы 4/6",
        "джиттер 10.0 мс",
        "Шлюз · ответы 6/6",
        "T2 → T4 · 2.0 с",
        "Высокая загрузка CPU",
        "GPU, % · среднее 99.0",
        "Температура достигала 90",
    ] {
        if !report.contains(marker) {
            return Err("Сессия · ошибка расчёта задержки, пропусков или нагрузки.".into());
        }
    }

    for (full, limit) in [(false, 62_000_000_u64), (true, 262_000_000)] {
        let bytes = super::metrics::transfer_blocks(full)
            .iter()
            .map(|&n| n as u64)
            .sum::<u64>();
        if bytes * 2 != limit || super::metrics::megabits_per_second(5_000_000, 2.) != 20. {
            return Err("Скорость · неверный размер блоков или единицы измерения.".into());
        }
    }

    // Audio hardware is deliberately never opened, including on machines with devices.
    for left in [true, false] {
        let bytes = super::metrics::tone(left);
        if bytes.len() != 88244 || !bytes.starts_with(b"RIFF") {
            return Err("Аудио · неверный размер или заголовок WAV.".into());
        }
        let mut active = false;
        for pair in bytes[44..].as_chunks::<4>().0 {
            let l = i16::from_le_bytes([pair[0], pair[1]]);
            let r = i16::from_le_bytes([pair[2], pair[3]]);
            let (signal, silent) = if left { (l, r) } else { (r, l) };
            if silent != 0 {
                return Err("Аудио · смешаны тестовые каналы.".into());
            }
            active |= signal != 0;
        }
        if !active {
            return Err("Аудио · пустой тестовый канал.".into());
        }
    }
    if super::metrics::pcm_peak(&[0, -123, 456, i16::MIN]) != Some(32768)
        || super::metrics::pcm_peak(&[]).is_some()
    {
        return Err("Аудио · неверно рассчитан пик PCM.".into());
    }
    Ok("PresentMon · синтетический CSV, два потока, FPS, 1% и 0,1% low\nСессия · синтетические данные задержки, шлюза, пропусков, нагрузки и температур\nСкорость · расчёт Мбит/с и объёма блоков без передачи данных\nАудио · только расчёт пика PCM и проверка двух WAV-каналов в памяти\nПропущено · захват микрофона и воспроизведение".into())
}

fn diagnostics(ctx: &Context, invoke: impl Fn(&str, &str, &str, &Context) -> Report) -> Report {
    let readonly = Context {
        bundle: ctx.bundle.clone(),
        data: ctx.data.clone(),
        cancel: ctx.cancel.clone(),
        confirmed: false,
    };
    let mut notes = Vec::new();
    for (id, key) in [
        ("wifi", "current"),
        ("network", "dns"),
        ("traffic", "rates"),
    ] {
        if readonly.cancelled() {
            return Err("Проверка остановлена.".into());
        }
        if !super::actions(id).iter().any(|a| a.0 == key && !a.2) {
            return Err(format!("{id} · нет безопасной операции {key}"));
        }
        let result = invoke(id, key, "", &readonly);
        if readonly.cancelled() {
            return Err("Проверка остановлена.".into());
        }
        let note = match (key, result) {
            ("current", Ok(value)) if value.contains("сигнал") && value.contains("канал") => {
                "Wi-Fi · состояние прочитано"
            }
            ("current", Err(error))
                if error.contains("не найдено") || error.starts_with("Нет интерфейсов") =>
            {
                "Пропущено · Wi-Fi, нет подключённого адаптера"
            }
            ("current", Err(error))
                if error.contains("ограничила доступ")
                    || error.contains("службе WLAN")
                    || [
                        "1060", "1062", "1058", "1722", "1168", "5023", "120", "50", "126",
                    ]
                    .iter()
                    .any(|code| error.contains(&format!("(os error {code})"))) =>
            {
                "Пропущено · Wi-Fi, служба или разрешение недоступны"
            }
            ("dns", Ok(value)) if value.starts_with("Индекс ") => {
                "DNS · конфигурация прочитана"
            }
            ("dns", Ok(value)) if value.starts_with("Нет результатов") => {
                "Пропущено · DNS, нет активного шлюза"
            }
            ("rates", Ok(value)) if value.contains("приём") => "Трафик · счётчики прочитаны",
            ("rates", Ok(value)) if value.contains("счётчики сброшены") => {
                "Пропущено · трафик, счётчики сброшены"
            }
            ("rates", Err(error)) if error.contains("Нет активных сетевых адаптеров") => {
                "Пропущено · трафик, нет активного адаптера"
            }
            ("rates", Ok(value)) if value.starts_with("Нет результатов") => {
                "Пропущено · трафик, адаптер отключился"
            }
            _ => {
                return Err(format!(
                    "Неожиданный результат локальной проверки {id}/{key}."
                ));
            }
        };
        notes.push(note);
    }
    Ok(notes.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synthetic_reports_are_redacted_and_cancellable() {
        let ctx = super::super::tests::context();
        let text = synthetic(&ctx).unwrap();
        assert!(text.contains("PresentMon") && text.contains("Сессия") && text.contains("Аудио"));
        assert!(!text.contains("demo") && !text.contains("T2") && !text.contains("98.0"));
        ctx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(synthetic(&ctx).is_err());
    }
    #[test]
    fn smoke_has_no_external_targets_or_mutations() {
        let mut ctx = super::super::tests::context();
        ctx.confirmed = true;
        let result = diagnostics(&ctx, |id, key, input, ctx| {
            assert!(!ctx.confirmed && input.is_empty());
            match (id, key) {
                ("wifi", "current") => Err("WLAN · Service unavailable (os error 1062)".into()),
                ("network", "dns") => Ok("Индекс 7 · SECRET · 10.0.0.1".into()),
                ("traffic", "rates") => Err("Нет активных сетевых адаптеров.".into()),
                _ => panic!("unsafe smoke action"),
            }
        })
        .unwrap();
        assert_eq!(result.lines().count(), 3);
        assert!(!result.contains("SECRET") && !result.contains("10.0.0.1"));
    }
    #[test]
    fn smoke_does_not_hide_unexpected_errors_or_ignore_cancellation() {
        let ctx = super::super::tests::context();
        assert!(diagnostics(&ctx, |_, _, _, _| Err("unexpected".into())).is_err());
        ctx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(diagnostics(&ctx, |_, _, _, _| panic!("cancelled")).is_err());
    }
}
