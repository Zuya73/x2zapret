use super::*;
use windows_sys::Win32::{
    Storage::FileSystem::GetDiskFreeSpaceExW,
    System::{
        SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};
pub(super) const CARDS: [(&str, &str, &str, &str); 6] = [
    ("quick", "Автоподбор профиля", "Tests", "\u{e945}"),
    (
        "profile",
        "Диагностика подключения",
        "Diagnostics",
        "\u{e9d9}",
    ),
    ("telegram", "Telegram Desktop", "Settings", "\u{e724}"),
    ("live", "Мониторинг ПК", "sensors", "\u{e9d2}"),
    ("drives", "Свободное место", "space", "\u{eda2}"),
    ("favorites", "Избранные инструменты", "Tools", "\u{e734}"),
];
pub(super) const CHANNELS: [&str; 6] = [
    "Ошибки",
    "Обновления",
    "Датчики",
    "Накопители",
    "Инструменты",
    "Резервные копии",
];
pub(super) fn clock() -> String {
    let mut t = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut t) };
    format!("{:02}:{:02}:{:02}", t.wHour, t.wMinute, t.wSecond)
}
pub(super) fn load(data: &std::path::Path) -> Layout {
    let mut l = Layout::load(data);
    let mut seen = std::collections::BTreeSet::new();
    l.visible_cards
        .retain(|v| CARDS.iter().any(|c| c.0 == v) && seen.insert(v.clone()));
    if l.visible_cards.is_empty() {
        l.visible_cards = vec!["quick".into(), "profile".into(), "telegram".into()];
    }
    l
}
#[derive(Default)]
pub(super) struct Metrics {
    prev: Option<(u64, u64)>,
    stamp: Option<Instant>,
    live: String,
    storage: String,
}
impl Metrics {
    fn sample(&mut self, live: bool, drives: bool) -> bool {
        let mut changed = false;
        unsafe {
            if drives
                && self
                    .stamp
                    .is_none_or(|t| t.elapsed() > Duration::from_secs(30))
            {
                self.stamp = Some(Instant::now());
                let mut free = 0;
                let mut total = 0;
                let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
                let storage = if GetDiskFreeSpaceExW(
                    wide(&format!("{drive}\\")).as_ptr(),
                    &mut free,
                    &mut total,
                    null_mut(),
                ) != 0
                {
                    format!("{drive}  ·  свободно {} из {} ГиБ", free >> 30, total >> 30)
                } else {
                    "Нет данных о системном диске".into()
                };
                changed = storage != self.storage;
                self.storage = storage;
            }
            if !live {
                // Don't average the first sample after returning over the entire
                // time spent on a different dashboard page or in the tray.
                self.prev = None;
                return changed;
            }
            let mut mem = MEMORYSTATUSEX {
                dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            let mut idle = FILETIME::default();
            let mut kernel = idle;
            let mut user = idle;
            let value = |v: FILETIME| ((v.dwHighDateTime as u64) << 32) | v.dwLowDateTime as u64;
            if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0
                && GlobalMemoryStatusEx(&mut mem) != 0
            {
                let total = value(kernel) + value(user);
                let cpu = self.prev.and_then(|(old, i)| {
                    let delta = total.checked_sub(old)?;
                    let busy = delta.saturating_sub(value(idle).saturating_sub(i));
                    (delta > 0).then(|| format!("{}%", (100. * busy as f64 / delta as f64).round()))
                });
                self.prev = Some((total, value(idle)));
                let text = format!(
                    "CPU  {}     ·     ОЗУ  {}%\nОткрыть датчики и графики",
                    cpu.unwrap_or_else(|| "…".into()),
                    mem.dwMemoryLoad
                );
                changed |= text != self.live;
                self.live = text;
            }
        }
        changed
    }
}
impl App {
    pub(super) fn refresh_metrics(&mut self) {
        if self.page != "Home"
            || unsafe { IsWindowVisible(self.hwnd) == 0 || IsIconic(self.hwnd) != 0 }
        {
            self.metrics.prev = None;
            return;
        }
        let cards = &self.layout.visible_cards;
        let start = self.offset.min(cards.len());
        let visible = &cards[start..(start + self.rows()).min(cards.len())];
        let live = visible.iter().any(|v| v == "live");
        let drives = visible.iter().any(|v| v == "drives");
        if self.metrics.sample(live, drives) {
            self.dirty();
        }
    }
    pub(super) fn cards(&self, c: &mut Canvas, x: i32, width: i32, h: i32) {
        let Style {
            card,
            line,
            raised,
            ink,
            muted,
            ..
        } = c.style;
        let keys = &self.layout.visible_cards;
        let columns = self.rows();
        let pages = keys.len().div_ceil(columns);
        let y = if h < 670 { 346 } else { 382 };
        let count = (keys.len().saturating_sub(self.offset)).min(columns).max(1);
        let col = (width + 12) / count as i32 - 12;
        for (i, key) in keys.iter().skip(self.offset).take(columns).enumerate() {
            let Some(&(id, title, page, icon)) = CARDS.iter().find(|c| c.0 == key) else {
                continue;
            };
            let b = x + (col + 12) * i as i32;
            let a = Area(
                b,
                y,
                col,
                (h - y - if pages > 1 { 102 } else { 61 }).min(193),
            );
            c.hit(
                a,
                match id {
                    "telegram" => Cmd::Run("telegram"),
                    "favorites" => Cmd::Favorites,
                    _ => Cmd::Page(page),
                },
            );
            c.panel(a, 16, draw::blend(card, raised, c.heat), line);
            let inset = if a.3 < 165 { 12 } else { 20 };
            c.panel(Area(b + inset, y + inset, 34, 34), 9, card, line);
            c.text(Area(b + inset, y + inset, 34, 34), icon, 17, ink, 10);
            c.text(
                Area(b + col - 49, y + inset, 34, 34),
                "\u{e72a}",
                14,
                muted,
                10,
            );
            c.text(
                Area(b + inset, y + inset + 41, col - 2 * inset, 26),
                title,
                17,
                ink,
                17,
            );
            let sub = match id {
                "profile" => format!(
                    "{}  ·  Проверка файлов и службы",
                    connection::selected(&self.opts).name
                ),
                "telegram" => "Запустить TG WS Proxy для Telegram Desktop.".into(),
                "live" => self.metrics.live.clone(),
                "drives" => self.metrics.storage.clone(),
                "favorites" => {
                    if self.layout.favorites.is_empty() {
                        "Выберите звёздочку рядом с инструментом.".into()
                    } else {
                        self.layout
                            .favorites
                            .iter()
                            .filter_map(|s| catalog::find(s))
                            .map(|e| e.title)
                            .collect::<Vec<_>>()
                            .join("   ·   ")
                    }
                }
                _ => "Сравните профили и выберите подходящий для своей сети.".into(),
            };
            c.text(
                Area(b + inset, y + inset + 73, col - 2 * inset, a.3 - inset - 80),
                &sub,
                14,
                muted,
                4,
            );
        }
        if pages > 1 {
            let mid = x + width / 2;
            let y = (y + 205).min(h - 89);
            c.button(Area(mid - 101, y, 52, 30), "←", Cmd::Next(-1), false);
            c.text(
                Area(mid - 46, y, 92, 30),
                &format!("{}  /  {pages}", self.offset / columns + 1),
                13,
                muted,
                2,
            );
            c.button(Area(mid + 49, y, 52, 30), "→", Cmd::Next(1), false);
        }
    }
    pub(super) fn edit_cards(&self, c: &mut Canvas, x: i32, width: i32) {
        c.text(
            Area(x, 80, width, 38),
            "Выберите карточки и задайте их порядок на главной странице.",
            14,
            c.style.muted,
            0,
        );
        let list = &self.layout.visible_cards;
        for (i, (id, title, _, _)) in CARDS.iter().enumerate() {
            let position = list.iter().position(|v| v == id);
            let y = 130 + i as i32 * 58;
            let prefix = position.map_or("Выкл.".into(), |pos| format!("{:02}", pos + 1));
            c.button(
                Area(x, y, width - 110, 46),
                &format!("{prefix}   ·   {title}"),
                Cmd::Card(id),
                position.is_some(),
            );
            if let Some(pos) = position {
                if pos > 0 {
                    c.button(
                        Area(x + width - 100, y, 46, 46),
                        "↑",
                        Cmd::MoveCard(pos, pos - 1),
                        false,
                    )
                }
                if pos + 1 < list.len() {
                    c.button(
                        Area(x + width - 48, y, 46, 46),
                        "↓",
                        Cmd::MoveCard(pos, pos + 1),
                        false,
                    )
                }
            }
        }
    }
    pub(super) fn notice(&mut self, id: &str, bad: bool, text: &str) {
        let category = if bad {
            CHANNELS[0]
        } else {
            match id {
                "updates" => CHANNELS[1],
                "sensors" => CHANNELS[2],
                "disk" | "smart" | "space" => CHANNELS[3],
                "backups" => CHANNELS[5],
                _ => CHANNELS[4],
            }
        };
        let msg: String = text.chars().take(800).collect();
        if self.layout.muted.iter().any(|k| k == category)
            || self
                .notices
                .iter()
                .rev()
                .take_while(|r| r.0.elapsed() < Duration::from_secs(120))
                .any(|r| r.1 == category && r.2.get(9..) == Some(msg.as_str()))
        {
            return;
        }
        if self.notices.len() >= 100 {
            self.notices.remove(0);
        }
        self.notices
            .push((Instant::now(), category, format!("{} {msg}", clock())));
        if self.page != "notifications" {
            self.unread = (self.unread + 1).min(100);
        }
    }
}

impl App {
    // All sixteen existing commands remain visible at 908 × 620, including the tray and exit.
    pub(super) fn settings_grid(&self, c: &mut Canvas, x: i32, col: i32) {
        let Style {
            card,
            raised,
            line,
            ink,
            muted,
            ..
        } = c.style;
        let theme = match self.opts["theme"].as_str() {
            Some("System") => "Как в Windows",
            Some("Light") => "Светлая",
            _ => "Тёмная",
        };
        let ip = match self.opts["ipSet"].as_str() {
            Some("Loaded") => "По списку",
            Some("Any") => "Все адреса",
            _ => "Выкл.",
        };
        let games = match self.opts["gameFilter"].as_str() {
            Some("Tcp") => "TCP",
            Some("Udp") => "UDP",
            Some("TcpAndUdp") => "TCP и UDP",
            _ => "Выкл.",
        };
        let on = |key: &str| {
            if self.opts[key] == true {
                "Вкл."
            } else {
                "Выкл."
            }
        };
        let close = if self.opts["minimizeToTray"] == true {
            "В трей"
        } else {
            "Выход"
        };
        let groups = [
            (
                "ОФОРМЛЕНИЕ И ЗАПУСК",
                [
                    ("\u{e790}", "Тема", theme, Cmd::Theme),
                    (
                        "\u{e8bb}",
                        "Закрытие окна",
                        close,
                        Cmd::Option("minimizeToTray"),
                    ),
                    ("\u{e768}", "Автозагрузка", "", Cmd::Page("startup-basic")),
                    ("\u{e921}", "Свернуть в трей", "", Cmd::Tray),
                ],
            ),
            (
                "ПОДКЛЮЧЕНИЕ",
                [
                    ("\u{e774}", "IPSet", ip, Cmd::Option("ipSet")),
                    ("\u{e7fc}", "Фильтр игр", games, Cmd::Option("gameFilter")),
                    (
                        "\u{e8fd}",
                        "Пользовательские списки",
                        "",
                        Cmd::Page("lists"),
                    ),
                    ("\u{e8ab}", "Порты и пакеты", "", Cmd::Page("ports")),
                ],
            ),
            (
                "ПРИЛОЖЕНИЕ",
                [
                    ("\u{e895}", "Центр обновлений", "", Cmd::Page("updates")),
                    ("\u{e896}", "Резервные копии", "", Cmd::Page("backups")),
                    ("\u{e8b7}", "Открыть папку данных", "", Cmd::Folder),
                    ("\u{e7e8}", "Завершить работу", "", Cmd::Exit),
                ],
            ),
            (
                "ПРОВЕРКА И СЕРВИСЫ",
                [
                    (
                        "\u{e9d9}",
                        "Проверка доступа",
                        on("monitorConnection"),
                        Cmd::Option("monitorConnection"),
                    ),
                    (
                        "\u{e72c}",
                        "Переподключение",
                        on("autoReconnect"),
                        Cmd::Option("autoReconnect"),
                    ),
                    ("\u{e90f}", "Обслуживание сети", "", Cmd::Page("support")),
                    (
                        "\u{e724}",
                        "TG WS Proxy · Telegram",
                        "",
                        Cmd::Run("telegram"),
                    ),
                ],
            ),
        ];
        let row = ((self.h - 226) / 8).clamp(44, 59);
        for (index, (heading, options)) in groups.into_iter().enumerate() {
            let left = x + index as i32 % 2 * (col + 12);
            let top = 112 + index as i32 / 2 * (row * 4 + 54);
            c.text(Area(left + 3, top - 32, col - 6, 24), heading, 11, muted, 1);
            c.panel(Area(left, top, col, row * 4 + 8), 14, card, line);
            for (i, (icon, title, value, cmd)) in options.into_iter().enumerate() {
                let y = top + 4 + i as i32 * row;
                let area = Area(left + 4, y, col - 8, row);
                let forward = matches!(cmd, Cmd::Page(_));
                c.hit(area, cmd);
                if i > 0 {
                    c.panel(Area(left + 48, y, col - 65, 1), 0, line, line);
                }
                if c.heat > 0. {
                    let fill = draw::blend(card, raised, c.heat);
                    c.panel(Area(area.0, y + 1, area.2, row - 2), 10, fill, fill)
                }
                let secondary = draw::blend(muted, ink, c.heat);
                c.text(Area(left + 12, y, 26, row), icon, 16, secondary, 10);
                let right = if value.is_empty() {
                    40
                } else {
                    (value.chars().count() as i32 * 8 + 32).clamp(74, 128)
                };
                c.text(
                    Area(left + 46, y, col - right - 46, row),
                    title,
                    15,
                    ink,
                    17,
                );
                if !value.is_empty() {
                    c.text(
                        Area(left + col - right, y, right - 8, row),
                        value,
                        13,
                        secondary,
                        19,
                    );
                } else if forward {
                    c.text(
                        Area(left + col - 37, y, 25, row),
                        "\u{e76c}",
                        12,
                        secondary,
                        10,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_storage_alone_needs_no_live_sample_or_repaint() {
        let mut metrics = Metrics {
            stamp: Some(Instant::now()),
            prev: Some((100, 50)),
            ..Default::default()
        };
        assert!(!metrics.sample(false, true));
        assert!(metrics.prev.is_none());
        assert!(metrics.live.is_empty());
        metrics.stamp = None;
        assert!(!metrics.sample(false, false));
        assert!(metrics.stamp.is_none());
    }

    #[test]
    fn free_space_card_opens_the_matching_action() {
        let (_, title, page, _) = CARDS.iter().find(|c| c.0 == "drives").unwrap();
        let actions = (catalog::module(page).unwrap().actions)(page);
        assert!(actions.contains(&("disks", *title, false)));
    }
}
