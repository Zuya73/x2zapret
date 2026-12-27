//! Stable public catalog contract. Keep the fixture independent of the current
//! catalog so removed pages, aliases and category changes trigger a regression.
use std::collections::BTreeSet;
use x2zapret_rust::catalog::{Host, find, module, search};

// ID, original title, category, handler family, search keywords.
#[rustfmt::skip]
const BASELINE: [(&str, &str, &str, Host, &str); 38] = [
    ("Home", "Обзор", "Клиент", Host::Page, "главная подключение"),
    ("Tests", "Автоподбор", "Клиент", Host::Page, ""),
    ("Strategies", "Профили", "Клиент", Host::Page, ""),
    ("Diagnostics", "Диагностика подключения", "Клиент", Host::Page, ""),
    ("Settings", "Настройки", "Клиент", Host::Page, "тема оформление автозапуск светлая тёмная трей"),
    ("Logs", "Журнал", "История", Host::Page, "лог ошибки"),
    ("notifications", "Уведомления", "История", Host::Workspace, "события история"),
    ("dashboard", "Настроить обзор", "Клиент", Host::Workspace, "виджеты карточки"),
    ("compact", "Мини-окно", "Клиент", Host::Workspace, "компактный режим поверх окон"),
    ("welcome", "Быстрая настройка", "Клиент", Host::Workspace, "первый запуск"),
    ("updates", "Центр обновлений", "Клиент", Host::Maintenance, "откат версия бета"),
    ("backups", "Резервные копии", "Клиент", Host::Maintenance, "backup бэкап импорт экспорт списков восстановление"),
    ("pc-health", "Диагностика ПК", "Диагностика", Host::System, "проверка компьютера батарея"),
    ("lag", "Почему лагает", "Диагностика", Host::Live, "пинг лаги потери"),
    ("pc", "Сведения о ПК", "Оборудование", Host::Classic, "характеристики процессор память видеокарта плата spd bios"),
    ("sensors", "Датчики и графики", "Оборудование", Host::Classic, "температура перегрев вентиляторы частота мониторинг cpu gpu вольтаж"),
    ("drivers", "Драйверы", "Оборудование", Host::System, "устройства"),
    ("network", "Диагностика сети и DNS", "Сеть", Host::Classic, "интернет маршрут сброс"),
    ("stability", "Стабильность и джиттер", "Сеть", Host::Live, "потери обрывы пинг задержка"),
    ("traffic", "Трафик адаптеров", "Сеть", Host::Live, "программы интернет байты"),
    ("wifi", "Состояние Wi-Fi", "Сеть", Host::Live, "вайфай wifi сигнал канал"),
    ("speed", "Скорость интернета", "Сеть", Host::Live, "загрузка отдача speedtest спидтест"),
    ("smart", "Состояние дисков SMART", "Накопители", Host::System, "ssd hdd износ здоровье"),
    ("disk", "Скорость диска", "Накопители", Host::Classic, "тест ssd hdd benchmark"),
    ("space", "Занятое место", "Накопители", Host::Classic, "большие файлы папки размер очистка"),
    ("startup-basic", "Программы при запуске", "Система", Host::Classic, "автозагрузка"),
    ("startup", "Проверка автозагрузки", "Система", Host::System, "задачи запуск"),
    ("timer", "Таймер выключения", "Система", Host::Classic, "сон перезагрузка"),
    ("recovery", "Восстановление Windows", "Система", Host::System, "ошибки dism sfc bsod синий экран"),
    ("software", "Программы и WinGet", "Программы", Host::System, "обновить удалить приложения"),
    ("cleanup", "Временные файлы", "Очистка", Host::System, "мусор кэш кеш"),
    ("duplicates", "Поиск дубликатов", "Очистка", Host::System, "одинаковые копии файлы"),
    ("session", "Игровая сессия", "Игровые", Host::Live, "кадры fps фпс presentmon"),
    ("keyboard", "Тест клавиатуры", "Игровые", Host::Live, "клавиши"),
    ("mouse", "Тест мыши", "Игровые", Host::Live, "клик частота"),
    ("screen", "Тест монитора", "Игровые", Host::Live, "битые пиксели экран"),
    ("audio", "Тест звука", "Игровые", Host::Live, "микрофон наушники стерео"),
    ("gamepad", "Тест геймпада", "Игровые", Host::Live, "дрейф стики контроллер"),
];

#[test]
fn legacy_pages_keep_their_search_terms_favorites_and_handlers() {
    let mut ids = BTreeSet::new();
    let mut keywords = 0;
    for (id, title, category, host, terms) in BASELINE {
        assert!(ids.insert(id), "Duplicate legacy ID {id}");
        let entry = find(id).unwrap_or_else(|| panic!("Missing legacy page {id}"));
        assert_eq!(entry.id, id);
        assert_eq!(entry.category, category, "{id}");
        assert_eq!(entry.host, host, "{id}");
        assert_eq!(
            module(id).is_some(),
            !matches!(host, Host::Page | Host::Workspace),
            "{id}"
        );
        keywords += terms.split_whitespace().count();
        for query in std::iter::once(title).chain(terms.split_whitespace()) {
            assert!(
                search(query, category, &[]).iter().any(|e| e.id == id),
                "{id}: {query}"
            );
        }
        let favorite = search("", "Избранное", &[id.to_string()]);
        assert_eq!(favorite.len(), 1, "{id}");
        assert_eq!(favorite[0].id, id);
    }
    assert_eq!(keywords, 118, "Review changes to the original search terms");
}
