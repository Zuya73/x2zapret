pub mod jump;
use crate::api::{Action, Context, Report};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Host {
    Page,
    Classic,
    Workspace,
    System,
    Live,
    Maintenance,
    Support,
    LoadTest,
    Gpu,
    Miner,
    Health,
    Timeline,
    Bench,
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
        terms: "главная подключение старт",
    },
    Entry {
        id: "Tests",
        title: "Автоподбор",
        category: "Клиент",
        host: Host::Page,
        terms: "авто подбор автоматически подобрать тест профилей",
    },
    Entry {
        id: "Strategies",
        title: "Профили",
        category: "Клиент",
        host: Host::Page,
        terms: "профиль выбор стратегии стратегия",
    },
    Entry {
        id: "Diagnostics",
        title: "Диагностика подключения",
        category: "Клиент",
        host: Host::Page,
        terms: "соединение доступ проверка подключения",
    },
    Entry {
        id: "Settings",
        title: "Настройки",
        category: "Клиент",
        host: Host::Page,
        terms: "тема оформление автозапуск светлая тёмная трей параметры опции конфигурация интерфейс",
    },
    Entry {
        id: "Logs",
        title: "Журнал",
        category: "История",
        host: Host::Page,
        terms: "лог ошибки логи журнал событий клиента",
    },
    Entry {
        id: "notifications",
        title: "Уведомления",
        category: "История",
        host: Host::Workspace,
        terms: "события история оповещения сообщения уведомление",
    },
    Entry {
        id: "dashboard",
        title: "Настроить обзор",
        category: "Клиент",
        host: Host::Workspace,
        terms: "виджеты карточки виджет панель обзор экран",
    },
    Entry {
        id: "compact",
        title: "Мини-окно",
        category: "Клиент",
        host: Host::Workspace,
        terms: "компактный режим поверх окон мини окно всех закрепить",
    },
    Entry {
        id: "welcome",
        title: "Быстрая настройка",
        category: "Клиент",
        host: Host::Workspace,
        terms: "первый запуск мастер старт настройка",
    },
    Entry {
        id: "updates",
        title: "Центр обновлений",
        category: "Клиент",
        host: Host::Maintenance,
        terms: "откат версия бета обновить обновления клиента update релиз апдейт скачать установщик setup installer zip",
    },
    Entry {
        id: "backups",
        title: "Резервные копии",
        category: "Клиент",
        host: Host::Maintenance,
        terms: "backup бэкап импорт экспорт списков восстановление резервная копия бекап восстановить настройки",
    },
    Entry {
        id: "pc-health",
        title: "Диагностика ПК",
        category: "Диагностика",
        host: Host::System,
        terms: "проверка компьютера батарея пк диагностика системы аккумулятор состояние",
    },
    Entry {
        id: "loadtest",
        title: "Нагрузочные тесты CPU и RAM",
        category: "Диагностика",
        host: Host::LoadTest,
        terms: "процессор TM5 TestMem5 тестмем OCCT ошибки DDR3 DDR4 DDR5 оперативная память озу цп стресс тест стабильность нагрузка процессора проц цпу cpu stress стресс-тест нагрузочный стрессовый оперативка оперативки оперативной памяти ram ддр ддр3 ддр4 ддр5 проверка проверить разгон матрицы кеш кэша потоки",
    },
    Entry {
        id: "gpu-test",
        title: "Проверка видеокарты GPU",
        category: "Диагностика",
        host: Host::Gpu,
        terms: "FurMark фурмарк 3D FPS стресс блок питания CPU GPU VRAM видеопамять графика гпу видеочип тест нагрузка стабильность вычисления direct3d видеокарта видео карта видеокарте видюха видеопамяти видеоускоритель 3д стресс-тест бп питание бублик stress проверить",
    },
    Entry {
        id: "miner",
        title: "Поиск признаков майнинга",
        category: "Диагностика",
        host: Host::Miner,
        terms: "майнеры скрытый майнер miner mining нагрузка подозрительные процессы defender защитник подписи фоновые программы история нагрузки майнинг майнера майнеров скрытые скрытого скрытых вирус антивирус проверка процессов",
    },
    Entry {
        id: "health",
        title: "Экспресс-диагностика ПК",
        category: "Диагностика",
        host: Host::Health,
        terms: "загрузка Windows медленный старт SMART износ SSD история автозагрузка сценарии фоновые программы быстрый анализ диагностика компьютера медленно загружается виндовс запуск винда ресурс диска",
    },
    Entry {
        id: "timeline",
        title: "Регистратор фризов и вылетов",
        category: "Игровые",
        host: Host::Timeline,
        terms: "лагает фризы fps presentmon кадры игра вылеты сбои разгон стабильность недели WHEA задержки события история фриз лаг вылет вылетов игры регистратор сбой запись зависание",
    },
    Entry {
        id: "bench",
        title: "Сравнение тестов",
        category: "Диагностика",
        host: Host::Bench,
        terms: "история измерения до после и отчёт техподдержка поддержка CPU RAM GPU VRAM замеры результат результаты сравнить бенчмарк поддержки",
    },
    Entry {
        id: "lag",
        title: "Почему лагает",
        category: "Диагностика",
        host: Host::Live,
        terms: "пинг лаги потери лагают тормозит задержки интернет пакетов",
    },
    Entry {
        id: "pc",
        title: "Сведения о ПК",
        category: "Оборудование",
        host: Host::Classic,
        terms: "характеристики процессор память видеокарта плата spd bios компьютер железо комплектация информация системе пк конфигурация материнская материнка видеокарты",
    },
    Entry {
        id: "sensors",
        title: "Датчики и графики",
        category: "Оборудование",
        host: Host::Classic,
        terms: "температура перегрев вентиляторы частота мониторинг cpu gpu вольтаж датчик температур температуры процессора видеокарты нагрев градусов обороты кулер троттлинг temp temperature sensor",
    },
    Entry {
        id: "drivers",
        title: "Драйверы",
        category: "Оборудование",
        host: Host::System,
        terms: "устройства драйвера драйвер driver оборудование",
    },
    Entry {
        id: "network",
        title: "Диагностика сети и DNS",
        category: "Сеть",
        host: Host::Classic,
        terms: "интернет маршрут сброс днс трассировка пинг ping ip сетевые настройки проверка сети",
    },
    Entry {
        id: "stability",
        title: "Стабильность и джиттер",
        category: "Сеть",
        host: Host::Live,
        terms: "потери обрывы пинг задержка jitter ping обрыв соединения потеря пакетов",
    },
    Entry {
        id: "traffic",
        title: "Трафик адаптеров",
        category: "Сеть",
        host: Host::Live,
        terms: "программы интернет байты потребление интернета расход сети адаптер",
    },
    Entry {
        id: "wifi",
        title: "Состояние Wi-Fi",
        category: "Сеть",
        host: Host::Live,
        terms: "вайфай wifi сигнал канал вай фай беспроводная сеть wi fi wlan вайфая",
    },
    Entry {
        id: "speed",
        title: "Скорость интернета",
        category: "Сеть",
        host: Host::Live,
        terms: "загрузка отдача speedtest спидтест замер скорости сети тест интернета speed test скачивание",
    },
    Entry {
        id: "smart",
        title: "Состояние дисков SMART",
        category: "Накопители",
        host: Host::System,
        terms: "ssd hdd износ здоровье диск диска диски смарт ресурс накопителя ссд хдд nvme состояние жесткий",
    },
    Entry {
        id: "disk",
        title: "Скорость диска",
        category: "Накопители",
        host: Host::Classic,
        terms: "стресс нагрузка целостность чтение запись тест ssd hdd benchmark диск дисков накопитель накопителя nvme ссд хдд diskspd iops бенчмарк",
    },
    Entry {
        id: "space",
        title: "Занятое место",
        category: "Накопители",
        host: Host::Classic,
        terms: "большие файлы папки размер очистка место диске диск объем поиск файлов папок",
    },
    Entry {
        id: "startup-basic",
        title: "Программы при запуске",
        category: "Система",
        host: Host::Classic,
        terms: "автозагрузка автозапуск программы запуске старт windows",
    },
    Entry {
        id: "startup",
        title: "Проверка автозагрузки",
        category: "Система",
        host: Host::System,
        terms: "задачи запуск автозагрузка автозагрузку планировщик задач",
    },
    Entry {
        id: "timer",
        title: "Таймер выключения",
        category: "Система",
        host: Host::Classic,
        terms: "сон перезагрузка выключить компьютер спящий режим таймер отключения shutdown",
    },
    Entry {
        id: "recovery",
        title: "Восстановление Windows",
        category: "Система",
        host: Host::System,
        terms: "ошибки dism sfc bsod синий экран винда виндовс восстановить система ремонт проверка файлов",
    },
    Entry {
        id: "software",
        title: "Программы и WinGet",
        category: "Программы",
        host: Host::System,
        terms: "обновить удалить приложения программы приложение установка обновление программ пакеты",
    },
    Entry {
        id: "cleanup",
        title: "Временные файлы",
        category: "Очистка",
        host: Host::System,
        terms: "мусор кэш кеш очистить очистка удаление временных файлов temp",
    },
    Entry {
        id: "duplicates",
        title: "Поиск дубликатов",
        category: "Очистка",
        host: Host::System,
        terms: "одинаковые копии файлы дубли дубликаты копия повторяющиеся",
    },
    Entry {
        id: "session",
        title: "Игровая сессия",
        category: "Игровые",
        host: Host::Live,
        terms: "кадры fps фпс presentmon игра игры частота кадров frametime csv",
    },
    Entry {
        id: "keyboard",
        title: "Тест клавиатуры",
        category: "Игровые",
        host: Host::Live,
        terms: "клавиши задержка ввода клавиатура клава кнопки клавиш ввод",
    },
    Entry {
        id: "mouse",
        title: "Тест мыши",
        category: "Игровые",
        host: Host::Live,
        terms: "клик частота задержка ввода мышь мышка мышки колесо кнопки отклик polling",
    },
    Entry {
        id: "screen",
        title: "Тест монитора",
        category: "Игровые",
        host: Host::Live,
        terms: "битые битых пиксели экран градиент резкость контраст монитор дисплей экрана пиксель пикселей матрица display",
    },
    Entry {
        id: "audio",
        title: "Тест звука",
        category: "Игровые",
        host: Host::Live,
        terms: "микрофон наушники стерео звук микрофона микро динамики колонки гарнитура",
    },
    Entry {
        id: "gamepad",
        title: "Тест геймпада",
        category: "Игровые",
        host: Host::Live,
        terms: "дрейф стики контроллер геймпад джойстик джойстика xbox xinput кнопки",
    },
    Entry {
        id: "support",
        title: "Обслуживание сети",
        category: "Сеть",
        host: Host::Support,
        terms: "кэш Discord IPSet hosts Flowseal временные метки TCP обслуживание сети очистка дискорд хостс",
    },
];

mod search;
pub use search::search;

pub fn find(id: &str) -> Option<&'static Entry> {
    ALL.iter().find(|e| e.id == id)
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
        Host::Health => Some(Module {
            actions: crate::health::actions,
            hint: crate::health::hint,
            run: crate::health::run,
        }),
        Host::Timeline => Some(Module {
            actions: crate::timeline::actions,
            hint: crate::timeline::hint,
            run: crate::timeline::run,
        }),
        Host::Bench => Some(Module {
            actions: crate::bench::actions,
            hint: crate::bench::hint,
            run: crate::bench::run,
        }),
        Host::LoadTest => Some(Module {
            actions: crate::loadtest::actions,
            hint: crate::loadtest::hint,
            run: crate::loadtest::run,
        }),
        Host::Gpu => Some(Module {
            actions: crate::gpu::actions,
            hint: crate::gpu::hint,
            run: crate::gpu::run,
        }),
        Host::Miner => Some(Module {
            actions: crate::miner::actions,
            hint: crate::miner::hint,
            run: crate::miner::run,
        }),
        Host::Support => Some(Module {
            actions: crate::support::actions,
            hint: crate::support::hint,
            run: crate::support::run,
        }),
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
    dispatch_with(id, key, input, ctx, &crate::stress::Options::default())
}
pub fn dispatch_with(
    id: &str,
    key: &str,
    input: &str,
    ctx: &Context,
    options: &crate::stress::Options,
) -> Report {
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
    if matches!(id, "gpu-test" | "loadtest") && confirm {
        return crate::stress::run(id, key, input, ctx, options);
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
        assert_eq!(ids.len(), 45);
    }
    #[test]
    fn search_and_stars() {
        for (q, id) in [
            ("ТЕМНАЯ", "Settings"),
            ("вайфай", "wifi"),
            ("температура gpu", "sensors"),
            ("ФПС", "session"),
            ("майнер", "miner"),
            ("стресс CPU", "loadtest"),
            ("оперативная память тест", "loadtest"),
            ("GPU стресс", "gpu-test"),
            ("стресс диск", "disk"),
            ("DDR5", "loadtest"),
            ("DDR3", "loadtest"),
            ("ddr4", "loadtest"),
            ("VRAM", "gpu-test"),
            ("whea", "timeline"),
            ("износ ssd история", "health"),
            ("техподдержка", "bench"),
            ("скачать установщик", "updates"),
            ("setup", "updates"),
        ] {
            assert_eq!(search(q, "", &[])[0].id, id)
        }
        assert_eq!(search("", "Избранное", &["space".into()]).len(), 1);
        assert!(search("Wi-Fi", "Система", &[]).is_empty());
    }
}

/// Exercise the routing and cancellation contract without invoking any operating-system action.
pub fn verify_contract(ctx: &Context) -> Result<serde_json::Value, String> {
    let guard = Context {
        data: ctx.data.clone(),
        bundle: ctx.bundle.clone(),
        confirmed: false,
        cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true)),
    };
    let mut rows = std::collections::BTreeMap::new();
    let mut count = 0;
    let mut protected = 0;
    for entry in ALL {
        let Some(m) = module(entry.id) else { continue };
        let mut keys = vec![];
        for (key, label, changes) in (m.actions)(entry.id) {
            if label.is_empty() || keys.contains(&key) {
                return Err(format!("Некорректная команда {key}"));
            }
            keys.push(key);
            let expected = if changes {
                "Требуется подтверждение"
            } else {
                "Отменено"
            };
            let rejection = dispatch(entry.id, key, "", &guard);
            if rejection.as_ref().err().map(String::as_str) != Some(expected) {
                return Err(format!("Ошибка маршрута {}/{key}", entry.id));
            }
            if changes {
                protected += 1;
            }
            count += 1;
        }
        rows.insert(entry.id, keys);
    }
    Ok(serde_json::json!({"routed":count,"confirmationRequired":protected,"guardChecks":rows}))
}
#[cfg(test)]
mod coverage {
    use super::*;
    #[test]
    fn every_route_rejects_cancelled_or_unconfirmed() {
        let ctx = Context {
            data: Default::default(),
            bundle: Default::default(),
            confirmed: false,
            cancel: Default::default(),
        };
        let report = verify_contract(&ctx).unwrap();
        assert!(report["routed"].as_u64().unwrap() > 100);
        assert_eq!(report["guardChecks"].as_object().unwrap().len(), 35);
    }
    #[test]
    fn search_categories_and_localization() {
        for e in ALL {
            assert!(
                search(e.title, e.category, &[])
                    .iter()
                    .any(|v| v.id == e.id),
                "{}",
                e.id
            );
            assert_eq!(search("", "Избранное", &[e.id.into()])[0].id, e.id);
        }
    }
}
