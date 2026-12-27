//! Local diagnostics. No network/device operations on page creation.
use crate::api::{Action, Context, Report};
#[cfg(windows)]
mod audio;
#[cfg(windows)]
mod devices;
pub(crate) mod frames;
#[cfg(any(windows, test))]
mod smoke;
#[cfg(windows)]
pub use smoke::smoke;
#[cfg(any(windows, test))]
pub(crate) mod metrics;
#[cfg(windows)]
mod net;
#[cfg(any(windows, test))]
mod quality;
#[cfg(windows)]
mod speed;
#[cfg(windows)]
mod wlan;

pub fn actions(id: &str) -> Vec<Action> {
    match id {
        "network" => vec![
            ("quality", "30 запросов", false),
            ("gateways", "Список шлюзов", false),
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
            ("quarter", "15 минут", false),
            ("gateways", "Список шлюзов", false),
        ],
        "stability" => vec![
            ("short", "1 минута", false),
            ("watch", "5 минут", false),
            ("long", "30 минут", false),
            ("gateways", "Список шлюзов", false),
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
            ("gateways", "Список шлюзов", false),
            ("hour", "1 час", false),
            ("custom", "Свой интервал", false),
            ("frames", "Импорт PresentMon CSV", false),
            ("merge", "Сессия + FPS из CSV", false),
        ],
        "keyboard" => vec![("test", "Клавиши и задержка", false)],
        "mouse" => vec![("test", "Клики и задержка", false)],
        "screen" => vec![
            ("test", "Проверить пиксели", false),
            ("gradient", "Градиент", false),
            ("contrast", "Контраст", false),
            ("sharp", "Резкость", false),
        ],
        "audio" => vec![
            ("left", "Левый канал", false),
            ("right", "Правый канал", false),
            ("mic", "Микрофон · 20 с", true),
            ("devices", "Звуковые устройства", false),
        ],
        "gamepad" => vec![("test", "Стики и кнопки", false)],
        _ => vec![],
    }
}

pub fn hint(id: &str) -> &'static str {
    match id {
        "network" => {
            "IP или домен (1.1.1.1). Для пинга добавьте @индекс шлюза или @0 без шлюза. Для DNS введите индекс из «Текущие DNS». Сброс удалит ручные IP и DNS, нужна перезагрузка."
        }
        "lag" => {
            "IP или домен (1.1.1.1). Сравнение пинга с нагрузкой ПК. Шлюз по маршруту, в конце можно добавить @индекс из списка или @0 без шлюза."
        }
        "stability" => {
            "IP или домен (1.1.1.1). Свой интервал — адрес и минуты (1–240). Шлюз по маршруту, в конце можно добавить @индекс или @0 без шлюза."
        }
        "session" => {
            "Сервер (1.1.1.1). Свой интервал — адрес и минуты (1–240). В конце можно добавить @индекс шлюза или @0 без шлюза. Для FPS — путь к CSV PresentMon."
        }
        "speed" => {
            "Тест загрузки, отдачи и задержки под нагрузкой через Cloudflare. Передаются тестовые данные и служебный трафик. Ввод не нужен."
        }
        "traffic" => {
            "Учитывается локальный обмен. VPN может дублировать трафик. Пики за секунду, среднее за время подключения. По приложениям — вкладка «Сеть» в «Мониторе ресурсов»."
        }
        "wifi" => {
            "Только текущее Wi-Fi-подключение. Если Windows ограничила доступ, проверьте разрешение на местоположение."
        }
        "keyboard" => {
            "Проверьте сочетания клавиш и задержку очереди событий Windows в тестовом окне. Нажатия не сохраняются. Esc завершает тест."
        }
        "mouse" => {
            "Двигайте мышь и нажимайте кнопки в тестовом окне. Измеряется частота событий и время в очереди Windows. Esc — выход."
        }
        "screen" => {
            "Пиксели · цвет 1–6. Другие тесты · плавность переходов, 16 оттенков, полосы в один пиксель. Стрелки или щелчок меняют картинку. Esc — выход."
        }
        "audio" => {
            "Уменьшите громкость. Тесты используют устройства по умолчанию. Для микрофона сначала 3 с тишины, затем говорите. Аудио не сохраняется."
        }
        "gamepad" => {
            "Номер XInput 1–4, по умолчанию 1. Первые 5 секунд не трогайте стики. Затем проверьте кнопки. Esc завершает тест."
        }
        _ => "",
    }
}

// Keep exactly one local monitoring report for explicit CSV attachment. No automatic files.
static LAST_SESSION: std::sync::Mutex<Option<(std::path::PathBuf, String)>> =
    std::sync::Mutex::new(None);

fn attach_frames(ctx: &Context, csv: &str) -> Report {
    let report = {
        let session = LAST_SESSION
            .lock()
            .map_err(|_| "Отчёт сессии недоступен.")?;
        let (_, text) = session
            .as_ref()
            .filter(|(dir, _)| dir == &ctx.data)
            .ok_or("Сначала завершите замер игровой сессии в этом запуске приложения.")?;
        text.clone()
    };
    let fps = frames::read(csv, ctx)?;
    Ok(format!(
        "Отдельная запись FPS. Временные шкалы не синхронизированы.\n{fps}\nПоследняя игровая сессия\n{report}"
    ))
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
    if id == "session" && action == "merge" {
        return attach_frames(ctx, input);
    }
    if id == "session" && action == "frames" {
        return frames::read(input, ctx);
    }
    #[cfg(windows)]
    {
        match id {
            "session" if action != "gateways" => {
                let report = net::execute(id, action, input, ctx)?;
                if let Ok(mut entry) = LAST_SESSION.lock() {
                    *entry = Some((ctx.data.clone(), report.clone()));
                }
                Ok(report)
            }
            "network" | "lag" | "stability" | "session" | "traffic" => {
                net::execute(id, action, input, ctx)
            }
            "wifi" => wlan::report(action == "signal", ctx),
            "speed" => speed::measure(action == "full", ctx),
            "audio" if action == "devices" => audio::devices(),
            "screen" if action != "test" => devices::test(
                "patterns",
                match action {
                    "gradient" => "1",
                    "contrast" => "2",
                    _ => "3",
                },
                ctx,
            ),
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
    fn attached_frames_are_explicit_and_local_to_the_session() {
        let mut ctx = context();
        ctx.data = std::env::temp_dir();
        let csv = ctx
            .data
            .join(format!("live-frames-{}.csv", std::process::id()));
        let mut file = std::fs::File::create_new(&csv).unwrap();
        std::io::Write::write_all(&mut file, b"FrameTime\n20\n").unwrap();
        drop(file);
        *LAST_SESSION.lock().unwrap() = Some((ctx.data.clone(), "monitor-marker".into()));
        let path = csv.to_str().unwrap();
        let merged = run("session", "merge", path, &ctx);
        let only = run("session", "frames", path, &ctx);
        ctx.data.push("other");
        let other = run("session", "merge", path, &ctx);
        *LAST_SESSION.lock().unwrap() = None;
        std::fs::remove_file(csv).unwrap();
        let text = merged.unwrap();
        assert!(
            text.contains("monitor-marker")
                && text.contains("FPS 50.0")
                && text.contains("не синхронизированы")
        );
        assert!(!only.unwrap().contains("monitor-marker"));
        assert!(other.is_err());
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
