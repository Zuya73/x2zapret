use super::*;
impl App {
    pub(super) unsafe fn smoke_frame(&mut self, path: Option<PathBuf>) -> Fallible<()> {
        let screen = GetDC(self.hwnd);
        let dc = CreateCompatibleDC(screen);
        let height = self.h + shell::BAR;
        let bitmap = CreateCompatibleBitmap(screen, self.w, height);
        ReleaseDC(self.hwnd, screen);
        if dc.is_null() || bitmap.is_null() {
            if !dc.is_null() {
                DeleteDC(dc);
            }
            if !bitmap.is_null() {
                DeleteObject(bitmap);
            }
            return Err("Нет буфера кадра".into());
        }
        let old = SelectObject(dc, bitmap);
        self.paint_window(dc);
        // The native edit control is a separate child, outside the canvas.
        if self.page == "Tools" && !self.query.is_empty() {
            let mut origin = POINT::default();
            ClientToScreen(self.field, &mut origin);
            ScreenToClient(self.hwnd, &mut origin);
            let state = SaveDC(dc);
            SetViewportOrgEx(dc, origin.x, origin.y, null_mut());
            SendMessageW(self.field, WM_PRINTCLIENT, dc as usize, PRF_CLIENT as isize);
            RestoreDC(dc, state);
        }
        SelectObject(dc, old);
        let result = (|| -> Fallible<()> {
            let id = self.page;
            if self.hits.is_empty()
                || self.hits.iter().any(|(Area(x, y, w, h), _)| {
                    *x < 0 || *y < 0 || *w <= 0 || *h <= 0 || x + w > self.w || y + h > self.h
                })
            {
                return Err(format!(
                    "Области нажатия {id} {}×{} · {:?}",
                    self.w, self.h, self.hits
                ));
            }
            if let Some(path) = path {
                let mut info = BITMAPINFO::default();
                let size = (self.w * height * 4) as usize;
                info.bmiHeader = BITMAPINFOHEADER {
                    biSize: 40,
                    biWidth: self.w,
                    biHeight: height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biSizeImage: size as u32,
                    ..Default::default()
                };
                let mut bytes = vec![0u8; size + 54];
                bytes[0..2].copy_from_slice(b"BM");
                bytes[2..6].copy_from_slice(&((size + 54) as u32).to_le_bytes());
                bytes[10] = 54;
                if GetDIBits(
                    dc,
                    bitmap,
                    0,
                    height as u32,
                    bytes.as_mut_ptr().add(54) as _,
                    &mut info,
                    DIB_RGB_COLORS,
                ) != height
                {
                    return Err("Не удалось снять кадр".into());
                }
                std::ptr::copy_nonoverlapping(
                    &info.bmiHeader as *const _ as *const u8,
                    bytes.as_mut_ptr().add(14),
                    40,
                );
                fs::write(path, bytes).map_err(err)?;
            }
            Ok(())
        })();
        DeleteObject(bitmap);
        DeleteDC(dc);
        result
    }

    unsafe fn check_catalog_focus(&mut self) -> Fallible<()> {
        self.layout.dense = true;
        self.arrange();
        self.smoke_frame(None)?;
        let second = self.tool_items()[1].id;
        let hit = self
            .hits
            .iter()
            .position(|(area, cmd)| {
                area.0 >= self.side() && matches!(cmd, Cmd::Page(id) if *id == second)
            })
            .ok_or("Нет второй строки в сетке")?;
        SetFocus(self.hwnd);
        self.focus = hit.checked_sub(1);
        self.navigate_focus(false);
        if self.focus != Some(hit) || self.cursor != 1 {
            return Err("Tab не выбрал вторую строку".into());
        }
        let other = self.grid_neighbor(true).ok_or("Нет соседнего столбца")?;
        if !self.keyboard(VK_RIGHT)
            || self.cursor != other
            || !self.keyboard(VK_LEFT)
            || self.cursor != 1
            || self.busy()
        {
            return Err("Потеря строки при переходе из Tab к стрелкам".into());
        }
        self.layout.dense = false;
        self.handle(Cmd::Search)?;
        self.arrange();
        Ok(())
    }
    unsafe fn check_collections(&mut self, root: &std::path::Path) -> Fallible<()> {
        use windows_sys::Win32::UI::Controls::{EM_GETSEL, EM_SETSEL};

        self.handle(Cmd::Search)?;
        self.handle(Cmd::Favorites)?;
        self.handle(Cmd::History(-1))?;
        if self.page != "Tools" || !self.category.is_empty() {
            return Err("Не восстановлен полный каталог после избранного".into());
        }
        self.handle(Cmd::History(1))?;
        if self.category != "Избранное" {
            return Err("Не восстановлено избранное".into());
        }
        self.handle(Cmd::Category("Клиент"))?;
        self.query = "настройки".into();
        set(self.field, &self.query);
        self.handle(Cmd::Page("Settings"))?;
        self.handle(Cmd::Page("Settings"))?;
        if self.return_link() != ("К результатам", "Tools") {
            return Err("Повторный выбор раздела сбросил возврат к поиску".into());
        }
        self.handle(Cmd::JumpTo("Settings"))?;
        self.handle(Cmd::History(-1))?;
        if self.page != "Tools" || self.category != "Клиент" || self.query != "настройки"
        {
            return Err("Повторный быстрый переход изменил историю".into());
        }
        self.handle(Cmd::History(1))?;
        self.keyboard(VK_ESCAPE);
        if self.page != "Tools"
            || self.category != "Клиент"
            || get(self.field) != "настройки"
            || self.tool_items().get(self.cursor).map(|e| e.id) != Some("Settings")
        {
            return Err("После быстрого перехода потерян выбранный результат".into());
        }
        self.handle(Cmd::Recent)?;
        let first = self.tool_items().first().ok_or("Недавние пусты")?.id;
        self.handle(Cmd::Page(first))?;
        if self.return_link() != ("К недавним", "Tools") {
            return Err("Не показан возврат к недавним".into());
        }
        self.handle(Cmd::Page("Tools"))?;
        self.handle(Cmd::Category("Очистка"))?;
        self.query = "джиттер".into();
        set(self.field, &self.query);
        self.arrange();
        self.smoke_frame(Some(root.join("Tools-expand.bmp")))?;
        self.check_layout()?;
        if self.count() != 0
            || !self
                .hits
                .iter()
                .any(|(a, cmd)| a.1 >= 222 && matches!(cmd, Cmd::Category("")))
        {
            return Err("Не предложен поиск по всем категориям".into());
        }
        self.click(Cmd::Category(""));
        if self.query != "джиттер" || self.tool_items().first().map(|e| e.id) != Some("stability")
        {
            return Err("Потерян запрос при расширении поиска".into());
        }
        SendMessageW(self.field, EM_SETSEL, 1, 4);
        for _ in 0..2 {
            SetFocus(self.hwnd);
            self.click(Cmd::Star("stability"));
            if GetFocus() != self.field
                || SendMessageW(self.field, EM_GETSEL, 0, 0) != (1 | (4 << 16))
            {
                return Err("Изменение избранного сбросило выделение в поиске".into());
            }
        }
        self.handle(Cmd::History(-1))?;
        if self.category != "Очистка" || get(self.field) != "джиттер" {
            return Err("История не восстановила категорию и запрос".into());
        }
        self.click(Cmd::ClearQuery);
        if self.category != "Очистка" || !self.query.is_empty() || GetFocus() != self.field {
            return Err("Очистка запроса сбросила категорию или фокус".into());
        }
        self.click(Cmd::Search);
        self.query = "мини".into();
        set(self.field, &self.query);
        self.click(Cmd::Page("compact"));
        SetFocus(self.hwnd);
        self.keyboard(VK_ESCAPE);
        if self.page != "Tools"
            || get(self.field) != "мини"
            || GetFocus() != self.field
            || SendMessageW(self.field, EM_GETSEL, 0, 0) != (4 | (4 << 16))
        {
            return Err("Выход из мини-окна не вернул курсор в конец запроса".into());
        }
        for page in ["Logs", "notifications"] {
            self.handle(Cmd::Page(page))?;
            self.handle(Cmd::Filter)?;
            self.query = "строка".into();
            set(self.field, &self.query);
            self.arrange();
            self.smoke_frame(None)?;
            self.check_layout()?;
            self.click(Cmd::ClearQuery);
            if !self.only_errors
                || !get(self.field).is_empty()
                || GetFocus() != self.field
                || self.busy()
            {
                return Err(format!("Очистка поиска изменила фильтр или фокус · {page}"));
            }
        }
        self.handle(Cmd::Search)?;
        Ok(())
    }

    // Navigate only. No tool operation may be launched by a search, a history
    // change, a row selection, or a return from one of the catalog destinations.
    unsafe fn check_navigation(&mut self, root: &std::path::Path) -> Fallible<Value> {
        self.handle(Cmd::Search)?;
        self.arrange();
        let tools = self.tool_items();
        if self.page != "Tools"
            || tools.len() != catalog::ALL.len()
            || self.cursor != 0
            || self.offset != 0
            || !self.category.is_empty()
            || !self.query.is_empty()
        {
            return Err("Поиск не восстановил полный каталог".into());
        }
        self.check_catalog_focus()?;
        let mut returns = 0;
        for (index, entry) in tools.iter().enumerate() {
            self.handle(Cmd::SelectTool(index))?;
            let position = (self.offset, self.cursor);
            if self.page != "Tools"
                || self.cursor != index
                || !(self.offset..self.offset + self.rows()).contains(&index)
            {
                return Err(format!("Строка не видна · {}", entry.id));
            }
            self.handle(Cmd::Page(entry.id))?;
            if self.page != entry.id || self.busy() {
                return Err(format!("Не открыта страница {}", entry.id));
            }
            self.handle(Cmd::Page("Tools"))?;
            if self.page != "Tools"
                || (self.offset, self.cursor) != position
                || self.tool_items().get(self.cursor).map(|e| e.id) != Some(entry.id)
            {
                return Err(format!(
                    "Потеря позиции {} · {:?} → {:?}",
                    entry.id,
                    position,
                    (self.offset, self.cursor)
                ));
            }
        }
        for entry in catalog::ALL {
            self.handle(Cmd::Category(entry.category))?;
            let index = self
                .tool_items()
                .iter()
                .position(|e| e.id == entry.id)
                .ok_or_else(|| format!("Нет {} в категории {}", entry.id, entry.category))?;
            self.handle(Cmd::SelectTool(index))?;
            let offset = self.offset;
            self.handle(Cmd::Page(entry.id))?;
            self.handle(Cmd::Page("Tools"))?;
            if self.category != entry.category
                || self.offset != offset
                || self.cursor != index
                || self.busy()
            {
                return Err(format!(
                    "Сбой возврата из {} в {}",
                    entry.id, entry.category
                ));
            }
            returns += 1;
        }
        self.handle(Cmd::Page("bench"))?;
        self.handle(Cmd::Page("disk"))?;
        self.handle(Cmd::History(-1))?;
        if self.page != "bench" {
            return Err("История · назад".into());
        }
        self.handle(Cmd::History(1))?;
        if self.page != "disk" {
            return Err("История · вперёд".into());
        }
        self.handle(Cmd::Search)?;
        self.handle(Cmd::Category("Недавние"))?;
        let recent = self.tool_items();
        for (index, key) in ["disk", "bench"].into_iter().enumerate() {
            if recent.get(index).map(|e| e.id) != Some(key)
                || recent.iter().filter(|e| e.id == key).count() != 1
            {
                return Err(format!("Недавние · {key}"));
            }
        }
        self.open_catalog("История");
        let history = self.tool_items();
        self.handle(Cmd::Page(history[0].id))?;
        self.handle(Cmd::Adjacent(1))?;
        if self.page != history[1].id
            || self.nav.recent.first().map(String::as_str) != Some(self.page)
        {
            return Err("Недавние · переход между страницами истории".into());
        }
        self.handle(Cmd::Search)?;
        if self.count() != tools.len() || !self.category.is_empty() {
            return Err("Не сброшены недавние".into());
        }
        self.handle(Cmd::Next(-1))?;
        if self.offset != 0 {
            return Err("Переход до первой страницы".into());
        }
        self.handle(Cmd::SelectTool(tools.len() - 1))?;
        let last = self.offset;
        self.handle(Cmd::Next(1))?;
        if self.offset != last {
            return Err("Переход после последней страницы".into());
        }
        self.handle(Cmd::Search)?;
        self.arrange();
        // The smoke harness detaches App from its window during these tests.
        // Set both the native control and the model as WM_COMMAND cannot re-enter.
        self.query = "no-such-tool-834519".into();
        set(self.field, &self.query);
        SetFocus(self.field);
        if self.count() != 0 || GetFocus() != self.field {
            return Err("Пустая выдача поиска".into());
        }
        for key in [VK_UP, VK_DOWN, VK_RETURN] {
            self.keyboard(key);
            if self.page != "Tools" || self.cursor != 0 || self.offset != 0 || self.busy() {
                return Err("Переход из пустой выдачи".into());
            }
        }
        self.keyboard(VK_ESCAPE);
        if !self.query.is_empty() || !get(self.field).is_empty() || self.page != "Tools" {
            return Err("Esc не очистил поиск".into());
        }
        self.query = "RAM".into();
        set(self.field, &self.query);
        if self.count() < 2 {
            return Err("Слишком мало совпадений RAM".into());
        }
        for (key, index) in [(VK_DOWN, 1), (VK_UP, 0), (VK_UP, 0), (VK_DOWN, 1)] {
            if !self.keyboard(key) || self.cursor != index {
                return Err(format!(
                    "Стрелки из строки поиска · {key} · ожидался {index}, выбран {}",
                    self.cursor
                ));
            }
        }
        let selected = self.tool_items()[self.cursor].id;
        self.smoke_frame(Some(root.join("Tools-search.bmp")))?;
        self.check_layout()?;
        if !self.keyboard(VK_RETURN) || self.page != selected || self.busy() {
            return Err("Enter не открыл выбранный инструмент".into());
        }
        self.handle(Cmd::Adjacent(-1))?;
        if self.page == selected || self.busy() {
            return Err("Переход к предыдущему результату".into());
        }
        self.arrange();
        self.smoke_frame(Some(root.join("Tools-switch.bmp")))?;
        self.check_layout()?;
        self.handle(Cmd::Adjacent(1))?;
        if self.page != selected || self.busy() {
            return Err("Переход к следующему результату".into());
        }
        self.handle(Cmd::Page("Tools"))?;
        if self.cursor != 1 || self.query != "RAM" || get(self.field) != "RAM" {
            return Err("Не восстановлен выбранный результат поиска".into());
        }
        self.handle(Cmd::Search)?;
        if self.cursor != 0
            || self.offset != 0
            || !self.query.is_empty()
            || !get(self.field).is_empty()
            || self.busy()
        {
            return Err("Не очищено поле поиска".into());
        }
        let menu_items = self.smoke_menu()?;
        if menu_items != tools.len() {
            return Err(format!(
                "Быстрое меню · {menu_items} пунктов вместо {}",
                tools.len()
            ));
        }
        let mut quick_returns = 0;
        for entry in catalog::ALL {
            self.handle(Cmd::JumpTo(entry.id))?;
            if self.page != entry.id || self.title() != entry.title || self.busy() {
                return Err(format!("Быстрый переход · неверный экран {}", entry.id));
            }
            // With a real destination selected, the native menu must also
            // mark it checked in all relevant submenus, including recent items.
            if entry.id == "loadtest" && self.smoke_menu()? != menu_items {
                return Err("Изменился состав меню инструментов".into());
            }
            self.arrange();
            self.smoke_frame(None)?;
            self.check_layout()?;
            self.handle(Cmd::Page("Tools"))?;
            self.arrange();
            let filtered = self.tool_items();
            if self.page != "Tools"
                || self.busy()
                || !self.query.is_empty()
                || !get(self.field).is_empty()
                || self.category != entry.category
                || filtered.get(self.cursor).map(|row| (row.id, row.title))
                    != Some((entry.id, entry.title))
                || !(self.offset..self.offset + self.rows()).contains(&self.cursor)
            {
                return Err(format!(
                    "Быстрое меню · потеря позиции {} в {}",
                    entry.id, entry.category
                ));
            }
            quick_returns += 1;
        }
        self.check_retained()?;
        self.check_collections(root)?;
        self.handle(Cmd::Star("loadtest"))?;
        if self.smoke_menu()? != tools.len()
            || !Layout::load(&self.data)
                .favorites
                .contains(&"loadtest".to_owned())
        {
            return Err("Проверка быстрого доступа из избранного".into());
        }
        self.handle(Cmd::Star("loadtest"))?;
        let grid_pages = self.check_grid(root)?;
        Ok(json!({
            "tools":tools.len(),
            "menuItems":menu_items,
            "quickReturns":quick_returns,
            "retained":true,
            "gridPages":grid_pages,
            "adjacent":true,
            "categoryReturns":returns,
            "collectionHistory":true,
            "clearQuery":true,
            "expandSearch":true,
            "history":true,
            "recent":true,
            "keyboard":true,
            "emptySearch":true,
            "reset":true
        }))
    }
    fn check_retained(&mut self) -> Fallible<()> {
        // Seed the same result map that the worker normally fills without
        // starting a workload. Multiple direct jumps must preserve both edits.
        const REPORT: &str = "Контрольный результат проверки памяти";
        let original_result = self.results.insert("loadtest", REPORT.into());
        let original_stress = self.stress.clone();
        self.handle(Cmd::JumpTo("loadtest"))?;
        let original_input = get(self.field);
        self.handle(Cmd::Preset(presets::Control::Cpu(2)))?;
        self.handle(Cmd::Preset(presets::Control::Ram(1)))?;
        set(self.field, "17|128@77!");
        for id in ["gpu-test", "disk", "bench", "loadtest"] {
            self.handle(Cmd::JumpTo(id))?;
            if self.page != id || self.busy() {
                return Err(format!("Не выполнен переход {id}"));
            }
        }
        if self.stress.cpu != 2
            || self.stress.ram != 1
            || get(self.field) != "17|128@77!"
            || !self.has_report
            || get(self.report) != REPORT
        {
            return Err("Быстрый переход сбросил параметры или отчёт нагрузки".into());
        }
        self.stress = original_stress;
        set(self.field, &original_input);
        if let Some(result) = original_result {
            self.results.insert("loadtest", result);
        } else {
            self.results.remove("loadtest");
        }
        Ok(())
    }
    pub(super) unsafe fn smoke(
        &mut self,
        root: &std::path::Path,
        clicks: Value,
        ui_only: bool,
    ) -> Fallible<()> {
        self.scheduled = Instant::now() + Duration::from_secs(3600);
        let verified = connection::verify(&self.bundle)?;
        let mut pages = vec!["Tools", "lists", "ports"];
        pages.extend(catalog::ALL.iter().map(|e| e.id));
        let mut frames = 0;
        for light in [false, true] {
            self.opts["theme"] = json!(if light { "Light" } else { "Dark" });
            for id in &pages {
                self.goto(id);
                self.arrange();
                if *id == "Tools" {
                    // Re-entrant native paints must honor both palettes, including
                    // while the smoke harness is borrowing App exclusively.
                    let dc = GetDC(self.field);
                    if dc.is_null() {
                        return Err("Нет контекста поля поиска".into());
                    }
                    let style = Style::new(light);
                    let brush =
                        SendMessageW(self.hwnd, WM_CTLCOLOREDIT, dc as usize, self.field as isize);
                    let valid = brush != 0
                        && GetBkColor(dc) == style.card
                        && GetTextColor(dc) == style.ink
                        && GetDCBrushColor(dc) == style.card;
                    ReleaseDC(self.field, dc);
                    if !valid {
                        return Err("Поле поиска не соответствует теме".into());
                    }
                }
                let capture = matches!(
                    *id,
                    "Home"
                        | "Tools"
                        | "welcome"
                        | "Settings"
                        | "Tests"
                        | "loadtest"
                        | "gpu-test"
                        | "miner"
                        | "disk"
                        | "timeline"
                        | "health"
                        | "bench"
                );
                self.smoke_frame(capture.then(|| {
                    root.join(format!("{id}-{}.bmp", if light { "light" } else { "dark" }))
                }))?;
                frames += 1;
            }
        }
        let performance = self.stress(&pages)?;
        let window = self.hwnd;
        let window_size = || -> Fallible<(i32, i32)> {
            let mut r = RECT::default();
            if GetWindowRect(window, &mut r) == 0 {
                return Err("Размер окна".into());
            }
            Ok((r.right - r.left, r.bottom - r.top))
        };
        let original = window_size()?;
        self.handle(Cmd::Compact)?;
        let saved = self.normal_size;
        // Use an existing file in the disposable profile as a non-directory.
        // A failed command must not leak into the next successful layout save.
        let before = json!(self.layout);
        self.data.push("settings.json");
        let rejected = [
            Cmd::Pin,
            Cmd::Opacity,
            Cmd::Narrow,
            Cmd::Channel(workspace::CHANNELS[0]),
            Cmd::Card("live"),
            Cmd::MoveCard(0, 1),
        ]
        .into_iter()
        .all(|cmd| self.handle(cmd).is_err());
        self.data.pop();
        if !rejected || json!(self.layout) != before {
            return Err("Неудачная запись изменила настройки интерфейса".into());
        }
        self.handle(Cmd::Pin)?;
        self.handle(Cmd::Opacity)?;
        self.handle(Cmd::Pin)?;
        if self.normal_size != saved {
            return Err("Мини-окно изменило сохранённый размер".into());
        }
        self.handle(Cmd::Compact)?;
        if original != window_size()? {
            return Err("Не восстановлен размер окна".into());
        }
        self.handle(Cmd::Search)?;
        self.handle(Cmd::Next(1))?;
        let offset = self.offset;
        self.handle(Cmd::Page("disk"))?;
        self.handle(Cmd::Page("Tools"))?;
        if offset == 0 || self.offset != offset {
            return Err("Позиция в каталоге".into());
        }
        self.handle(Cmd::Category("Диагностика"))?;
        self.query = "майнер".into();
        set(self.field, "майнер");
        self.handle(Cmd::Page("miner"))?;
        self.handle(Cmd::Page("Tools"))?;
        if self.category != "Диагностика" || get(self.field) != "майнер" || self.count() != 1
        {
            return Err("Возврат к запросу X2 Tools".into());
        }
        self.goto("Tools");
        self.handle(Cmd::Star("pc"))?;
        if !Layout::load(&self.data)
            .favorites
            .contains(&"pc".to_string())
        {
            return Err("Избранное".into());
        }
        self.handle(Cmd::Star("pc"))?;
        self.goto("lists");
        set(self.report, "\u{feff}draft.example.org");
        self.handle(Cmd::Save)?;
        set(self.report, "example.org");
        self.handle(Cmd::Save)?;
        self.goto("lists");
        if get(self.report) != "example.org" {
            return Err("Редактор".into());
        }
        self.goto("ports");
        set(self.field, "65536");
        if !self.unsaved() || self.handle(Cmd::Save).is_ok() {
            return Err("Проверка портов".into());
        }
        set(self.field, "443, 1000-1100");
        self.handle(Cmd::Save)?;
        if self.unsaved() || get(self.field) != "443,1000-1100" {
            return Err("После сохранения портов остались несохранённые изменения".into());
        }
        self.handle(Cmd::List(1))?;
        self.handle(Cmd::List(0))?;
        if self.unsaved() || get(self.field) != "443,1000-1100" {
            return Err("Сохранение портов".into());
        }
        set(self.field, "1024-65535");
        self.handle(Cmd::Save)?;
        self.goto("dashboard");
        let before = self.layout.visible_cards.clone();
        self.handle(Cmd::MoveCard(0, 1))?;
        let mut expected = before.clone();
        expected.swap(0, 1);
        if Layout::load(&self.data).visible_cards != expected {
            return Err("Порядок карточек".into());
        }
        self.handle(Cmd::MoveCard(0, 1))?;
        self.goto("Home");
        self.handle(Cmd::Page("Strategies"))?;
        self.handle(Cmd::Next(1))?;
        let selected = self.offset;
        self.handle(Cmd::Page("Settings"))?;
        self.handle(Cmd::History(-1))?;
        self.handle(Cmd::Profile(selected))?;
        if self.opts["strategyId"] != connection::profiles()[selected].id {
            return Err("Профиль".into());
        }
        if self.page != "Home" || self.history_available(1) {
            return Err("Выбор профиля оставил прежний переход вперёд".into());
        }
        self.handle(Cmd::History(-1))?;
        if self.page != "Strategies" || self.offset != selected {
            return Err("Не восстановлена страница выбранного профиля".into());
        }
        self.handle(Cmd::History(1))?;
        if self.page != "Home" || self.busy() {
            return Err("Не восстановлен обзор после выбора профиля".into());
        }
        self.goto("Diagnostics");
        self.arrange();
        if self.can_export() || IsWindowVisible(self.report) != 0 {
            return Err("Пустой отчёт доступен для экспорта".into());
        }
        self.launch("verify", false)?;
        if self.can_export() {
            return Err("Незавершённый отчёт доступен для экспорта".into());
        }
        self.handle(Cmd::Page("lists"))?;
        set(self.report, "draft.example.org");
        while self.busy() {
            thread::sleep(Duration::from_millis(20));
            self.poll()
        }
        if !self.unsaved() || get(self.report) != "draft.example.org" {
            return Err("Фоновая задача заменила черновик".into());
        }
        self.goto("Diagnostics");
        self.arrange();
        if !self.can_export()
            || IsWindowVisible(self.report) == 0
            || !get(self.report).contains("Проверено файлов")
        {
            return Err("Фоновая диагностика".into());
        }
        let ctx = Context {
            data: self.data.clone(),
            bundle: self.bundle.clone(),
            confirmed: false,
            cancel: Default::default(),
        };
        let guards = catalog::verify_contract(&ctx)?;
        // Keep real hardware, network, maintenance and update checks in the full suite.
        if ui_only {
            let navigation = self.check_navigation(root)?;
            let report = json!({
                "mode": "ui", "version": VERSION, "nativeButtons": clicks,
                "navigation": navigation, "frames": frames, "stress": performance,
                "commands": guards, "pages": pages, "verified": verified,
                "nativeNavigation": true, "compactRestore": true
            });
            return fs::write(root.join("smoke.json"), report.to_string()).map_err(err);
        }
        let zip = PathBuf::from(std::env::args_os().nth(3).ok_or("Нет тестового ZIP")?);
        let offline_profiles = connection::dry_run(&ctx)?;
        let hardware = check_diagnostics(&ctx)?;
        fs::write(root.join("Flux-3D.bmp"), x2zapret_rust::gpu::preview()?).map_err(err)?;
        use presets::Control::*;
        self.goto("loadtest");
        if !self.stress.stop {
            return Err("Нет автоостановки по умолчанию".into());
        }
        for action in [Errors, Cpu(3), Ram(2), Time(300)] {
            self.handle(Cmd::Preset(action))?;
        }
        if self.stress.stop
            || self.stress.cpu != 3
            || self.stress.ram != 2
            || !get(self.field).starts_with("300")
        {
            return Err("Сбой выбора режима нагрузки".into());
        }
        for action in [Errors, Cpu(0), Ram(0), Time(10)] {
            self.handle(Cmd::Preset(action))?;
        }
        if !self.stress.stop {
            return Err("Сбой повторного включения остановки".into());
        }
        self.goto("Home");
        let mut engine = Engine::default();
        for key in [
            "service-on",
            "service-off",
            "start",
            "stop",
            "apply",
            "dpi",
            "dpi-selected",
            "quick",
            "selected",
            "full",
        ] {
            if connection::run(&mut engine, key, &ctx).is_ok() {
                return Err(format!("Не сработала защита {key}"));
            }
        }
        let status = connection::run(&mut engine, "service-status", &ctx)?;
        let maintenance = maintenance::smoke(&ctx, &zip)?;
        let live = x2zapret_rust::live::smoke(&ctx)?;
        let system = x2zapret_rust::system::smoke(&ctx)?;
        let mut read_only = vec![];
        for (page, key) in [
            ("pc", "cpu"),
            ("pc", "memory"),
            ("disk", "disks"),
            ("startup-basic", "tray-status"),
        ] {
            let report =
                catalog::dispatch(page, key, "", &ctx).map_err(|e| format!("{page}/{key}: {e}"))?;
            if report.is_empty() {
                return Err(format!("Нет отчёта {page}/{key}"));
            }
            read_only.push(key);
        }
        let navigation = self.check_navigation(root)?;
        fs::write(
            root.join("smoke.json"),
            json!({"nativeButtons":clicks,"navigation":navigation,"diagnostics":hardware,"offlineProfiles":offline_profiles,"frames":frames,"stress":performance,"commands":guards,"pages":pages,"verified":verified,"nativeNavigation":true,"compactRestore":true,"service":status,"maintenance":maintenance,"live":live,"system":system,"readOnly":read_only,"version":VERSION})
                .to_string(),
        )
        .map_err(err)?;
        Ok(())
    }
}

// Exercise the normal dispatch path in the isolated CI directory with fixed small budgets.
// The real GPU path is never substituted with WARP in a user-initiated test.
fn check_diagnostics(ctx: &Context) -> Fallible<Value> {
    use x2zapret_rust::{gpu, loadtest, miner};
    let small = Context {
        data: ctx.data.clone(),
        bundle: ctx.bundle.clone(),
        confirmed: true,
        cancel: ctx.cancel.clone(),
    };
    let vectors = loadtest::smoke(ctx)?;
    let cpu = catalog::dispatch("loadtest", "cpu", "1|1", &small)?;
    let ram = catalog::dispatch("loadtest", "ram", "1|16", &small)?;
    use x2zapret_rust::stress::{Options, Sequence};
    let mut cpu_plans = vec![cpu.clone()];
    for cpu in 1..5 {
        cpu_plans.push(catalog::dispatch_with(
            "loadtest",
            "cpu",
            "1|1",
            &small,
            &Options {
                cpu,
                ..Default::default()
            },
        )?);
    }
    let mut ram_plans = vec![ram.clone()];
    for ram in 1..4 {
        ram_plans.push(catalog::dispatch_with(
            "loadtest",
            "ram",
            "2|16",
            &small,
            &Options {
                ram,
                ..Default::default()
            },
        )?);
    }
    let sequence=Sequence::parse(b"[Main Section]\nTests=1\nCycles=2\nTest Sequence=0\n[Test0]\nEnable=1\nFunction=SimpleTest\nPattern Mode=1")?;
    let cfg = catalog::dispatch_with(
        "loadtest",
        "ddr5",
        "2|16",
        &small,
        &Options {
            custom: Some(sequence),
            stop: false,
            ..Default::default()
        },
    )?;
    if !cfg.contains("2 из 2") {
        return Err(format!("Сбой загрузки последовательности. {cfg}"));
    }
    let mut memory = vec![];
    let mut combinations = vec![];
    for key in ["ddr3", "ddr4", "ddr5"] {
        let quick = catalog::dispatch("loadtest", key, "1|16", &small)?;
        memory.push(quick.clone());
        combinations.push(quick);
        for ram in 1..4 {
            let output = catalog::dispatch_with(
                "loadtest",
                key,
                "1|16",
                &small,
                &Options {
                    ram,
                    stop: false,
                    ..Default::default()
                },
            )?;
            if !output.contains(&key.to_uppercase()) || !output.contains("Ошибок проверки · 0")
            {
                return Err(output);
            }
            combinations.push(output);
        }
    }
    let history = catalog::dispatch("bench", "history", "", ctx)?;
    if !history.contains("CPU") || !history.contains("RAM") {
        return Err("Нет данных завершённых тестов".into());
    }
    let health = x2zapret_rust::health::smoke(ctx)?;
    let timeline = x2zapret_rust::timeline::smoke(ctx)?;
    let compute = gpu::smoke(ctx)?;
    let observation = miner::smoke(ctx)?;
    for (id, key) in [
        ("loadtest", "cpu"),
        ("loadtest", "ram"),
        ("gpu-test", "gpu"),
        ("gpu-test", "3d"),
        ("gpu-test", "vram"),
        ("gpu-test", "combined"),
        ("timeline", "record"),
        ("loadtest", "ddr3"),
        ("loadtest", "ddr4"),
        ("loadtest", "ddr5"),
        ("disk", "integrity"),
        ("disk", "all"),
    ] {
        if catalog::dispatch(id, key, "", ctx).err().as_deref() != Some("Требуется подтверждение")
        {
            return Err(format!("Нет подтверждения {id}/{key}"));
        }
    }
    Ok(
        json!({"combinations":combinations,"cpuPlans":cpu_plans,"ramPlans":ram_plans,"config":cfg,"health":health,"timeline":timeline,"memoryProfiles":memory,"cpu":cpu,"ram":ram,"vectors":vectors,"gpu":compute,"observation":observation}),
    )
}
