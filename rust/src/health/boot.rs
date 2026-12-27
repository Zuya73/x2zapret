use serde::Deserialize;
use std::fmt::Write;

#[derive(Deserialize)]
pub(super) struct Activity {
    pub startup: Option<u32>,
    pub boots: Vec<Boot>,
    delays: Vec<Delay>,
}
#[derive(Deserialize)]
pub(super) struct Boot {
    when: String,
    total: u64,
    main: u64,
    post: u64,
}
#[derive(Deserialize)]
struct Delay {
    when: String,
    name: String,
    kind: u32,
    ms: u64,
}

fn seconds(ms: u64) -> String {
    if ms == 0 {
        "нет данных".into()
    } else {
        format!("{:.1} с", ms as f64 / 1000.)
    }
}

pub(super) fn report(d: &Activity) -> String {
    let mut text = String::from("Запуск Windows · журнал производительности за 30 дней\n");
    if let Some(count) = d.startup {
        let _ = writeln!(
            text,
            "Записей автозапуска · {count}. Список доступен в разделе «Автозагрузка»."
        );
    }
    let valid: Vec<_> = d.boots.iter().filter(|b| b.total > 0).take(12).collect();
    if let Some(last) = valid.first() {
        let _ = writeln!(
            text,
            "Последний замер · {} · {}\nОсновной этап · {} · после входа · {}",
            last.when,
            seconds(last.total),
            seconds(last.main),
            seconds(last.post)
        );
        let mut baseline: Vec<_> = valid.iter().skip(1).map(|b| b.total).collect();
        if baseline.len() >= 3 {
            baseline.sort_unstable();
            let middle = baseline.len() / 2;
            let median = baseline[middle].midpoint(baseline[(baseline.len() - 1) / 2]);
            let _ = writeln!(
                text,
                "Медиана предыдущих загрузок ({}) · {}",
                baseline.len(),
                seconds(median)
            );
            let delta = last.total.saturating_sub(median);
            if delta >= 5000 && delta.saturating_mul(4) >= median {
                let _ = writeln!(
                    text,
                    "Замедление на {}. Порог отчёта · от 25% и 5 с.",
                    seconds(delta)
                );
                text.push_str(if last.post > last.main {
                    "Проверьте программы при входе и фоновую активность.\n"
                } else {
                    "Проверьте историю обновлений, драйверы и состояние системного диска.\n"
                });
            }
        } else {
            text.push_str("Для сравнения нужны ещё данные, минимум три предыдущих запуска.\n");
        }
        text.push_str("Замеры включают активность после входа. Установка обновлений и быстрый запуск могут исказить сравнение.\n");
    } else {
        text.push_str("Нет доступных событий 100. Проверьте доступ к журналу Diagnostics-Performance/Operational.\n");
    }
    if !d.delays.is_empty() {
        text.push_str("\nПоследние задержки по данным Windows за 30 дней. Они могут относиться к разным запускам.\n");
        for event in d.delays.iter().take(6) {
            let kind = match event.kind {
                101 => "Программа",
                102 => "Драйвер",
                103 => "Служба",
                _ => continue,
            };
            let name = if event.name.is_empty() {
                "без имени"
            } else {
                &event.name
            };
            let _ = writeln!(
                text,
                "{} · {kind} · {name} · +{}",
                event.when,
                seconds(event.ms)
            );
        }
    } else {
        text.push_str("Доступных событий задержек 101–103 нет.\n");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn median_does_not_include_last_run_or_one_outlier() {
        let data = Activity {
            startup: Some(4),
            boots: [42_000, 20_000, 120_000, 22_000, 18_000]
                .into_iter()
                .map(|total| Boot {
                    total,
                    when: "now".into(),
                    main: 10000,
                    post: total - 10000,
                })
                .collect(),
            delays: vec![Delay {
                kind: 103,
                when: "now".into(),
                name: "service".into(),
                ms: 1500,
            }],
        };
        let text = report(&data);
        assert!(
            text.contains("Замедление на 21.0 с")
                && text.contains("фоновую")
                && text.contains("Служба · service · +1.5 с")
        );
    }
    #[test]
    fn no_boot_records_no_diagnosis() {
        let data = Activity {
            startup: None,
            boots: vec![],
            delays: vec![],
        };
        let text = report(&data);
        assert!(text.contains("Нет доступных событий 100") && !text.contains("Замедление"));
    }
}
