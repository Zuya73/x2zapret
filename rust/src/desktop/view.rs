use super::*;
impl App {
    pub(super) fn count(&self) -> usize {
        if self.page == "Home" {
            self.layout.visible_cards.len()
        } else if self.page == "Strategies" {
            connection::profiles().len()
        } else {
            catalog::search(&self.query, self.category, &self.layout.favorites).len()
        }
    }
    pub(super) fn rows(&self) -> usize {
        if self.page == "Home" {
            return 2;
        }
        ((self.h - if self.page == "Tools" { 313 } else { 205 }) / 51).max(1) as usize
    }
    pub(super) fn input_box(&self) -> Option<Area> {
        let x = self.side() + 32;
        let w = self.w - x - 32;
        let y = match self.page {
            "Tools" | "Logs" | "notifications" | "ports" => 88,
            id if catalog::module(id).is_some() => 138,
            _ => return None,
        };
        Some(Area(x, y, w, 42))
    }
    pub(super) fn report_box(&self) -> Option<Area> {
        let x = self.side() + 32;
        let y = match self.page {
            "Logs" => 192,
            "notifications" => 272,
            "lists" => 183,
            "Tests" => 274,
            "Diagnostics" => 235,
            id if catalog::module(id).is_some() => {
                200 + 42 * self.actions().len().div_ceil(3) as i32
            }
            _ => return None,
        };
        Some(Area(x, y, self.w - x - 32, self.h - y - 94))
    }
    pub(super) fn arrange(&mut self) {
        unsafe {
            let mut rect = RECT::default();
            GetClientRect(self.hwnd, &mut rect);
            if rect.right < 1 || rect.bottom < 1 {
                return;
            }
            if self.h != rect.bottom {
                self.offset = 0
            }
            self.w = rect.right;
            self.h = rect.bottom;
            self.hits.clear();
            self.previous = None;
            self.motion = None;
            self.press = None;
            KillTimer(self.hwnd, 2);
            let color = Style::new(self.light()).card;
            if let Some(res) = self.icons.as_mut() {
                res.background(color)
            }
            for (hwnd, area) in [
                (self.field, self.input_box()),
                (
                    self.report,
                    self.report_box()
                        .filter(|_| self.has_report || self.page == "lists"),
                ),
            ] {
                if let Some(Area(x, y, w, h)) = area {
                    if hwnd == self.report {
                        SendMessageW(hwnd, EM_SETREADONLY, (self.page != "lists") as usize, 0);
                    }
                    let search = hwnd == self.field
                        && matches!(self.page, "Tools" | "Logs" | "notifications");
                    let left = if search { 42 } else { 12 };
                    MoveWindow(hwnd, x + left, y + 11, w - left - 12, (h - 22).max(1), 0);
                    ShowWindow(hwnd, SW_SHOWNA);
                    InvalidateRect(hwnd, null(), 1);
                } else {
                    ShowWindow(hwnd, SW_HIDE);
                }
            }
        }
    }
    fn status(&self) -> String {
        if let Some(job) = &self.job {
            return connection::progress()
                .or_else(maintenance::progress)
                .unwrap_or_else(|| format!("{}…", job.label));
        }
        if self.background {
            "Фоновая служба".into()
        } else if self.active.is_some() {
            "Обход включён".into()
        } else {
            "Готов к работе".into()
        }
    }
    pub(super) fn paint(&mut self, dc: HDC) {
        let mut res = self.icons.take().unwrap();
        let mut c = Canvas {
            dc,
            scale: 1.,
            style: Style::new(self.light()),
            light: self.light(),
            res: &mut res,
            hits: {
                self.hits.clear();
                std::mem::take(&mut self.hits)
            },
            pointer: self.pointer,
            focus: self.focus,
            transition: self
                .motion
                .map_or(1., |t| interaction::easing(t.elapsed().as_millis() as u64)),
            previous: self.previous,
            heat: 0.,
        };
        self.view(&mut c);
        self.hits = c.hits;
        self.icons = Some(res);
    }
    fn connect(&self, c: &mut Canvas, a: Area) {
        if self.background {
            c.button(a, "Управление службой", Cmd::Page("Diagnostics"), true);
            return;
        }
        let on = self.active.is_some();
        c.button(
            a,
            if on {
                "Отключить обход"
            } else {
                "Включить обход"
            },
            Cmd::Run(if on { "stop" } else { "start" }),
            true,
        );
    }
    fn view(&self, c: &mut Canvas) {
        let (w, h) = (self.w, self.h);
        let Style {
            bg,
            side,
            card,
            line,
            ink,
            muted,
            raised,
        } = c.style;
        c.panel(Area(-1, -1, w + 3, h + 3), 0, bg, bg);
        if self.page == "compact" {
            c.logo(Area(19, 22, 53, 24));
            c.text(Area(86, 12, w - 100, 40), &self.status(), 19, ink, 1);
            if self.busy() {
                c.button(Area(18, 64, w - 36, 46), "Отмена", Cmd::Cancel, true)
            } else {
                self.connect(c, Area(18, 64, w - 36, 46));
            }
            for (i, (t, cmd)) in [
                ("Развернуть", Cmd::Compact),
                ("Поверх окон", Cmd::Pin),
                ("Прозрачность", Cmd::Opacity),
            ]
            .into_iter()
            .enumerate()
            {
                c.button(
                    Area(18 + i as i32 * ((w - 30) / 3), 122, (w - 30) / 3 - 6, 34),
                    t,
                    cmd,
                    false,
                )
            }
            return;
        }
        let s = self.side();
        let x = s + 32;
        let width = w - x - 32;
        c.panel(Area(-2, -2, s + 2, h + 4), 0, side, line);
        if !self.layout.narrow {
            c.logo(Area(21, 24, 66, 30));
            c.text(Area(102, 17, 110, 40), "zapret", 22, ink, 0);
            c.text(
                Area(22, 59, 190, 20),
                "X2AIR    ·    CONNECTION UTILITY",
                10,
                muted,
                1,
            );
        } else {
            c.logo(Area(14, 32, 44, 20))
        }
        for (i, (id, name, glyph)) in NAV.iter().enumerate() {
            let a = Area(12, 104 + 43 * i as i32, s - 24, 39);
            let selected =
                self.page == *id || (*id == "Tools" && catalog::module(self.page).is_some());
            c.hit(a, Cmd::Page(id));
            if c.heat > 0. || selected {
                c.panel(
                    a,
                    10,
                    if selected {
                        raised
                    } else {
                        draw::blend(side, raised, c.heat)
                    },
                    if selected {
                        line
                    } else {
                        draw::blend(side, line, c.heat)
                    },
                )
            }
            if selected {
                c.panel(Area(12, a.1 + 11, 3, 17), 2, ink, ink)
            }
            let color = if c.heat > 0. || selected { ink } else { muted };
            c.text(Area(20, a.1, 32, 39), glyph, 16, color, 10);
            if !self.layout.narrow {
                c.text(Area(55, a.1, s - 65, 39), name, 14, color, 0)
            }
        }
        for (i, (glyph, cmd)) in [
            ("\u{e700}", Cmd::Narrow),
            ("\u{e790}", Cmd::Theme),
            ("\u{e7e7}", Cmd::Page("notifications")),
            ("\u{e8a7}", Cmd::Compact),
        ]
        .into_iter()
        .enumerate()
        {
            let a = if self.layout.narrow {
                Area(15, 420 + i as i32 * 39, 42, 33)
            } else {
                Area(17 + i as i32 * 47, 426, 41, 38)
            };
            if c.hit(a, cmd) {
                c.panel(a, 9, raised, line)
            }
            c.text(a, glyph, 16, ink, 10);
            if i == 2 && self.unread > 0 {
                c.panel(Area(a.0 + 27, a.1 + 4, 9, 9), 5, ink, side)
            }
        }
        if !self.layout.narrow {
            c.text(
                Area(21, h - 80, s - 34, 23),
                &format!("Версия {VERSION}     ·     WIN x64"),
                12,
                muted,
                0,
            );
            c.text(Area(21, h - 53, s - 34, 24), "by Zuya", 13, ink, 1);
        }
        c.text(Area(x, 23, width - 157, 46), self.title(), 30, ink, 1);
        c.button(
            Area(w - 178, 29, 146, 34),
            if self.page == "Home" {
                "Настроить обзор"
            } else {
                "К обзору"
            },
            Cmd::Page(if self.page == "Home" {
                "dashboard"
            } else {
                "Home"
            }),
            false,
        );
        if let Some(area) = self.input_box() {
            c.panel(area, 10, card, line);
            if matches!(self.page, "Tools" | "Logs" | "notifications") {
                c.text(
                    Area(area.0 + 9, area.1, 28, area.3),
                    "\u{e721}",
                    16,
                    muted,
                    10,
                );
            }
        }
        if let Some(area) = self.report_box() {
            c.panel(area, 12, card, line);
            if !self.has_report && self.page != "lists" {
                let center = area.1 + area.3 / 2;
                c.text(
                    Area(x + 24, center - 43, width - 48, 34),
                    "\u{e9d9}",
                    24,
                    muted,
                    10,
                );
                c.text(
                    Area(x + 24, center + 2, width - 48, 52),
                    self.empty_report_hint(),
                    14,
                    muted,
                    6,
                );
            }
            if self.can_export() {
                c.button(
                    Area(x, h - 82, 152, 34),
                    "Сохранить отчёт",
                    Cmd::Export,
                    false,
                )
            }
        }
        let col = (width - 12) / 2;
        match self.page {
            "Home" => {
                let y = 119;
                let a = Area(x, y, width, 248);
                c.text(
                    Area(x, 68, width, 26),
                    "Управляйте обходом и проверяйте доступ к сервисам.",
                    14,
                    muted,
                    0,
                );
                c.panel(a, 21, card, line);
                c.artwork(Area(x + width / 2 - 145, y + 9, 255, 230), true);
                c.text(
                    Area(x + 28, y + 30, width - 288, 23),
                    "СОСТОЯНИЕ ПОДКЛЮЧЕНИЯ",
                    11,
                    muted,
                    1,
                );
                c.text(
                    Area(x + 28, y + 64, width - 288, 44),
                    &self.status(),
                    27,
                    ink,
                    1,
                );
                c.text(
                    Area(x + 28, y + 118, width - 295, 56),
                    "Выберите профиль вручную или воспользуйтесь автоподбором.",
                    14,
                    muted,
                    4,
                );
                c.button(
                    Area(x + 28, y + 181, width - 308, 37),
                    &format!("Профиль  ·  {}", connection::selected(&self.opts).name),
                    Cmd::Page("Strategies"),
                    false,
                );
                self.connect(c, Area(w - 278, y + 46, 218, 58));
                c.text(
                    Area(w - 280, y + 114, 222, 38),
                    "Для запуска нужны права администратора.",
                    12,
                    muted,
                    6,
                );
                c.button(
                    Area(w - 278, y + 164, 218, 41),
                    "Проверить Discord и YouTube",
                    Cmd::Run("check"),
                    false,
                );
                self.cards(c, x, col, h);
            }
            "Tools" | "Strategies" => {
                let tools = self.page == "Tools";
                let y = if tools { 222 } else { 114 };
                if tools {
                    for (i, (cat, t)) in [
                        ("", "Все"),
                        ("Избранное", "Избранное"),
                        ("Сеть", "Сеть"),
                        ("Оборудование", "Оборудование"),
                        ("Система", "Система"),
                        ("Игровые", "Игровые"),
                        ("Диагностика", "Диагностика"),
                        ("Накопители", "Накопители"),
                        ("Очистка", "Очистка"),
                        ("Программы", "Программы"),
                        ("Клиент", "Клиент"),
                        ("История", "История"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        let cw = width / 6;
                        c.button(
                            Area(x + i as i32 % 6 * cw, 139 + i as i32 / 6 * 39, cw - 5, 33),
                            t,
                            Cmd::Category(cat),
                            cat == self.category,
                        )
                    }
                } else {
                    c.text(
                        Area(x, 66, width, 37),
                        "Выберите профиль для следующего подключения.",
                        14,
                        muted,
                        0,
                    );
                }
                let hits = if tools {
                    catalog::search(&self.query, self.category, &self.layout.favorites)
                } else {
                    vec![]
                };
                let n = if tools {
                    hits.len()
                } else {
                    connection::profiles().len()
                };
                if n == 0 {
                    c.text(
                        Area(x, y, width, 70),
                        "Совпадений нет. Измените запрос или категорию.",
                        15,
                        muted,
                        2,
                    )
                }
                for (i, k) in (self.offset..n).take(self.rows()).enumerate() {
                    let a = Area(x, y + i as i32 * 51, width, 46);
                    let (name, category, cmd, starred) = if tools {
                        let e = hits[k];
                        (
                            e.title,
                            e.category,
                            Cmd::Page(e.id),
                            self.layout.favorites.iter().any(|id| id == e.id),
                        )
                    } else {
                        let p = &connection::profiles()[k];
                        (
                            p.name.as_str(),
                            if self.opts["strategyId"] == p.id {
                                "Выбран"
                            } else {
                                "Выбрать"
                            },
                            Cmd::Profile(k),
                            false,
                        )
                    };
                    c.hit(Area(x, a.1, width - if tools { 54 } else { 0 }, 46), cmd);
                    c.panel(a, 10, draw::blend(card, raised, c.heat), line);
                    let indent = if tools {
                        c.text(
                            Area(x + 12, a.1, 30, 46),
                            tool_icon(hits[k].id),
                            16,
                            muted,
                            10,
                        );
                        50
                    } else {
                        18
                    };
                    c.text(
                        Area(x + indent, a.1, width - indent - 212, 46),
                        name,
                        15,
                        ink,
                        1,
                    );
                    c.text(Area(x + width - 207, a.1, 150, 46), category, 13, muted, 0);
                    if tools {
                        c.button(
                            Area(x + width - 48, a.1 + 5, 41, 36),
                            if starred { "★" } else { "☆" },
                            Cmd::Star(hits[k].id),
                            starred,
                        )
                    }
                }
                c.button(Area(x, h - 87, 114, 36), "Назад", Cmd::Next(-1), false);
                c.text(
                    Area(x + 122, h - 87, width - 244, 36),
                    &format!(
                        "{} – {}   из   {}",
                        (self.offset + 1).min(n),
                        (self.offset + self.rows()).min(n),
                        n
                    ),
                    13,
                    muted,
                    2,
                );
                c.button(Area(w - 146, h - 87, 114, 36), "Далее", Cmd::Next(1), false);
            }
            "welcome" => {
                c.text(Area(x,78,width,50),"Настройки и списки из прежней версии копируются отдельно. Их можно изменить в любой момент.",15,muted,4);
                for (i, (title, detail, cmd)) in [
                    (
                        "01    Оформление",
                        match self.opts["theme"].as_str() {
                            Some("Light") => "Светлая тема",
                            Some("System") => "Как в Windows",
                            _ => "Тёмная тема",
                        },
                        Cmd::Theme,
                    ),
                    (
                        "02    Закрытие окна",
                        if self.opts["minimizeToTray"] == true {
                            "Свернуть в трей"
                        } else {
                            "Завершить работу"
                        },
                        Cmd::Option("minimizeToTray"),
                    ),
                    (
                        "03    Проверка доступа",
                        if self.opts["monitorConnection"] == true {
                            "Раз в 45 секунд"
                        } else {
                            "Вручную"
                        },
                        Cmd::Option("monitorConnection"),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let y = 148 + i as i32 * 88;
                    c.panel(Area(x, y, width, 76), 14, card, line);
                    c.text(Area(x + 23, y, width - 272, 76), title, 17, ink, 1);
                    c.button(Area(x + width - 231, y + 17, 212, 42), detail, cmd, false);
                }
                c.text(Area(x,435,width,56),"Для подключения откройте клиент от имени администратора. Начать можно с проверки файлов или подбора профиля.",14,muted,4);
                c.button(
                    Area(x, 506, width, 50),
                    "Перейти к обзору",
                    Cmd::Option("welcome"),
                    true,
                );
            }
            "Settings" => {
                let items = [
                    (
                        if self.opts["theme"] == "System" {
                            "Тема · Как в Windows"
                        } else if self.light() {
                            "Тема · Светлая"
                        } else {
                            "Тема · Тёмная"
                        },
                        Cmd::Theme,
                    ),
                    (
                        if self.opts["minimizeToTray"] == true {
                            "Закрытие · В трей"
                        } else {
                            "Закрытие · Выход"
                        },
                        Cmd::Option("minimizeToTray"),
                    ),
                    ("Пользовательские списки", Cmd::Page("lists")),
                    ("Порты и пакеты", Cmd::Page("ports")),
                    (
                        match self.opts["ipSet"].as_str() {
                            Some("Loaded") => "IPSet · По списку",
                            Some("Any") => "IPSet · Все адреса",
                            _ => "IPSet · Выкл.",
                        },
                        Cmd::Option("ipSet"),
                    ),
                    (
                        match self.opts["gameFilter"].as_str() {
                            Some("Tcp") => "Фильтр игр · TCP",
                            Some("Udp") => "Фильтр игр · UDP",
                            Some("TcpAndUdp") => "Фильтр игр · TCP и UDP",
                            _ => "Фильтр игр · Выкл.",
                        },
                        Cmd::Option("gameFilter"),
                    ),
                    ("Центр обновлений", Cmd::Page("updates")),
                    ("Резервные копии", Cmd::Page("backups")),
                    ("Автозагрузка", Cmd::Page("startup-basic")),
                    ("Открыть папку данных", Cmd::Folder),
                    ("Обслуживание сети", Cmd::Page("support")),
                    ("TG WS Proxy · Telegram", Cmd::Run("telegram")),
                    (
                        if self.opts["monitorConnection"] == true {
                            "Проверка доступа · Вкл."
                        } else {
                            "Проверка доступа · Выкл."
                        },
                        Cmd::Option("monitorConnection"),
                    ),
                    (
                        if self.opts["autoReconnect"] == true {
                            "Переподключение · Вкл."
                        } else {
                            "Переподключение · Выкл."
                        },
                        Cmd::Option("autoReconnect"),
                    ),
                    ("Свернуть в трей", Cmd::Tray),
                    ("Завершить работу", Cmd::Exit),
                ];
                for (i, (name, cmd)) in items.into_iter().enumerate() {
                    c.button(
                        Area(
                            x + i as i32 % 2 * (col + 12),
                            85 + i as i32 / 2 * 54,
                            col,
                            49,
                        ),
                        name,
                        cmd,
                        false,
                    )
                }
            }
            "dashboard" => self.edit_cards(c, x, width),
            "ports" => {
                c.text(
                    Area(x, 138, width, 38),
                    "Укажите порты через запятую или диапазон, например 1024-65535.",
                    14,
                    muted,
                    0,
                );
                for (i, title) in ["TCP", "UDP"].iter().enumerate() {
                    c.button(
                        Area(x + i as i32 * (col + 12), 191, col, 47),
                        title,
                        Cmd::List(i),
                        self.list == i,
                    )
                }
                c.button(Area(x, 259, width, 44), "Сохранить порты", Cmd::Save, true);
                c.text(
                    Area(x, 328, width, 36),
                    "Нажмите, чтобы выбрать следующий пакет. Применяется при подключении.",
                    14,
                    muted,
                    0,
                );
                for (i, (key, label)) in [("discordFake", "Discord"), ("gameFake", "Игры")]
                    .iter()
                    .enumerate()
                {
                    c.button(
                        Area(x, 373 + 56 * i as i32, width, 46),
                        &format!("{label}   ·   {}", self.opts[*key].as_str().unwrap_or("—")),
                        Cmd::Option(key),
                        false,
                    )
                }
            }
            "lists" => {
                for (i, t) in ["Домены", "Исключения", "Исключения IP", "Добавить IP"]
                    .iter()
                    .enumerate()
                {
                    let cw = width / 4;
                    c.button(
                        Area(x + i as i32 * cw, 86, cw - 4, 38),
                        t,
                        Cmd::List(i),
                        self.list == i,
                    )
                }
                c.text(
                    Area(x, 132, width, 35),
                    "Одна запись на строку. Комментарии начинаются с #.",
                    14,
                    muted,
                    0,
                );
                c.button(Area(x, h - 82, 158, 34), "Сохранить", Cmd::Save, true);
            }
            "notifications" => {
                for (i, t) in workspace::CHANNELS.iter().enumerate() {
                    let ww = (width + 6) / 3;
                    let enabled = !self.layout.muted.iter().any(|s| s == t);
                    c.button(
                        Area(x + i as i32 % 3 * ww, 138 + i as i32 / 3 * 42, ww - 6, 36),
                        &format!("{} {t}", if enabled { "✓" } else { "–" }),
                        Cmd::Channel(t),
                        enabled,
                    )
                }
                c.button(
                    Area(x, 225, 172, 36),
                    "Только ошибки",
                    Cmd::Filter,
                    self.only_errors,
                );
                c.button(
                    Area(x + 180, 225, 165, 36),
                    "Очистить историю",
                    Cmd::ClearNotices,
                    false,
                );
            }
            "Logs" => c.button(
                Area(x, 141, 175, 38),
                "Только ошибки",
                Cmd::Filter,
                self.only_errors,
            ),
            _ => {
                let hint = if let Some(m) = catalog::module(self.page) {
                    (m.hint)(self.page)
                } else if self.page == "Tests" {
                    "Нужны права администратора. Отключите фоновую службу. После сравнения клиент вернёт исходное подключение. Проверка может занять несколько минут."
                } else {
                    "Служба запускает текущий профиль при загрузке Windows и работает после выхода. Для смены профиля отключите её. Требуются права администратора."
                };
                c.text(Area(x, 72, width, 64), hint, 13, muted, 4);
                for (i, (key, label, _)) in self.actions().into_iter().enumerate() {
                    let cw = (width + 6) / 3;
                    c.button(
                        Area(
                            x + i as i32 % 3 * cw,
                            if self.input_box().is_some() { 192 } else { 139 } + i as i32 / 3 * 42,
                            cw - 6,
                            36,
                        ),
                        label,
                        Cmd::Run(key),
                        i == 0,
                    )
                }
            }
        }
        let status = if self.busy() {
            self.status()
        } else {
            self.logs
                .last()
                .map(|(_, m)| m.lines().next().unwrap_or("").into())
                .unwrap_or(
                    "Ctrl + K   ·   Поиск инструментов       /       Ctrl + F   ·   Журнал".into(),
                )
        };
        c.text(Area(x, h - 40, width - 117, 32), &status, 13, muted, 0);
        if self.busy() {
            c.button(Area(w - 140, h - 40, 108, 32), "Отмена", Cmd::Cancel, false)
        } else {
            c.button(
                Area(w - 140, h - 40, 108, 32),
                "Поиск  Ctrl+K",
                Cmd::Page("Tools"),
                false,
            )
        }
    }
}

fn tool_icon(id: &str) -> &'static str {
    match id {
        "pc-health" => "\u{e95e}",
        "pc" => "\u{e7f8}",
        "drivers" => "\u{e964}",
        "sensors" => "\u{e9d2}",
        "disk" | "smart" | "drives" => "\u{eda2}",
        "network" | "support" => "\u{e774}",
        "wifi" => "\u{e701}",
        "keyboard" => "\u{e765}",
        "mouse" => "\u{e962}",
        "screen" => "\u{e7f4}",
        "gamepad" | "session" => "\u{e7fc}",
        "audio" => "\u{e767}",
        "lag" | "speed" | "traffic" | "stability" => "\u{e9d9}",
        "timer" => "\u{e916}",
        "software" => "\u{e71d}",
        "backups" => "\u{e896}",
        "updates" => "\u{e895}",
        "cleanup" => "\u{e74d}",
        "space" => "\u{e8b7}",
        "duplicates" => "\u{e8c8}",
        "notifications" => "\u{e7e7}",
        id => NAV
            .iter()
            .find(|row| row.0 == id)
            .map_or("\u{e713}", |row| row.2),
    }
}
