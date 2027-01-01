//! Exercise the real packaged renderer, including resource reuse, layout and hit testing.
use super::*;
use windows_sys::Win32::System::Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources};
fn overlaps(a: Area, b: Area) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}
impl App {
    pub(super) fn check_layout(&self) -> Fallible<()> {
        let caption = || {
            format!(
                "{} · {}×{} · узкое меню {}",
                self.page, self.w, self.h, self.layout.narrow
            )
        };
        if self.hits.is_empty() {
            return Err(caption());
        }
        for (i, (a, cmd)) in self.hits.iter().enumerate() {
            if a.0 < 0
                || a.1 < 0
                || a.2 <= 0
                || a.3 <= 0
                || a.0 + a.2 > self.w
                || a.1 + a.3 > self.h
            {
                return Err(format!("{} · {cmd:?} {a:?}", caption()));
            }
            if self.at((a.0 + a.2 / 2, a.1 + a.3 / 2)) != Some(i) {
                return Err(format!("{} · перекрыта кнопка {cmd:?}", caption()));
            }
            for (b, other) in self.hits.iter().skip(i + 1) {
                if overlaps(*a, *b) {
                    return Err(format!(
                        "{} · пересекаются {cmd:?} {a:?} и {other:?} {b:?}",
                        caption()
                    ));
                }
            }
            for edit in [self.input_box(), self.report_box()].into_iter().flatten() {
                if overlaps(*a, edit) || edit.3 < 36 {
                    return Err(format!("{} · ввод {edit:?} · {cmd:?} {a:?}", caption()));
                }
            }
        }
        if self.page != "compact" && !self.hits.iter().any(|(_, cmd)| matches!(cmd, Cmd::Jump)) {
            return Err(format!("{} · нет быстрого перехода", caption()));
        }
        if self.page != "compact" {
            let sidebar = |matches: &dyn Fn(&Cmd) -> bool| {
                self.hits
                    .iter()
                    .any(|(area, cmd)| area.0 < self.side() && matches(cmd))
            };
            if !sidebar(&|cmd| matches!(cmd, Cmd::Favorites))
                || !sidebar(&|cmd| matches!(cmd, Cmd::Recent))
            {
                return Err(format!("{} · нет избранного или недавних", caption()));
            }
            for dir in [-1, 1] {
                if self.history_available(dir)
                    != sidebar(&|cmd| matches!(cmd, Cmd::History(d) if *d == dir))
                {
                    return Err(format!("{} · неверное состояние истории", caption()));
                }
            }
            let clear = self
                .hits
                .iter()
                .any(|(_, cmd)| matches!(cmd, Cmd::ClearQuery));
            if clear
                != (!self.query.is_empty()
                    && matches!(self.page, "Tools" | "Logs" | "notifications"))
            {
                return Err(format!("{} · неверная кнопка очистки поиска", caption()));
            }
        }
        if catalog::module(self.page).is_some()
            && !self
                .hits
                .iter()
                .any(|(_, cmd)| matches!(cmd,Cmd::Star(id) if *id==self.page))
        {
            return Err(format!("{} · нет звезды инструмента", caption()));
        }
        if self.page == "Tools" {
            if !self.hits.iter().any(|(_, cmd)| matches!(cmd, Cmd::Dense)) {
                return Err(format!("{} · нет переключателя вида", caption()));
            }
            for category in ["", "Избранное", "Недавние"]
                .into_iter()
                .chain(catalog::ALL.iter().map(|e| e.category))
            {
                if !self
                    .hits
                    .iter()
                    .any(|(_, cmd)| matches!(cmd,Cmd::Category(name) if *name == category))
                {
                    return Err(format!("{} · нет фильтра {category}", caption()));
                }
            }
            // Match each star to the nearest result immediately to its left.
            // A link in the sidebar, or the other cell on a grid row, must not
            // satisfy this check when the star belongs to the wrong tool.
            let items = self.tool_items();
            let visible =
                &items[self.offset.min(items.len())..items.len().min(self.offset + self.rows())];
            let mut seen = std::collections::BTreeSet::new();
            for (star, cmd) in &self.hits {
                let Cmd::Star(id) = cmd else { continue };
                let center = star.1 + star.3 / 2;
                let neighbor = self
                    .hits
                    .iter()
                    .filter_map(|(area, cmd)| {
                        let Cmd::Page(key) = cmd else { return None };
                        let right = area.0 + area.2;
                        (area.0 >= self.side()
                            && right <= star.0
                            && area.1 <= center
                            && center < area.1 + area.3)
                            .then_some((right, *key))
                    })
                    .max_by_key(|(right, _)| *right);
                if neighbor.map(|(_, key)| key) != Some(*id) || !seen.insert(*id) {
                    return Err(format!("{} · неверная звезда {id}", caption()));
                }
            }
            if seen.len() != visible.len() || visible.iter().any(|entry| !seen.contains(entry.id)) {
                return Err(format!("{} · неверный набор видимых строк", caption()));
            }
        }
        if self.busy() {
            if self
                .hits
                .iter()
                .any(|(_, cmd)| matches!(cmd, Cmd::Run(_) | Cmd::Preset(_)))
            {
                return Err(format!("{} · возможен повторный запуск", caption()));
            }
            return Ok(());
        }
        for (key, _, _) in self.actions() {
            if !self
                .hits
                .iter()
                .any(|(_, cmd)| matches!(cmd,Cmd::Run(k) if *k==key))
            {
                return Err(format!("{} · нет кнопки {key}", caption()));
            }
        }
        Ok(())
    }
    // Extra coverage kept separate from the baseline layout/performance counts.
    pub(super) unsafe fn check_grid(&mut self, root: &std::path::Path) -> Fallible<usize> {
        self.handle(Cmd::Search)?;
        if self.layout.dense {
            return Err("Сетка включена в чистом профиле".into());
        }
        let narrow_before = self.layout.narrow;
        self.handle(Cmd::Dense)?;
        if !self.layout.dense || !Layout::load(&self.data).dense {
            return Err("Выбор сетки не сохранён".into());
        }
        let mut pages = 0;
        let mut captured = false;
        for (width, height) in [(908, 620), (1028, 719), (1366, 800), (1600, 1000)] {
            for narrow in [false, true] {
                self.layout.narrow = narrow;
                (self.w, self.h) = (width, height);
                let count = self.count();
                let step = self.rows();
                if count != catalog::ALL.len() || step == 0 {
                    return Err("Неверная вместимость каталога".into());
                }
                for offset in (0..count).step_by(step) {
                    self.handle(Cmd::SelectTool(offset))?;
                    if self.offset != offset || self.cursor != offset {
                        return Err(format!("Сетка · потеря позиции {offset}"));
                    }
                    let preview = width == 1366 && !narrow && offset == 0;
                    self.smoke_frame(preview.then(|| root.join("Tools-grid.bmp")))?;
                    self.check_layout()?;
                    let visible = step.min(count - offset);
                    let columns = self
                        .hits
                        .iter()
                        .filter_map(|(area, cmd)| matches!(cmd, Cmd::Star(_)).then_some(area.0))
                        .collect::<std::collections::BTreeSet<_>>();
                    if columns.len() != visible.min(2) {
                        return Err(format!(
                            "Сетка · неверное число столбцов при {width}×{height}"
                        ));
                    }
                    if visible > 1 {
                        let right = self
                            .grid_neighbor(true)
                            .ok_or("Недоступен правый столбец")?;
                        self.handle(Cmd::SelectTool(right))?;
                        if self.grid_neighbor(false) != Some(offset) || self.offset != offset {
                            return Err(
                                "Не восстановлена строка после перехода между столбцами".into()
                            );
                        }
                    }
                    captured |= preview;
                    pages += 1;
                }
            }
        }
        self.layout.narrow = narrow_before;
        let selected = self.cursor;
        self.handle(Cmd::Dense)?;
        if self.cursor != selected
            || self.layout.dense
            || Layout::load(&self.data).dense
            || !captured
            || self.busy()
        {
            return Err("Не восстановлен обычный список инструментов".into());
        }
        self.arrange();
        self.handle(Cmd::Search)?;
        Ok(pages)
    }
    pub(super) unsafe fn stress(&mut self, pages: &[&'static str]) -> Fallible<Value> {
        let screen = GetDC(self.hwnd);
        let surface = draw::Surface::new(screen, 1600, 1000)
            .ok_or("Недостаточно памяти для теста отрисовки")?;
        ReleaseDC(self.hwnd, screen);
        let mut layouts = 0;
        let mut buttons = 0;
        let mut with_reports = 0;
        let mut more_pages = 0;
        let mut busy_layouts = 0;
        for &(width, height) in &[(908, 620), (1028, 719), (1366, 800), (1600, 1000)] {
            for narrow in [false, true] {
                self.layout.narrow = narrow;
                for &page in pages {
                    if page == "Tools" {
                        self.handle(Cmd::Search)?
                    } else {
                        self.goto(page)
                    }
                    (self.w, self.h) = if page == "compact" {
                        (370, 176)
                    } else {
                        (width, height)
                    };
                    self.paint(surface.dc);
                    self.check_layout()?;
                    layouts += 1;
                    buttons += self.hits.len();
                    if self.report_box().is_some() && page != "lists" {
                        self.has_report = true;
                        self.paint(surface.dc);
                        self.check_layout()?;
                        if !self.hits.iter().any(|(_, cmd)| matches!(cmd, Cmd::Export)) {
                            return Err(format!("Нет экспорта отчёта {page}"));
                        }
                        self.has_report = false;
                        with_reports += 1;
                        buttons += self.hits.len();
                    }
                    if matches!(
                        page,
                        "loadtest"
                            | "gpu-test"
                            | "miner"
                            | "disk"
                            | "Tests"
                            | "Diagnostics"
                            | "timeline"
                            | "health"
                            | "bench"
                    ) {
                        for (key, label, _) in self.actions() {
                            (self.w, self.h) = (width, height);
                            self.cancel = Arc::default();
                            self.job = Some(Job {
                                id: page,
                                key,
                                label,
                                started: Instant::now(),
                                worker: thread::spawn(|| Ok(String::new())),
                            });
                            self.paint(surface.dc);
                            self.check_layout()?;
                            if !self.hits.iter().any(|(_, cmd)| matches!(cmd, Cmd::Cancel))
                                || self.hits.iter().any(|(_, cmd)| matches!(cmd, Cmd::Export))
                            {
                                return Err(format!("Неверные кнопки во время задачи {page}"));
                            }
                            let stop = self
                                .hits
                                .iter()
                                .find(|(area, cmd)| {
                                    matches!(cmd, Cmd::Cancel) && area.1 < self.h - 46
                                })
                                .ok_or("Нет кнопки Стоп вместо запущенного действия")?
                                .1
                                .clone();
                            buttons += self.hits.len();
                            if narrow {
                                self.handle(stop)?;
                            } else {
                                self.keyboard(VK_ESCAPE);
                            }
                            if !self.cancel.load(Ordering::Relaxed) || self.page != page {
                                return Err(format!("Сбой остановки {page}"));
                            }
                            self.cancel = Arc::default();
                            self.job
                                .take()
                                .unwrap()
                                .worker
                                .join()
                                .map_err(|_| "Ошибка проверки задачи")??;
                            busy_layouts += 1;
                        }
                    }
                    if matches!(page, "Tools" | "Strategies" | "Home") {
                        let count = self.count();
                        let rows = self.rows();
                        for offset in (rows..count).step_by(rows) {
                            if page == "Tools" {
                                self.handle(Cmd::SelectTool(offset))?;
                            } else {
                                self.handle(Cmd::Next(1))?;
                            }
                            if self.offset != offset {
                                return Err(format!("Ошибка прокрутки {page}"));
                            }
                            self.paint(surface.dc);
                            self.check_layout()?;
                            more_pages += 1;
                            buttons += self.hits.len();
                        }
                    }
                }
            }
        }
        self.layout.narrow = false;
        self.w = 1028;
        self.h = 719;
        let mut times = vec![];
        let gdi = || GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS);
        let mut before = 0;
        for i in 0..420 {
            if i == 20 {
                GdiFlush();
                before = gdi()
            }
            if i % 10 == 0 {
                self.goto(
                    [
                        "Home",
                        "Tools",
                        "Strategies",
                        "updates",
                        "Settings",
                        "sensors",
                        "Logs",
                    ][(i / 10) % 7],
                );
            }
            self.pointer = (i as i32 * 41 % 1028, i as i32 * 31 % 719);
            let start = Instant::now();
            self.paint(surface.dc);
            GdiFlush();
            if i >= 20 {
                times.push(start.elapsed().as_micros() as u64)
            }
        }
        let after = gdi();
        if after > before + 5 {
            return Err(format!("Рост числа объектов GDI {before} → {after}"));
        }
        times.sort_unstable();
        self.pointer = (-1, -1);
        self.goto("Home");
        self.arrange();
        Ok(
            json!({"busyLayouts":busy_layouts,"reportLayouts":with_reports,"morePages":more_pages,"layouts":layouts,"hitRegions":buttons,"frames":times.len(),"gdiBefore":before,"gdiAfter":after,"offscreenUs":{"p50":times[200],"p95":times[380],"p99":times[396],"maximum":times[399]}}),
        )
    }
}
