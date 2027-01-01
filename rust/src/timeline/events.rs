use super::*;
use std::fmt::Write;

#[derive(Deserialize)]
struct Event {
    at: u64,
    source: String,
    id: u32,
    level: u32,
    app: Option<String>,
}
impl Event {
    fn describe(&self, whea: bool) -> Option<&'static str> {
        match (whea, self.source.as_str(), self.id) {
            (true, "Microsoft-Windows-WHEA-Logger", _) => Some(match self.level {
                1 => "критическое аппаратное событие",
                2 => "аппаратная ошибка",
                3 => "аппаратное предупреждение",
                _ => "аппаратное событие",
            }),
            (false, "Application Error", 1000) => Some("сбой приложения"),
            (false, "Application Hang", 1002) => Some("приложение зависло"),
            (false, "Display", 4101) => Some("перезапуск драйвера дисплея"),
            (false, "Microsoft-Windows-WER-SystemErrorReporting", 1001) => Some("сбой Windows"),
            (false, "Microsoft-Windows-Kernel-Power", 41) => Some("внезапная перезагрузка"),
            (false, "EventLog", 6008) => Some("неожиданное отключение"),
            _ => None,
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Log {
    events: Vec<Event>,
    unavailable: u32,
}

pub(super) fn read(action: &str, archive: &Archive, ctx: &Context) -> Report {
    let output = crate::system::command::ps(include_str!("events.ps1"), action, "", false, ctx)?;
    let log: Log =
        serde_json::from_str(&output).map_err(|_| "Не удалось прочитать журналы Windows.")?;
    Ok(render(log, archive, action == "whea"))
}
pub(super) fn render(mut log: Log, archive: &Archive, whea: bool) -> String {
    let title = if whea {
        "WHEA · стабильность системы"
    } else {
        "Вылеты приложений, включая игры, и сбои Windows"
    };
    let mut out = format!("{title}\nЗа 14 дней · просмотрено до 150 записей на журнал.\n");
    if log.unavailable > 0 {
        let _ = writeln!(
            out,
            "Недоступно журналов · {}. Результаты неполные.",
            log.unavailable
        );
    }
    log.events.sort_by_key(|e| std::cmp::Reverse(e.at));
    let mut total = 0;
    let mut severe = 0;
    let mut nearby = 0;
    let mut details = String::new();
    for event in log.events {
        let Some(label) = event.describe(whea) else {
            continue;
        };
        if event.at > 253_402_300_799_999 {
            continue;
        }
        total += 1;
        if matches!(event.level, 1 | 2) {
            severe += 1;
        }
        let app = event
            .app
            .filter(|s| {
                s.to_ascii_lowercase().ends_with(".exe")
                    && s.len() <= 128
                    && !s.contains(['\\', '/', ':'])
                    && !s.chars().any(char::is_control)
            })
            .map(|s| format!(" · {s}"))
            .unwrap_or_default();
        let _ = writeln!(
            details,
            "{} · {label}{app} · ID {}",
            stamp(event.at),
            event.id
        );
        if let Some(row) = archive.samples.iter().rev().find(|row| {
            // The recorder timestamps the start of polling, before reading the sensors.
            event
                .at
                .checked_sub(row.at)
                .is_some_and(|age| (row.elapsed..=10_000).contains(&age))
                && row.usable_for_matching()
        }) {
            nearby += 1;
            let _ = writeln!(
                details,
                "За {:.1} с до записи события · {}",
                (event.at - row.at) as f64 / 1000.,
                row.describe()
            );
        }
    }
    let _ = writeln!(
        out,
        "Совпадений {total} · ошибок и критических событий {severe} · рядом с замером {nearby}"
    );
    if whea {
        out.push_str("Сравните периоды до и после изменения частот. При повторении ошибок вернитесь к штатным настройкам и повторите ту же нагрузку. Отсутствие событий не гарантирует стабильность.\n");
    } else {
        out.push_str("Сверьте время вылета игры с перезапусками видеодрайвера и проверьте WHEA. События 41 и 6008 могут регистрироваться только при следующем запуске. Они не определяют причину отключения.\n");
    }
    out.push_str("Сравниваются только последние 10 секунд перед временем события в пределах последней записи датчиков.\n\n");
    out.push_str(&details);
    out
}
