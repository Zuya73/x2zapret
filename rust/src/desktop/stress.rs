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
        if self.page == "Tools" {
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
            // A navigation item in the sidebar can point to the same page. Require
            // the visible result and its own favourite control on the same row.
            let items = self.tool_items();
            for entry in items.iter().skip(self.offset).take(self.rows()) {
                let visible = self.hits.iter().any(|(star, cmd)| {
                    matches!(cmd,Cmd::Star(id) if *id==entry.id)
                        && self.hits.iter().any(|(area, cmd)| {
                            matches!(cmd,Cmd::Page(id) if *id==entry.id)
                                && area.1 <= star.1 + star.3 / 2
                                && area.1 + area.3 > star.1 + star.3 / 2
                                && area.0 + area.2 <= star.0
                        })
                });
                if !visible {
                    return Err(format!("{} · нет строки {}", caption(), entry.id));
                }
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
