use super::*;
// The row and its favorite button have distinct hit targets on a single panel.
pub(super) const STAR_GUTTER: i32 = 46;

impl App {
    pub(super) fn return_link(&self) -> (&'static str, &'static str) {
        if self.tools_return.is_some() || catalog::module(self.page).is_some() {
            (self.catalog_return_label(), "Tools")
        } else if matches!(self.page, "ports" | "lists") {
            ("К настройкам", "Settings")
        } else {
            ("К обзору", "Home")
        }
    }
    pub(super) fn running_here(&self) -> bool {
        self.job.as_ref().is_some_and(|job| {
            job.id == self.page
                && job.key != "scheduled"
                && !(job.key == "watch" && job.id == "Diagnostics")
        })
    }
    fn sidebar_hint(&self, c: &Canvas) -> Option<&'static str> {
        let index = self.focus.or_else(|| {
            c.hits
                .iter()
                .position(|(a, _)| a.contains(c.pointer.0, c.pointer.1))
        })?;
        self.control_hint(c.hits.get(index)?)
    }
    pub(super) fn control_hint(&self, (a, cmd): &(Area, Cmd)) -> Option<&'static str> {
        if let Cmd::Star(id) = cmd {
            return Some(if self.layout.favorites.iter().any(|e| e == id) {
                "Убрать из избранного"
            } else {
                "Добавить в избранное"
            });
        }
        if matches!(cmd, Cmd::ClearQuery) {
            return Some("Очистить текст поиска и оставить фильтры");
        }
        if a.0 >= self.side() {
            return None;
        }
        match cmd {
            Cmd::History(-1) => Some("Назад   ·   Alt + ←"),
            Cmd::History(_) => Some("Вперёд   ·   Alt + →"),
            Cmd::Favorites => Some("Избранное   ·   Ctrl + Shift + F"),
            Cmd::Recent => Some("Недавние инструменты этого сеанса"),
            Cmd::Page("Home") => Some("Обзор   ·   Alt + Home"),
            Cmd::Jump => Some("Быстрый доступ ко всем инструментам   ·   Ctrl + J"),
            Cmd::Theme => Some("Сменить тему оформления"),
            Cmd::Narrow => Some(if self.layout.narrow {
                "Развернуть меню"
            } else {
                "Свернуть меню"
            }),
            Cmd::Compact => Some("Открыть мини-окно"),
            Cmd::Page("notifications") => Some("Открыть уведомления"),
            Cmd::Page(id) if self.layout.narrow => {
                NAV.iter().find(|row| row.0 == *id).map(|row| row.1)
            }
            _ => None,
        }
    }
    pub(super) fn count(&self) -> usize {
        if self.page == "Home" {
            self.layout.visible_cards.len()
        } else if self.page == "Strategies" {
            connection::profiles().len()
        } else {
            self.tool_items().len()
        }
    }
    pub(super) fn rows(&self) -> usize {
        if self.page == "Home" {
            return if self.w - self.side() - 64 >= 960 {
                3
            } else {
                2
            };
        }
        let lines = ((self.h - if self.page == "Tools" { 310 } else { 202 }) / 51).max(1) as usize;
        if self.is_grid() { 2 * lines } else { lines }
    }
    pub(super) fn input_box(&self) -> Option<Area> {
        let x = self.side() + 32;
        let w = self.w - x - 32;
        let y = match self.page {
            "Tools" | "Logs" | "notifications" | "ports" => 88,
            "miner" | "health" | "bench" => return None,
            "loadtest" | "gpu-test" => return Some(Area(x, 116, w - 343, 42)),
            id if catalog::module(id).is_some() => 138,
            _ => return None,
        };
        let clear =
            !self.query.is_empty() && matches!(self.page, "Tools" | "Logs" | "notifications");
        Some(Area(x, y, if clear { w - 48 } else { w }, 42))
    }
    pub(super) fn report_box(&self) -> Option<Area> {
        let x = self.side() + 32;
        let y = match self.page {
            "Logs" => 192,
            "notifications" => 272,
            "lists" => 183,
            "Tests" => 274,
            "Diagnostics" => 235,
            "loadtest" | "gpu-test" => self.stress_top() + 92,
            id if catalog::module(id).is_some() => {
                (if self.input_box().is_some() { 200 } else { 147 })
                    + 42 * self.actions().len().div_ceil(3) as i32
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
            self.w = rect.right;
            self.h = (rect.bottom - shell::BAR).max(1);
            // Keep the first visible result in view across resizes and sidebar toggles.
            if self.page == "Tools" {
                self.choose_tool(self.cursor);
            } else if self.offset != 0 && matches!(self.page, "Home" | "Strategies") {
                let rows = self.rows();
                self.offset = (self.offset.min(self.count().saturating_sub(1)) / rows) * rows;
            }
            // A reflow can move a different command under the same Tab index.
            self.focus = None;
            self.hits.clear();
            self.previous = None;
            self.motion = None;
            self.press = None;
            KillTimer(self.hwnd, 2);
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, self.light() as isize);
            for (hwnd, area) in [
                (self.field, self.input_box()),
                (
                    self.report,
                    self.report_box().filter(|_| {
                        self.has_report && !self.running_here() || self.page == "lists"
                    }),
                ),
            ] {
                if let Some(Area(x, y, w, h)) = area {
                    if hwnd == self.report {
                        SendMessageW(hwnd, EM_SETREADONLY, (self.page != "lists") as usize, 0);
                    }
                    let search = hwnd == self.field
                        && matches!(self.page, "Tools" | "Logs" | "notifications");
                    let left = if search { 42 } else { 12 };
                    let right = if search && self.page != "notifications" {
                        85
                    } else {
                        12
                    };
                    if hwnd == self.field {
                        SendMessageW(
                            hwnd,
                            EM_SETREADONLY,
                            (self.running_here() && self.has_presets()) as usize,
                            0,
                        );
                        let cue = match self.page {
                            "Tools" => "Найти инструмент",
                            "Logs" => "Поиск в журнале",
                            "notifications" => "Поиск в уведомлениях",
                            "gpu-test" => "Карта | секунды | МиБ VRAM",
                            "timeline" => "Адрес для пинга или путь к CSV для разбора кадров",
                            "loadtest" => "Секунды | потоки или МиБ",
                            _ => "",
                        };
                        SendMessageW(
                            hwnd,
                            windows_sys::Win32::UI::Controls::EM_SETCUEBANNER,
                            1,
                            wide(cue).as_ptr() as isize,
                        );
                    }
                    MoveWindow(
                        hwnd,
                        x + left,
                        y + shell::BAR + 11,
                        w - left - right,
                        (h - 22).max(1),
                        0,
                    );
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
            if self.cancel.load(Ordering::Relaxed) {
                return "Останавливаем задачу…".into();
            }
            return connection::progress()
                .or_else(maintenance::progress)
                .or_else(super::diagnostic_progress)
                .unwrap_or_else(|| format!("{}…", job.label));
        }
        self.connection_status().into()
    }
    fn connection_status(&self) -> &'static str {
        if self.background {
            "Фоновая служба"
        } else if self.active.is_some() {
            "Обход включён"
        } else {
            "Готов к работе"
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
        if let Some((a, _)) = self.focus.and_then(|i| c.hits.get(i)) {
            c.outline(*a, c.style.ink);
        } else if let Some((a, _)) = self.press.and_then(|i| c.hits.get(i))
            && a.contains(self.pointer.0, self.pointer.1)
        {
            c.outline(*a, c.style.muted);
        }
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
                c.button(Area(18, 64, w - 36, 46), "Стоп · Esc", Cmd::Cancel, true)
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
            c.logo(Area(21, 15, 66, 30));
            c.text(Area(102, 10, 110, 40), "zapret", 22, ink, 0);
        } else {
            c.logo(Area(14, 16, 44, 20))
        }
        self.history_controls(c);
        let collection = self.page == "Tools" && matches!(self.category, "Избранное" | "Недавние");
        for (i, (id, name, glyph)) in NAV.iter().enumerate() {
            let (y, height) = if self.layout.narrow {
                (90 + 38 * i as i32, 36)
            } else {
                (104 + 43 * i as i32, 39)
            };
            let a = Area(12, y, s - 24, height);
            let selected = !collection
                && (self.page == *id || (*id == "Tools" && catalog::module(self.page).is_some()));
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
            let color = if selected {
                ink
            } else {
                draw::blend(muted, ink, c.heat)
            };
            c.text(Area(20, a.1, 32, height), glyph, 16, color, 10);
            if !self.layout.narrow {
                c.text(Area(55, a.1, s - 65, 39), name, 14, color, 0)
            }
        }
        self.jump_control(c);
        self.collection_controls(c);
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
                Area(15, h - 142 + i as i32 * 34, 42, 32)
            } else {
                Area(17 + i as i32 * 47, h - 74, 41, 38)
            };
            c.hit(a, cmd);
            let current = i == 2 && self.page == "notifications";
            let heat = if current { 1. } else { c.heat };
            if heat > 0. {
                c.panel(
                    a,
                    9,
                    draw::blend(side, raised, heat),
                    draw::blend(side, line, heat),
                );
            }
            c.text(a, glyph, 16, draw::blend(muted, ink, heat), 10);
            if i == 2 && self.unread > 0 {
                c.panel(Area(a.0 + 27, a.1 + 4, 9, 9), 5, ink, side)
            }
        }
        if !self.layout.narrow {
            c.text(
                Area(21, h - 34, 120, 26),
                &format!("Версия {VERSION}"),
                12,
                muted,
                0,
            );
            c.text(Area(144, h - 34, 66, 26), "by Zuya", 12, muted, 1);
        }
        if self.page == "Tools" {
            let heading = if collection {
                self.category
            } else {
                self.title()
            };
            c.text(Area(x, 23, width - 380, 46), heading, 30, ink, 17);
            c.button(
                Area(w - 400, 29, 88, 34),
                if self.layout.dense {
                    "Список"
                } else {
                    "Плитки"
                },
                Cmd::Dense,
                false,
            );
            c.button(
                Area(w - 304, 29, 118, 34),
                "Недавние",
                Cmd::Category("Недавние"),
                self.category == "Недавние",
            );
        } else {
            let star = catalog::module(self.page).is_some();
            c.text(
                Area(x, 23, width - if star { 200 } else { 157 }, 46),
                self.title(),
                30,
                ink,
                17,
            );
            if star {
                self.tool_star(c, Area(w - 223, 28, 37, 36), self.page);
            }
        }
        let (label, target) = if self.page == "Home" && self.tools_return.is_none() {
            ("Настроить обзор", "dashboard")
        } else {
            self.return_link()
        };
        c.button(Area(w - 178, 29, 146, 34), label, Cmd::Page(target), false);
        if let Some(area) = self.input_box() {
            let focused = unsafe { GetFocus() == self.field };
            c.panel(area, 10, card, if focused { muted } else { line });
            if matches!(self.page, "Tools" | "Logs") {
                c.text(
                    Area(area.0 + area.2 - 79, area.1, 70, area.3),
                    if self.page == "Tools" {
                        "Ctrl + K"
                    } else {
                        "Ctrl + F"
                    },
                    12,
                    muted,
                    2,
                );
            }
            if matches!(self.page, "Tools" | "Logs" | "notifications") {
                if !self.query.is_empty() {
                    c.button(Area(w - 74, area.1, 42, 42), "×", Cmd::ClearQuery, false);
                }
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
            c.panel(
                area,
                12,
                card,
                if unsafe { GetFocus() == self.report } {
                    muted
                } else {
                    line
                },
            );
            if self.running_here() {
                let center = area.1 + area.3 / 2;
                let job = self.job.as_ref().unwrap();
                let status = self.status();
                let detail = if status == format!("{}…", job.label) {
                    "Задача выполняется. Для остановки нажмите Esc."
                } else {
                    &status
                };
                if self.has_presets() {
                    self.load_card(c, area, job, detail);
                } else {
                    c.text(
                        Area(x + 18, center - 40, width - 36, 30),
                        job.label,
                        17,
                        ink,
                        19,
                    );
                    c.text(
                        Area(x + 24, center - 5, width - 48, 48),
                        detail,
                        14,
                        muted,
                        6,
                    );
                }
            } else if !self.has_report && self.page != "lists" {
                let center = area.1 + area.3 / 2;
                c.text(
                    Area(x + 24, center - 43, width - 48, 34),
                    tool_icon(self.page),
                    24,
                    muted,
                    10,
                );
                c.text(
                    Area(x + 24, center + 2, width - 48, 52),
                    match self.page{
                        "loadtest"=>"Для CPU выберите нагрузку и нажмите «Старт CPU». Для RAM выберите программу или CFG, затем автоопределение или тип DDR.",
                        "gpu-test"=>"Flux откроет окно с 3D-сценой и FPS. Для автоматической сверки данных запустите GPU или VRAM.",
                        "miner"=>"Для первого отчёта запустите короткий замер нагрузки.",
                        _=>self.empty_report_hint(),
                    },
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
        // Share the ranked results between the list and the footer. A fuzzy
        // search can require three passes even on a single hover repaint.
        let hits = if self.page == "Tools" {
            self.tool_items()
        } else {
            vec![]
        };
        match self.page {
            "Home" => {
                let short = h < 670;
                let y = if short { 105 } else { 119 };
                let a = Area(x, y, width, if short { 226 } else { 248 });
                let pad = if short { 15 } else { 28 };
                c.text(
                    Area(x, 68, width, 26),
                    "Управляйте обходом и проверяйте доступ к сервисам.",
                    14,
                    muted,
                    0,
                );
                c.panel(a, 21, card, line);
                c.artwork(
                    if short {
                        Area(x + width / 2 - 127, y + 10, 228, 206)
                    } else {
                        Area(x + width / 2 - 145, y + 9, 255, 230)
                    },
                    true,
                );
                c.text(
                    Area(x + 28, y + pad, width - 296, 23),
                    "СОСТОЯНИЕ ПОДКЛЮЧЕНИЯ",
                    11,
                    muted,
                    1,
                );
                c.text(
                    Area(x + 28, y + pad + 32, width - 296, 44),
                    self.connection_status(),
                    27,
                    ink,
                    1,
                );
                c.text(
                    Area(x + 28, y + pad + 87, width - 304, 48),
                    "Выберите профиль вручную или воспользуйтесь автоподбором.",
                    14,
                    muted,
                    4,
                );
                c.button(
                    Area(x + 28, y + pad + 147, width - 308, 41),
                    &format!("Профиль  ·  {}", connection::selected(&self.opts).name),
                    Cmd::Page("Strategies"),
                    false,
                );
                self.connect(c, Area(w - 284, y + pad + 12, 226, 58));
                c.text(
                    Area(w - 284, y + pad + 83, 226, 38),
                    "Для запуска нужны права администратора.",
                    12,
                    muted,
                    6,
                );
                c.button(
                    Area(w - 284, y + pad + 147, 226, 41),
                    "Проверить Discord и YouTube",
                    Cmd::Run("check"),
                    false,
                );
                self.cards(c, x, width, h);
            }
            "Tools" | "Strategies" => {
                let tools = self.page == "Tools";
                let y = if tools { 222 } else { 114 };
                if tools {
                    for (i, (cat, t)) in [("", "Все"), ("Избранное", "Избранное")]
                        .into_iter()
                        .chain(catalog::jump::CATEGORIES.iter().map(|&name| (name, name)))
                        .enumerate()
                    {
                        // Give longer Russian names the extra space they need on small windows.
                        let weights = if i < 6 {
                            [53, 105, 66, 138, 88, 84]
                        } else {
                            [115, 103, 84, 108, 76, 80]
                        };
                        let available = width - 5 * 6;
                        let start = weights[..i % 6].iter().sum::<i32>();
                        let total = weights.iter().sum::<i32>();
                        let left = start * available / total;
                        let right = (start + weights[i % 6]) * available / total;
                        c.button(
                            Area(
                                x + left + i as i32 % 6 * 6,
                                139 + i as i32 / 6 * 39,
                                right - left,
                                33,
                            ),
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
                let n = if tools {
                    hits.len()
                } else {
                    connection::profiles().len()
                };
                if n == 0 {
                    let elsewhere =
                        if tools && !self.category.is_empty() && !self.query.trim().is_empty() {
                            catalog::search(&self.query, "", &self.layout.favorites).len()
                        } else {
                            0
                        };
                    c.text(
                        Area(x, y, width, 70),
                        match (self.category, self.query.is_empty()) {
                            _ if elsewhere > 0 => "В этой категории совпадений нет.",
                            ("Недавние", true) => {
                                "Здесь появятся последние открытые инструменты этого сеанса."
                            }
                            ("Избранное", true) => {
                                "Нажмите звезду рядом с инструментом, чтобы добавить его сюда."
                            }
                            _ => "Совпадений нет. Измените запрос или сбросьте фильтры.",
                        },
                        15,
                        muted,
                        2,
                    );
                    if elsewhere > 0 {
                        c.button(
                            Area(x + (width - 264) / 2, y + 70, 264, 40),
                            &format!("Искать во всех категориях  ·  {elsewhere}"),
                            Cmd::Category(""),
                            false,
                        );
                    }
                }
                for (i, k) in (self.offset..n).take(self.rows()).enumerate() {
                    let grid = self.is_grid();
                    let a = if grid {
                        self.grid_cell(x, y, width, i, n)
                    } else {
                        Area(x, y + i as i32 * 51, width, 46)
                    };
                    let Area(x, _, width, _) = a;
                    let (name, category, cmd) = if tools {
                        let e = hits[k];
                        (e.title, e.category, Cmd::Page(e.id))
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
                        )
                    };
                    let row_width = width - if tools { STAR_GUTTER } else { 0 };
                    c.hit(Area(x, a.1, row_width, 46), cmd);
                    let selected = tools && self.cursor == k;
                    let card_fill = draw::blend(
                        card,
                        raised,
                        if selected {
                            0.70 + c.heat * 0.30
                        } else {
                            c.heat
                        },
                    );
                    c.panel(
                        a,
                        10,
                        card_fill,
                        if selected {
                            draw::blend(line, ink, 0.44)
                        } else {
                            line
                        },
                    );
                    if selected {
                        c.panel(Area(a.0 + 3, a.1 + 12, 3, 22), 1, ink, ink);
                    }
                    let indent = if tools {
                        c.text(
                            Area(x + if grid { 6 } else { 12 }, a.1, 30, 46),
                            tool_icon(hits[k].id),
                            16,
                            muted,
                            10,
                        );
                        if grid { 38 } else { 50 }
                    } else {
                        18
                    };
                    if grid {
                        let space = row_width - indent;
                        c.text(Area(x + indent, a.1 + 3, space, 22), name, 14, ink, 17);
                        c.text(
                            Area(x + indent, a.1 + 23, space, 19),
                            category,
                            12,
                            muted,
                            0,
                        );
                    } else {
                        c.text(
                            Area(x + indent, a.1, width - indent - 212, 46),
                            name,
                            15,
                            ink,
                            17,
                        );
                        c.text(Area(x + width - 207, a.1, 150, 46), category, 13, muted, 0);
                    }
                    if tools {
                        self.tool_star(c, Area(x + row_width + 2, a.1 + 5, 38, 36), hits[k].id);
                    }
                }
                if tools {
                    self.catalog_pages(c, x, h - 87, width, n);
                } else {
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
            "Settings" => self.settings_grid(c, x, col),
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
                c.text(
                    Area(x, 72, width, if self.has_presets() { 42 } else { 64 }),
                    hint,
                    13,
                    muted,
                    4,
                );
                let actions = self.actions();
                let n = actions.len();
                let top = if self.has_presets() {
                    self.preset_row(c, x, width);
                    self.stress_top()
                } else if self.input_box().is_some() {
                    192
                } else {
                    139
                };
                for (i, (key, label, _)) in actions.into_iter().enumerate() {
                    let slots = (n - (i / 3) * 3).min(3);
                    let cw = (width + 6) / slots as i32;
                    let (label, primary) = match (self.page, key) {
                        ("loadtest", "cpu") => ("Старт CPU", true),
                        ("loadtest", "ram") => ("Старт RAM · авто", true),
                        ("gpu-test", "3d") => ("3D · Flux", true),
                        ("gpu-test", "gpu") => ("Старт GPU", true),
                        ("gpu-test", "adapters") | ("loadtest", "info") => (label, false),
                        _ => (label, i == 0),
                    };
                    let area = Area(x + i as i32 % 3 * cw, top + i as i32 / 3 * 42, cw - 6, 36);
                    if self.running_here() && self.job.as_ref().is_some_and(|job| job.key == key) {
                        if self.cancel.load(Ordering::Relaxed) {
                            c.text(area, "Останавливаем…", 14, muted, 2);
                        } else {
                            c.button(area, "Стоп  ·  Esc", Cmd::Cancel, true);
                        }
                    } else if self.busy() {
                        c.text(area, label, 14, muted, 2);
                    } else {
                        c.button(area, label, Cmd::Run(key), primary);
                    }
                }
            }
        }
        c.panel(Area(x, h - 46, width, 1), 0, line, line);
        if let Some(job) = &self.job {
            let time = job.started.elapsed().as_secs();
            let elapsed = format!("{:02}:{:02}", time / 60, time % 60);
            let stop = self.cancel.load(Ordering::Relaxed);
            let target = if job.id == "compact" { "Home" } else { job.id };
            let label = if stop {
                "Останавливаем задачу…"
            } else {
                job.label
            };
            c.text(Area(x, h - 40, 62, 32), &elapsed, 14, ink, 1);
            if self.page != target && !stop {
                let area = Area(x + 64, h - 40, width - 186, 32);
                c.hit(area, Cmd::Page(target));
                let color = draw::blend(muted, ink, c.heat);
                c.text(Area(area.0, area.1, area.2 - 28, 32), label, 14, color, 17);
                c.text(
                    Area(area.0 + area.2 - 27, area.1, 24, 32),
                    "\u{e72a}",
                    14,
                    color,
                    10,
                );
            } else {
                let progress = if self.running_here() && self.report_box().is_some() {
                    label.into()
                } else {
                    self.status()
                };
                c.text(
                    Area(x + 64, h - 40, width - 186, 32),
                    &progress,
                    14,
                    ink,
                    17,
                );
            }
            c.button(
                Area(w - 144, h - 40, 112, 32),
                if stop {
                    "Остановка…"
                } else {
                    "Стоп  ·  Esc"
                },
                Cmd::Cancel,
                false,
            )
        } else {
            let tools = self.page == "Tools";
            let reset = tools && (!self.query.is_empty() || !self.category.is_empty());
            let default = match self.page {
                "Tools" if hits.is_empty() => "Сбросьте фильтры или измените запрос",
                "Tools" if self.layout.dense => "↑ ↓   Выбор     ← →   Столбец     Enter   Открыть",
                "Tools" => "↑ ↓   Выбор     Enter   Открыть     PgUp / PgDn   Страницы",
                "ports" | "lists" => "Ctrl + S   ·   Сохранить изменения",
                "Logs" => "Показаны события текущего сеанса",
                "Settings" => "Нажмите на параметр, чтобы изменить его значение",
                _ if self.siblings().is_some() => "Ctrl + PgUp / PgDn   Смена инструмента",
                page if catalog::module(page).is_some() => {
                    "Esc   К инструментам     Alt + ← / →   История"
                }
                _ => "Ctrl + F   ·   Открыть журнал",
            };
            let last = self.logs.last().and_then(|(_, m)| m.lines().next());
            let message = self
                .sidebar_hint(c)
                .or(if tools { None } else { last })
                .unwrap_or(default);
            let reserve = if tools && !reset {
                0
            } else {
                if reset {
                    164
                } else {
                    144 + self.sibling_controls(c, w - 174, h - 40)
                }
            };
            c.text(Area(x, h - 40, width - reserve, 32), message, 13, muted, 0);
            if !tools || reset {
                c.button(
                    if reset {
                        Area(w - 184, h - 40, 152, 32)
                    } else {
                        Area(w - 164, h - 40, 132, 32)
                    },
                    if reset {
                        "Сбросить фильтры"
                    } else {
                        "Поиск   Ctrl + K"
                    },
                    Cmd::Search,
                    false,
                );
            }
        }
    }
}

fn tool_icon(id: &str) -> &'static str {
    match id {
        "loadtest" => "\u{e945}",
        "gpu-test" => "\u{e7f4}",
        "miner" => "\u{ea18}",
        "bench" | "timeline" => "\u{e9d2}",
        "pc-health" | "health" => "\u{e95e}",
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
