//! Windows CI reads local state only. Never copy adapter names, IPs, or raw errors into build logs.
use crate::api::{Context, Report};

#[cfg(windows)]
pub fn smoke(ctx: &Context) -> Report {
    diagnostics(ctx, super::run)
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
                "Wi-Fi · нет подключённого адаптера"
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
                "Wi-Fi · служба или разрешение недоступны"
            }
            ("dns", Ok(value)) if value.starts_with("Индекс ") => {
                "DNS · конфигурация прочитана"
            }
            ("dns", Ok(value)) if value.starts_with("Нет результатов") => {
                "DNS · нет активного шлюза"
            }
            ("rates", Ok(value))
                if value.contains("приём") || value.contains("счётчики сброшены") =>
            {
                "Трафик · счётчики прочитаны"
            }
            ("rates", Err(error)) if error.contains("Нет активных сетевых адаптеров") => {
                "Трафик · нет активного адаптера"
            }
            ("rates", Ok(value)) if value.starts_with("Нет результатов") => {
                "Трафик · адаптер отключился"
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
