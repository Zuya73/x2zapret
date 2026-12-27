use crate::api::{Action, Context, Report};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Host {
    Page,
    Classic,
    Workspace,
    System,
    Live,
    Maintenance,
}

#[derive(Debug, Clone, Copy)]
pub struct Entry {
    pub id: &'static str,
    pub title: &'static str,
    pub category: &'static str,
    pub host: Host,
    pub terms: &'static str,
}
pub const ALL: &[Entry] = &[
    Entry {
        id: "Home",
        title: "Обзор",
        category: "Клиент",
        host: Host::Page,
        terms: "главная подключение",
    },
    Entry {
        id: "Tests",
        title: "Автоподбор",
        category: "Клиент",
        host: Host::Page,
        terms: "",
    },
    Entry {
        id: "Strategies",
        title: "Профили",
        category: "Клиент",
        host: Host::Page,
        terms: "",
    },
    Entry {
        id: "Diagnostics",
        title: "Диагностика подключения",
        category: "Клиент",
        host: Host::Page,
        terms: "",
    },
    Entry {
        id: "Settings",
        title: "Настройки",
        category: "Клиент",
        host: Host::Page,
        terms: "тема оформление автозапуск светлая тёмная трей",
    },
    Entry {
        id: "Logs",
        title: "Журнал",
        category: "История",
        host: Host::Page,
        terms: "лог ошибки",
    },
    Entry {
        id: "notifications",
        title: "Уведомления",
        category: "История",
        host: Host::Workspace,
        terms: "события история",
    },
    Entry {
        id: "dashboard",
        title: "Настроить обзор",
        category: "Клиент",
        host: Host::Workspace,
        terms: "виджеты карточки",
    },
    Entry {
        id: "compact",
        title: "Мини-окно",
        category: "Клиент",
        host: Host::Workspace,
        terms: "компактный режим поверх окон",
    },
    Entry {
        id: "welcome",
        title: "Быстрая настройка",
        category: "Клиент",
        host: Host::Workspace,
        terms: "первый запуск",
    },
    Entry {
        id: "updates",
        title: "Центр обновлений",
        category: "Клиент",
        host: Host::Maintenance,
        terms: "откат версия бета",
    },
    Entry {
        id: "backups",
        title: "Резервные копии",
        category: "Клиент",
        host: Host::Maintenance,
        terms: "backup бэкап импорт экспорт списков восстановление",
    },
    Entry {
        id: "pc-health",
        title: "Диагностика ПК",
        category: "Диагностика",
        host: Host::System,
        terms: "проверка компьютера батарея",
    },
    Entry {
        id: "lag",
        title: "Почему лагает",
        category: "Диагностика",
        host: Host::Live,
        terms: "пинг лаги потери",
    },
    Entry {
        id: "pc",
        title: "Сведения о ПК",
        category: "Оборудование",
        host: Host::Classic,
        terms: "характеристики процессор память видеокарта плата spd bios",
    },
    Entry {
        id: "sensors",
        title: "Датчики и графики",
        category: "Оборудование",
        host: Host::Classic,
        terms: "температура перегрев вентиляторы частота мониторинг cpu gpu вольтаж",
    },
    Entry {
        id: "drivers",
        title: "Драйверы",
        category: "Оборудование",
        host: Host::System,
        terms: "устройства",
    },
    Entry {
        id: "network",
        title: "Диагностика сети и DNS",
        category: "Сеть",
        host: Host::Classic,
        terms: "интернет маршрут сброс",
    },
    Entry {
        id: "stability",
        title: "Стабильность и джиттер",
        category: "Сеть",
        host: Host::Live,
        terms: "потери обрывы пинг задержка",
    },
    Entry {
        id: "traffic",
        title: "Трафик адаптеров",
        category: "Сеть",
        host: Host::Live,
        terms: "программы интернет байты",
    },
    Entry {
        id: "wifi",
        title: "Состояние Wi-Fi",
        category: "Сеть",
        host: Host::Live,
        terms: "вайфай wifi сигнал канал",
    },
    Entry {
        id: "speed",
        title: "Скорость интернета",
        category: "Сеть",
        host: Host::Live,
        terms: "загрузка отдача speedtest спидтест",
    },
    Entry {
        id: "smart",
        title: "Состояние дисков SMART",
        category: "Накопители",
        host: Host::System,
        terms: "ssd hdd износ здоровье",
    },
    Entry {
        id: "disk",
        title: "Скорость диска",
        category: "Накопители",
        host: Host::Classic,
        terms: "тест ssd hdd benchmark",
    },
    Entry {
        id: "space",
        title: "Занятое место",
        category: "Накопители",
        host: Host::Classic,
        terms: "большие файлы папки размер очистка",
    },
    Entry {
        id: "startup-basic",
        title: "Программы при запуске",
        category: "Система",
        host: Host::Classic,
        terms: "автозагрузка",
    },
    Entry {
        id: "startup",
        title: "Проверка автозагрузки",
        category: "Система",
        host: Host::System,
        terms: "задачи запуск",
    },
    Entry {
        id: "timer",
        title: "Таймер выключения",
        category: "Система",
        host: Host::Classic,
        terms: "сон перезагрузка",
    },
    Entry {
        id: "recovery",
        title: "Восстановление Windows",
        category: "Система",
        host: Host::System,
        terms: "ошибки dism sfc bsod синий экран",
    },
    Entry {
        id: "software",
        title: "Программы и WinGet",
        category: "Программы",
        host: Host::System,
        terms: "обновить удалить приложения",
    },
    Entry {
        id: "cleanup",
        title: "Временные файлы",
        category: "Очистка",
        host: Host::System,
        terms: "мусор кэш кеш",
    },
    Entry {
        id: "duplicates",
        title: "Поиск дубликатов",
        category: "Очистка",
        host: Host::System,
        terms: "одинаковые копии файлы",
    },
    Entry {
        id: "session",
        title: "Игровая сессия",
        category: "Игровые",
        host: Host::Live,
        terms: "кадры fps фпс presentmon",
    },
    Entry {
        id: "keyboard",
        title: "Тест клавиатуры",
        category: "Игровые",
        host: Host::Live,
        terms: "клавиши",
    },
    Entry {
        id: "mouse",
        title: "Тест мыши",
        category: "Игровые",
        host: Host::Live,
        terms: "клик частота",
    },
    Entry {
        id: "screen",
        title: "Тест монитора",
        category: "Игровые",
        host: Host::Live,
        terms: "битые пиксели экран",
    },
    Entry {
        id: "audio",
        title: "Тест звука",
        category: "Игровые",
        host: Host::Live,
        terms: "микрофон наушники стерео",
    },
    Entry {
        id: "gamepad",
        title: "Тест геймпада",
        category: "Игровые",
        host: Host::Live,
        terms: "дрейф стики контроллер",
    },
];

fn fold(text: &str) -> String {
    text.to_lowercase().replace('ё', "е").replace('-', "")
}
pub fn find(id: &str) -> Option<&'static Entry> {
    ALL.iter().find(|e| e.id == id)
}
pub fn search(query: &str, category: &str, stars: &[String]) -> Vec<&'static Entry> {
    let q = fold(query);
    let mut hits: Vec<_> = ALL
        .iter()
        .filter(|e| {
            if !category.is_empty()
                && category != e.category
                && !(category == "Избранное" && stars.iter().any(|id| id == e.id))
            {
                return false;
            }
            let index = fold(&format!("{} {} {} {}", e.title, e.category, e.terms, e.id));
            q.split_whitespace().all(|w| index.contains(w))
        })
        .collect();
    hits.sort_by_key(|e| {
        (
            !fold(e.title).starts_with(q.trim()),
            !stars.iter().any(|s| s == e.id),
        )
    });
    hits
}

#[derive(Clone, Copy)]
pub struct Module {
    pub actions: fn(&str) -> Vec<Action>,
    pub hint: fn(&str) -> &'static str,
    pub run: fn(&str, &str, &str, &Context) -> Report,
}
pub fn module(id: &str) -> Option<Module> {
    use crate::{live, maintenance, system};
    match find(id)?.host {
        Host::Live => Some(Module {
            actions: live::actions,
            hint: live::hint,
            run: live::run,
        }),
        Host::Classic if id == "network" => Some(Module {
            actions: live::actions,
            hint: live::hint,
            run: live::run,
        }),
        Host::Classic | Host::System => Some(Module {
            actions: system::actions,
            hint: system::hint,
            run: system::run,
        }),
        Host::Maintenance => Some(Module {
            actions: maintenance::actions,
            hint: maintenance::hint,
            run: maintenance::run,
        }),
        _ => None,
    }
}
pub fn dispatch(id: &str, key: &str, input: &str, ctx: &Context) -> Report {
    let module = module(id).ok_or("Неизвестный раздел")?;
    let (_, _, confirm) = (module.actions)(id)
        .into_iter()
        .find(|a| a.0 == key)
        .ok_or("Действие недоступно")?;
    if confirm && !ctx.confirmed {
        return Err("Требуется подтверждение".into());
    }
    if ctx.cancelled() {
        return Err("Отменено".into());
    }
    (module.run)(id, key, input, ctx)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn routes() {
        let mut ids = std::collections::BTreeSet::new();
        for e in ALL {
            assert!(ids.insert(e.id));
            if let Some(m) = module(e.id) {
                let actions = (m.actions)(e.id);
                assert!(
                    !actions.is_empty() && actions.len() <= 12,
                    "{} {}",
                    e.id,
                    actions.len()
                );
                let mut keys = std::collections::BTreeSet::new();
                for (k, label, _) in actions {
                    assert!(keys.insert(k) && !label.is_empty(), "{}/{}", e.id, k);
                }
                assert!(!(m.hint)(e.id).is_empty(), "{}", e.id);
            }
        }
        assert_eq!(ids.len(), 38);
    }
    #[test]
    fn search_and_stars() {
        for (q, id) in [
            ("ТЕМНАЯ", "Settings"),
            ("вайфай", "wifi"),
            ("температура gpu", "sensors"),
            ("ФПС", "session"),
        ] {
            assert_eq!(search(q, "", &[])[0].id, id)
        }
        assert_eq!(search("", "Избранное", &["space".into()]).len(), 1);
        assert!(search("Wi-Fi", "Система", &[]).is_empty());
    }
}
