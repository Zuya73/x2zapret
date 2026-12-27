//! Local diagnostics. No network/device operations on page creation.
use crate::api::{Action, Context, Report};
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod devices;
mod frames;
#[cfg(any(windows, test))]
mod smoke;
#[cfg(windows)]
pub use smoke::smoke;
#[cfg(any(windows, test))]
mod metrics;
#[cfg(windows)]
mod net;
#[cfg(windows)]
mod speed;
#[cfg(windows)]
mod wlan;

pub fn actions(id: &str) -> Vec<Action> {
    match id {
        "network" => vec![
            ("quality", "30 запросов", false),
            ("route", "Маршрут", false),
            ("sites", "Доступность сервисов", false),
            ("dns", "Текущие DNS", false),
            ("resolve", "Найти адрес", false),
            ("cloudflare", "DNS Cloudflare", true),
            ("google", "DNS Google", true),
            ("dhcp", "DNS автоматически", true),
            ("flush", "Очистить кэш DNS", true),
            ("reset", "Сброс TCP/IP и Winsock", true),
        ],
        "lag" => vec![
            ("short", "Диагностика · 1 мин", false),
            ("watch", "Наблюдать · 5 мин", false),
        ],
        "stability" => vec![
            ("short", "1 минута", false),
            ("watch", "5 минут", false),
            ("long", "30 минут", false),
            ("hour", "1 час", false),
            ("custom", "Свой интервал", false),
        ],
        "traffic" => vec![
            ("rates", "Трафик за 5 с", false),
            ("minute", "Трафик за минуту", false),
            ("processes", "Трафик приложений", false),
        ],
        "wifi" => vec![
            ("current", "Текущее подключение", false),
            ("signal", "Сигнал за минуту", false),
        ],
        "speed" => vec![("quick", "До 62 МБ", true), ("full", "До 262 МБ", true)],
        "session" => vec![
            ("watch", "5 минут", false),
            ("long", "30 минут", false),
            ("hour", "1 час", false),
            ("custom", "Свой интервал", false),
            ("frames", "Импорт PresentMon CSV", false),
        ],
        "keyboard" => vec![("test", "Проверить клавиши", false)],
        "mouse" => vec![("test", "Клики и частота", false)],
        "screen" => vec![("test", "Проверить пиксели", false)],
        "audio" => vec![
            ("left", "Левый канал", false),
            ("right", "Правый канал", false),
            ("mic", "Микрофон · 20 с", true),
        ],
        "gamepad" => vec![("test", "Стики и кнопки", false)],
        _ => vec![],
    }
}

pub fn hint(id: &str) -> &'static str {
    match id {
        "network" => {
            "Для пинга и маршрута — один IP или домен, по умолчанию 1.1.1.1. Для смены DNS укажите индекс из «Текущие DNS». Сброс сети удаляет ручные настройки IP и DNS, нужна перезагрузка."
        }
        "lag" => {
            "IP или домен без порта. Сравнение ICMP до шлюза и сервера с загрузкой ПК. По умолчанию 1.1.1.1."
        }
        "stability" => {
            "IP или домен, по умолчанию 1.1.1.1. Для своего интервала — адрес и минуты через пробел (1–240). Пропуски ICMP могут быть фильтрацией."
        }
        "session" => {
            "Сервер или пустое поле (1.1.1.1). Свой интервал — адрес и минуты (1–240). Для FPS укажите полный путь к CSV PresentMon. Остановка возвращает собранные данные."
        }
        "speed" => {
            "Тест загрузки, отдачи и задержки под нагрузкой через Cloudflare. Передаются тестовые данные и служебный трафик. Ввод не нужен."
        }
        "traffic" => {
            "Трафик активных адаптеров, включая локальный обмен. В «Мониторе ресурсов» откройте «Сеть» для статистики приложений."
        }
        "wifi" => {
            "Только текущее Wi-Fi-подключение. Если Windows ограничила доступ, проверьте разрешение на местоположение."
        }
        "keyboard" => {
            "Только в тестовом окне. Проверяйте одновременные нажатия. Текст не записывается. Esc завершает тест."
        }
        "mouse" => {
            "Двигайте мышь и нажимайте кнопки в тестовом окне. Считаются события окна, не частота опроса USB. Esc — выход."
        }
        "screen" => {
            "Цвета переключаются вручную щелчком, пробелом или стрелками. Esc или правая кнопка — выход. Тест на мониторе под курсором."
        }
        "audio" => {
            "Уменьшите громкость. Проверяются устройства Windows по умолчанию. С микрофона измеряется уровень, звук не записывается на диск и не отправляется в сеть."
        }
        "gamepad" => {
            "Номер XInput 1–4, по умолчанию 1. Первые 5 секунд не трогайте стики. Затем проверьте кнопки. Esc завершает тест."
        }
        _ => "",
    }
}

pub fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    let Some((_, _, confirm)) = actions(id).into_iter().find(|x| x.0 == action) else {
        return Err("Нет такой операции.".into());
    };
    if confirm && !ctx.confirmed {
        return Err("Нужно подтверждение операции.".into());
    }
    if ctx.cancelled() {
        return Err("Отменено.".into());
    }
    let input = input.trim();
    if id == "session" && action == "frames" {
        return frames::read(input, ctx);
    }
    #[cfg(windows)]
    {
        match id {
            "network" | "lag" | "stability" | "session" | "traffic" => {
                net::execute(id, action, input, ctx)
            }
            "wifi" => wlan::report(action == "signal", ctx),
            "speed" => speed::measure(action == "full", ctx),
            "audio" if action != "mic" => audio::tone(action == "left"),
            _ => devices::test(id, input, ctx),
        }
    }
    #[cfg(not(windows))]
    Err("Для этой операции нужна Windows 10/11.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    pub(super) fn context() -> Context {
        Context {
            bundle: Default::default(),
            data: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        }
    }
    #[test]
    fn catalog_has_no_ambiguous_routes() {
        for id in [
            "network",
            "lag",
            "stability",
            "session",
            "traffic",
            "wifi",
            "speed",
            "audio",
            "mouse",
            "keyboard",
            "gamepad",
            "screen",
        ] {
            let list = actions(id);
            assert!(!hint(id).is_empty() && (1..=12).contains(&list.len()));
            let mut ids = HashSet::new();
            for (key, name, _) in list {
                assert!(ids.insert(key) && name.chars().count() <= 26);
            }
        }
    }
    #[test]
    fn mutations_require_confirmation_before_any_io() {
        for (id, action) in [
            ("network", "google"),
            ("network", "dhcp"),
            ("network", "cloudflare"),
            ("network", "flush"),
            ("network", "reset"),
            ("audio", "mic"),
            ("speed", "quick"),
            ("speed", "full"),
        ] {
            assert!(
                run(id, action, "", &context())
                    .unwrap_err()
                    .contains("подтверждение")
            );
        }
        assert!(run("mouse", "reset", "", &context()).is_err());
    }
}
