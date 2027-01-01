pub(crate) mod command;
mod files;
mod integrity;
mod inventory;
mod maintenance;
#[cfg(any(windows, test))]
mod smoke;
mod storage;
#[cfg(windows)]
pub use smoke::smoke;

use crate::api::{Action, Context, Report};
use std::sync::Mutex;

pub fn actions(id: &str) -> Vec<Action> {
    match id {
        "pc-health" => vec![
            ("health", "Проверить ПК", false),
            ("pc-export", "Сведения о ПК в CSV", true),
            ("drivers", "Проблемные устройства", false),
            ("errors", "Ошибки за 14 дней", false),
            ("sensors", "Датчики", false),
        ],
        "pc" => vec![
            ("summary", "Сводка", false),
            ("cpu", "Процессор", false),
            ("memory", "Память", false),
            ("board", "Плата и BIOS", false),
            ("gpu", "Видеокарты", false),
            ("disks", "Накопители", false),
            ("display", "Мониторы", false),
            ("audio", "Звук", false),
            ("network", "Сеть", false),
            ("windows", "Windows", false),
            ("processes", "Процессы", false),
            ("services", "Службы", false),
        ],
        "smart" => vec![
            ("smart", "Считать SMART", false),
            ("history", "История SMART", false),
            ("disks", "Тома и диски", false),
        ],
        "sensors" => vec![
            ("sensors", "Показания", false),
            ("sample", "Запись серии", false),
            ("observe", "Серия и CSV", true),
            ("trend", "Графики за 30 серий", false),
            ("history", "История", false),
            ("csv", "Экспорт CSV", true),
            ("limits", "Мои пороги", false),
            ("set-limit", "Задать порог", true),
            ("unset-limit", "Снять порог", true),
        ],
        "disk" => vec![
            ("disks", "Доступные диски", false),
            ("seq", "Последовательный тест", true),
            ("random", "Случайный 4 КиБ", true),
            ("all", "Полный тест", true),
            ("integrity", "Проверить целостность", true),
        ],
        "space" => vec![
            ("space", "Размер папок", false),
            ("largest", "Крупные файлы", false),
            ("disks", "Свободное место", false),
        ],
        "cleanup" | "duplicates" => {
            let mut list = if id == "cleanup" {
                vec![
                    ("temp", "Временные файлы", false),
                    ("shader", "Кэш графики", false),
                    ("windows", "Очистка Windows", true),
                ]
            } else {
                vec![("large", "От 1 МиБ", false), ("scan", "Все размеры", false)]
            };
            list.extend([
                ("move", "В карантин", true),
                ("held", "Карантин сеанса", false),
                ("restore", "Восстановить", true),
            ]);
            list
        }
        "software" => vec![
            ("software", "Установленные", false),
            ("inventory-export", "Программы в CSV", true),
            ("list", "Список WinGet", false),
            ("upgrades", "Обновления", false),
            ("upgrade", "Обновить пакеты", true),
            ("uninstall", "Удалить пакеты", true),
            ("leftovers", "Найти остатки", false),
            ("export", "Экспорт WinGet", true),
            ("apps", "Управление Windows", true),
        ],
        "drivers" => vec![
            ("devices", "Устройства", false),
            ("drivers", "Версии драйверов", false),
            ("inventory-export", "Драйверы в CSV", true),
            ("bad", "Проблемные", false),
            ("driverlog", "История", false),
            ("backup", "Сохранить драйверы", true),
            ("install", "Восстановить из INF", true),
            ("manager", "Диспетчер устройств", true),
            ("optional", "Обновления", true),
        ],
        "startup-basic" => {
            let mut list = vec![
                ("tray-status", "Автозапуск x2zapret", false),
                ("tray-on", "Запускать в трее", true),
                ("tray-connect", "В трее с подключением", true),
                ("tray-off", "Не запускать x2zapret", true),
            ];
            list.extend(actions("startup"));
            list
        }
        "startup" => vec![
            ("entries", "Программы", false),
            ("enable", "Включить", true),
            ("disable", "Отключить", true),
            ("tasks", "Задачи входа", false),
            ("delay", "Отложить на минуту", true),
            ("undelay", "Снять задержку", true),
            ("scheduler", "Планировщик", true),
            ("apps", "Автозагрузка Windows", true),
        ],
        "recovery" => vec![
            ("errors", "Ошибки", false),
            ("inventory-export", "Ошибки в CSV", true),
            ("bsod", "Сбои и BSOD", false),
            ("verify", "Проверить файлы", true),
            ("check", "Проверить образ", true),
            ("repair", "Восстановить образ", true),
            ("sfc", "Исправить файлы", true),
            ("point", "Защита системы", true),
            ("restore", "Восстановление", true),
            ("update", "Центр обновлений", true),
            ("events", "Журнал Windows", true),
        ],
        "timer" => vec![
            ("status", "Оставшееся время", false),
            ("shutdown", "Выключить", true),
            ("restart", "Перезагрузить", true),
            ("sleep", "Усыпить", true),
            ("cancel", "Отменить таймер", true),
        ],
        _ => vec![],
    }
}

pub fn hint(id: &str) -> &'static str {
    match id {
        "pc-health" => {
            "Проверка памяти, заряда, сети, дисков, автозагрузки, датчиков и системных ошибок. CSV содержит 12 разделов сведений о ПК без серийных номеров и сетевых адресов."
        }
        "pc" => {
            "Сведения Windows без серийных номеров и сетевых адресов. Необязательный фильтр по тексту строки."
        }
        "smart" => {
            "Счётчики Windows и SMART NVMe при поддержке контроллера. Локальная история последних 30 проверок. Поиск по модели или показателю."
        }
        "sensors" => {
            "Серия — 2–30 замеров с паузой 2 с. Порог задайте после замера, например Загрузка CPU > 85 или код < 20. Для снятия введите код. Графики можно искать по имени. Оповещения выводятся в отчёте."
        }
        "space" => {
            "Абсолютный путь к локальной папке или корню диска. Показаны 100 крупнейших элементов. Ссылки и облачные файлы пропускаются."
        }
        "disk" => {
            r"Для скорости введите папку или D:\Tests|256|5|1 (МиБ, секунды, проходы). Для целостности — папку или D:\Tests|64 (64, 256, 1024 МиБ). Нужен запас 1 ГиБ."
        }
        "cleanup" => {
            "Файлы старше 7 дней. После проверки введите номера через запятую. Перенос в карантин обратим до выхода. Для освобождения места откройте очистку Windows."
        }
        "duplicates" => {
            "Путь к личной папке. После сравнения SHA-256 введите номера через запятую, оставив одну копию. Возврат из карантина по номерам до выхода из программы."
        }
        "software" => {
            "Список и поиск по названию. Для изменений укажите до 10 точных ID WinGet через запятую. Экспорт JSON сохраняется в папке данных."
        }
        "drivers" => {
            "Поиск по названию. Для экспорта укажите существующую папку. Для восстановления нужен полный путь к одному доверенному INF."
        }
        "startup-basic" => {
            "При входе можно запустить только клиент или дополнительно подключить выбранный профиль. Для подключения требуются права администратора. Для других программ укажите код, для задержки — путь личной задачи."
        }
        "startup" => {
            r"Укажите код программы из списка. Задержка доступна для личной задачи с единственным триггером входа. Пример пути к задаче — \Моя задача."
        }
        "recovery" => {
            "События за 14 дней. Экспорт CSV может содержать личные данные из сообщений Windows. Команды SFC и DISM запускаются отдельно. Создайте точку восстановления в «Защите системы»."
        }
        "timer" => {
            "Введите минуты или часы и минуты (1:30). От одной минуты до семи дней. Задача Windows действует после выхода из приложения. Программы не закрываются принудительно."
        }
        _ => "",
    }
}

static OPERATION: Mutex<()> = Mutex::new(());
pub fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    let (_, _, change) = actions(id)
        .into_iter()
        .find(|a| a.0 == action)
        .ok_or("Неизвестное действие.")?;
    if change && !ctx.confirmed {
        return Err("Требуется подтверждение действия.".into());
    }
    check(ctx)?;
    if input.len() > 4096 || input.chars().any(|c| c.is_control()) {
        return Err("Некорректное поле ввода.".into());
    }
    let _guard = OPERATION
        .try_lock()
        .map_err(|_| "Дождитесь завершения предыдущей системной операции.")?;
    let input = input.trim();
    match (id, action) {
        (_, "pc-export" | "inventory-export") => inventory::export_report(id, ctx),
        ("disk", "integrity") => integrity::run(input, ctx),
        ("disk", "seq" | "random" | "all") => storage::benchmark(action, input, ctx),
        ("space", "space" | "largest")
        | ("cleanup", "temp" | "shader" | "move" | "restore" | "held")
        | ("duplicates", _) => files::run(id, action, input, ctx),
        ("timer", _) => maintenance::timer(action, input, ctx),
        ("startup-basic", "tray-on" | "tray-off" | "tray-status" | "tray-connect") => {
            maintenance::tray(action, ctx)
        }
        ("software", "list" | "upgrades" | "export" | "upgrade" | "uninstall" | "leftovers") => {
            maintenance::packages(action, input, ctx)
        }
        ("startup" | "startup-basic", "entries" | "enable" | "disable" | "delay" | "undelay") => {
            maintenance::startup(action, input, ctx)
        }
        ("drivers", "backup" | "install") => maintenance::drivers(action, input, ctx),
        ("sensors", _) => inventory::run(id, action, input, ctx),
        (_, _) if change => maintenance::utility(id, action, ctx),
        _ => inventory::run(id, action, input, ctx),
    }
}
fn check(ctx: &Context) -> Result<(), String> {
    if ctx.cancelled() {
        Err("Операция отменена.".into())
    } else {
        Ok(())
    }
}
fn io(e: std::io::Error) -> String {
    format!("Ошибка ввода-вывода: {e}")
}
fn stamp() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}
fn filtered(s: &str, search: &str) -> String {
    const LIMIT: usize = 2500;
    let needle = search.to_lowercase();
    let mut matches = s
        .lines()
        .filter(|l| needle.is_empty() || l.to_lowercase().contains(&needle));
    let mut out = matches.by_ref().take(LIMIT).collect::<Vec<_>>().join("\n");
    if matches.next().is_some() {
        out.push_str(&format!("\nПоказаны только первые {LIMIT} строк."));
    }
    if out.trim().is_empty() {
        "Совпадений нет.".into()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_warns_only_when_matching_lines_are_omitted() {
        let mut input = "Строка\n".repeat(2500);
        input.push_str("Другое\n");
        let exact = filtered(&input, "строка");
        assert_eq!(exact.lines().count(), 2500);
        assert!(exact.ends_with("Строка"));
        input.push_str("Строка 2501\n");
        let partial = filtered(&input, "строка");
        assert!(partial.starts_with(&exact));
        assert!(partial.ends_with("Показаны только первые 2500 строк."));
        assert_eq!(filtered(&input, "2501"), "Строка 2501");
    }
    #[test]
    fn leftovers_validation_reaches_the_correct_handler() {
        let ctx = Context {
            data: Default::default(),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        };
        assert!(
            run("software", "leftovers", "ab", &ctx)
                .unwrap_err()
                .contains("трёх символов")
        );
    }
    #[test]
    fn changes_always_require_explicit_confirmation() {
        let ctx = Context {
            data: Default::default(),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        };
        for id in [
            "pc-health",
            "pc",
            "smart",
            "sensors",
            "disk",
            "space",
            "duplicates",
            "cleanup",
            "software",
            "drivers",
            "startup",
            "startup-basic",
            "recovery",
            "timer",
        ] {
            let entries = actions(id);
            assert!(!entries.is_empty() && entries.len() <= 12 && !hint(id).is_empty());
            for (key, _, changing) in entries {
                if changing {
                    assert!(
                        run(id, key, "", &ctx)
                            .unwrap_err()
                            .contains("подтверждение")
                    );
                }
            }
        }
        assert!(run("timer", "unknown", "0", &ctx).is_err());
        ctx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(
            run("timer", "status", "", &ctx)
                .unwrap_err()
                .contains("отменена")
        );
    }
}
