use super::*;
mod buttons;
mod caption;
mod frame;
pub(super) const BAR: i32 = frame::HEIGHT;
pub(super) use buttons::{probing, record_dialog_result};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::{EM_SETSEL, WM_MOUSELEAVE};
thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}
const TRAY: u32 = WM_APP + 10;

fn result_index(v: u16, current: usize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let current = current.min(last);
    match v {
        VK_UP => Some(current.saturating_sub(1)),
        VK_DOWN => Some(current.saturating_add(1).min(last)),
        VK_HOME => Some(0),
        VK_END => Some(last),
        _ => None,
    }
}

fn history_button(w: WPARAM) -> Option<i32> {
    match (w >> 16) as u16 {
        XBUTTON1 => Some(-1),
        XBUTTON2 => Some(1),
        _ => None,
    }
}

fn alt_navigation(key: u16, flags: LPARAM, ctrl: bool) -> Option<Cmd> {
    // WM_SYSKEYDOWN bit 29 distinguishes Alt from system keys without Alt.
    if ctrl || flags & (1 << 29) == 0 {
        return None;
    }
    match key {
        VK_LEFT => Some(Cmd::History(-1)),
        VK_RIGHT => Some(Cmd::History(1)),
        VK_HOME => Some(Cmd::Page("Home")),
        _ => None,
    }
}

// Use virtual keys before character translation so F/А works in both layouts.
fn search_shortcut(key: u16, shift: bool) -> Option<(&'static str, Cmd)> {
    match key {
        VK_K => Some(("Tools", Cmd::Search)),
        VK_F if shift => Some(("Tools", Cmd::Favorites)),
        VK_F => Some(("Logs", Cmd::Page("Logs"))),
        _ => None,
    }
}

impl App {
    pub(super) unsafe fn open(&self, target: &str) -> Fallible<()> {
        let h = ShellExecuteW(
            self.hwnd,
            wide("open").as_ptr(),
            wide(target).as_ptr(),
            null(),
            null(),
            SW_SHOW,
        );
        if h as usize <= 32 {
            Err("Не удалось открыть папку".into())
        } else {
            Ok(())
        }
    }
    unsafe fn tray(&self, op: u32) -> bool {
        let mut tip = [0u16; 128];
        let s = wide("x2zapret  ·  ЛКМ открыть  ·  ПКМ меню");
        tip[..s.len()].copy_from_slice(&s);
        let data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 7,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY,
            hIcon: LoadIconW(GetModuleHandleW(null()), 1 as _),
            szTip: tip,
            ..Default::default()
        };
        Shell_NotifyIconW(op, &data) != 0
    }
    pub(super) unsafe fn reveal(&mut self) {
        // SW_RESTORE would also unmaximize a hidden window. Synchronous WM_SIZE
        // cannot reborrow APP inside the tray callback, so refresh layout here.
        ShowWindow(self.hwnd, frame::show_mode(self.hwnd));
        self.arrange();
        self.dirty();
    }
    pub(super) unsafe fn resize_compact(&mut self) {
        let small = self.page == "compact";
        if small {
            self.maximized = IsZoomed(self.hwnd) != 0;
        }
        if IsZoomed(self.hwnd) != 0 {
            ShowWindow(self.hwnd, SW_RESTORE);
        }
        if small {
            let mut rect = RECT::default();
            if GetWindowRect(self.hwnd, &mut rect) != 0 {
                self.normal_size = (rect.right - rect.left, rect.bottom - rect.top);
            }
        }
        frame::resize(self.hwnd, if small { (408, 225) } else { self.normal_size });
        self.apply_window_effects();
        if !small && self.maximized {
            ShowWindow(self.hwnd, SW_MAXIMIZE);
        }
    }
    // Changing opacity or pinning must not overwrite the pre-compact window size.
    pub(super) unsafe fn apply_window_effects(&self) {
        let small = self.page == "compact";
        let top = if small && self.layout.pinned {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        SetWindowPos(
            self.hwnd,
            top,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
        let style = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
        SetWindowLongW(
            self.hwnd,
            GWL_EXSTYLE,
            if small {
                style | WS_EX_LAYERED
            } else {
                style & !WS_EX_LAYERED
            } as i32,
        );
        if small {
            SetLayeredWindowAttributes(
                self.hwnd,
                0,
                (self.layout.opacity.unwrap_or(1.).clamp(0.65, 1.) * 255.) as u8,
                LWA_ALPHA,
            );
        }
    }
    pub(super) fn at(&self, p: (i32, i32)) -> Option<usize> {
        self.hits.iter().position(|(a, _)| a.contains(p.0, p.1))
    }
    fn back_page(&mut self) {
        if self.page == "compact" {
            self.click(Cmd::Compact)
        } else {
            let (_, page) = self.return_link();
            self.click(Cmd::Page(page))
        }
    }
    pub(super) unsafe fn keyboard(&mut self, v: u16) -> bool {
        let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
        // AltGr sends Ctrl+Alt on international layouts. Leave it to EDIT,
        // including key repeats and combinations that overlap shortcuts.
        if GetKeyState(VK_MENU as i32) < 0 {
            return false;
        }
        if ctrl {
            if v == VK_J {
                self.click(Cmd::Jump);
                return true;
            }
            if v == VK_D
                && let Some(entry) = catalog::find(self.page)
            {
                self.click(Cmd::Star(entry.id));
                return true;
            }
            if (VK_1..=VK_9).contains(&v)
                && let Some(id) = self
                    .layout
                    .favorites
                    .get((v - VK_1) as usize)
                    .and_then(|s| catalog::find(s))
                    .map(|e| e.id)
            {
                self.click(Cmd::JumpTo(id));
                return true;
            }
        }
        if ctrl && let Some((target, cmd)) = search_shortcut(v, GetKeyState(VK_SHIFT as i32) < 0) {
            self.click(cmd);
            if self.page == target {
                self.focus = None;
                SetFocus(self.field);
                SendMessageW(self.field, EM_SETSEL, 0, -1);
            }
            return true;
        }
        let focused = GetFocus();
        let in_search = focused == self.field;
        let in_catalog = self.page == "Tools" && (in_search || focused == self.hwnd);
        if in_catalog
            && self.is_grid()
            && matches!(v, VK_LEFT | VK_RIGHT)
            && (!in_search || self.query.is_empty())
            && !ctrl
            && GetKeyState(VK_SHIFT as i32) >= 0
        {
            if let Some(i) = self.grid_neighbor(v == VK_RIGHT) {
                self.click(Cmd::SelectTool(i));
            }
            return true;
        }
        if in_catalog
            && (matches!(v, VK_UP | VK_DOWN)
                || (matches!(v, VK_HOME | VK_END)
                    && (!in_search || ctrl)
                    && GetKeyState(VK_SHIFT as i32) >= 0))
        {
            let tools = self.tool_items();
            if let Some(index) = result_index(v, self.cursor, tools.len()) {
                self.click(Cmd::SelectTool(index));
            }
            return true;
        }
        match v {
            VK_ESCAPE if self.busy() => self.click(Cmd::Cancel),
            VK_ESCAPE
                if matches!(self.page, "Tools" | "Logs" | "notifications")
                    && !self.query.is_empty() =>
            {
                self.click(Cmd::ClearQuery);
            }
            VK_ESCAPE => self.back_page(),
            VK_TAB => self.navigate_focus(GetKeyState(VK_SHIFT as i32) < 0),
            VK_NEXT | VK_PRIOR if ctrl && self.siblings().is_some() => {
                self.click(Cmd::Adjacent(if v == VK_NEXT { 1 } else { -1 }))
            }
            VK_NEXT | VK_PRIOR if matches!(self.page, "Tools" | "Strategies" | "Home") => {
                self.click(Cmd::Next(if v == VK_NEXT { 1 } else { -1 }))
            }
            VK_S if ctrl && matches!(self.page, "ports" | "lists") => self.click(Cmd::Save),
            VK_RETURN if in_catalog && (in_search || self.focus.is_none()) => {
                if let Some(e) = self.tool_items().get(self.cursor) {
                    self.click(Cmd::Page(e.id))
                }
            }
            VK_RETURN | VK_SPACE if self.focus.is_some() && GetFocus() == self.hwnd => {
                if let Some((_, cmd)) = self.hits.get(self.focus.unwrap()).cloned() {
                    self.click(cmd)
                }
            }
            _ => return false,
        }
        true
    }
    unsafe fn screen(&mut self) {
        let mut paint = PAINTSTRUCT::default();
        let dc = BeginPaint(self.hwnd, &mut paint);
        let mut back = self
            .back
            .take()
            .filter(|b| b.w == self.w && b.h == self.h + BAR)
            .or_else(|| draw::Surface::new(dc, self.w, self.h + BAR));
        if let Some(b) = &mut back {
            let r = paint.rcPaint;
            let saved = SaveDC(b.dc);
            IntersectClipRect(b.dc, r.left, r.top, r.right, r.bottom);
            self.paint_window(b.dc);
            RestoreDC(b.dc, saved);
            BitBlt(
                dc,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                b.dc,
                r.left,
                r.top,
                SRCCOPY,
            );
        } else {
            self.paint_window(dc)
        }
        self.back = back;
        EndPaint(self.hwnd, &paint);
    }
    unsafe fn process(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        let p = (l as i16 as i32, (l >> 16) as i16 as i32 - BAR);
        match msg {
            WM_PAINT => self.screen(),
            WM_SIZE => {
                if w as u32 != SIZE_MINIMIZED {
                    self.arrange();
                    self.dirty()
                }
            }
            WM_GETMINMAXINFO => {
                let min = &mut (*(l as *mut MINMAXINFO)).ptMinTrackSize;
                *min = if self.page == "compact" {
                    POINT { x: 390, y: 220 }
                } else {
                    POINT { x: 930, y: 678 }
                };
            }
            WM_XBUTTONUP => {
                self.click(Cmd::History(history_button(w)?));
                return Some(1);
            }
            WM_RBUTTONUP
                if self
                    .at(p)
                    .and_then(|i| self.hits.get(i))
                    .is_some_and(|(_, cmd)| matches!(cmd, Cmd::Page("Tools"))) =>
            {
                self.click(Cmd::Jump)
            }
            WM_MOUSEMOVE => self.move_pointer(p),
            WM_MOUSELEAVE => self.move_pointer((-1, -1)),
            WM_LBUTTONDOWN => {
                self.caption_press = self.caption_at(p);
                self.press = self.at(p);
                if self.caption_press.is_some() {
                    self.redraw_caption();
                }
                if self.press.is_some() || self.caption_press.is_some() {
                    SetCapture(self.hwnd);
                    self.redraw_control(self.press);
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => {
                if self.caption_press.take().is_some() {
                    self.redraw_caption();
                }
                self.redraw_control(self.press);
                self.press = None;
            }
            WM_LBUTTONUP => {
                let bar = self.caption_press.take();
                let pressed = self.press.take();
                self.redraw_control(pressed);
                if GetCapture() == self.hwnd {
                    ReleaseCapture();
                }
                if let Some(button) = bar {
                    self.redraw_caption();
                    if self.caption_at(p) == Some(button) {
                        let command = match button {
                            0 => SC_MINIMIZE,
                            1 if IsZoomed(self.hwnd) != 0 => SC_RESTORE,
                            1 => SC_MAXIMIZE,
                            _ => SC_CLOSE,
                        };
                        // Let the message loop release the App borrow before resizing or closing.
                        PostMessageW(self.hwnd, WM_SYSCOMMAND, command as usize, 0);
                    }
                }
                if let Some(i) = pressed.filter(|&i| Some(i) == self.at(p)) {
                    if buttons::captured(i, &self.hits[i].1) {
                        return Some(0);
                    }
                    let cmd = self.hits[i].1.clone();
                    SetFocus(self.hwnd);
                    self.click(cmd)
                }
            }
            WM_MOUSEWHEEL if matches!(self.page, "Tools" | "Strategies" | "Home") => {
                let steps = interaction::wheel(&mut self.wheel, (w >> 16) as i16);
                if steps != 0 {
                    self.click(Cmd::Next(steps))
                }
            }
            WM_SETTINGCHANGE => {
                self.system_light = events::windows_light();
                self.reduce_motion = events::reduced_motion();
                self.arrange();
                self.dirty()
            }
            WM_COMMAND
                if (l as HWND == self.field || l as HWND == self.report)
                    && matches!((w >> 16) as u32, EN_SETFOCUS | EN_KILLFOCUS) =>
            {
                if (w >> 16) as u32 == EN_SETFOCUS {
                    self.focus = None;
                }
                self.dirty()
            }
            WM_COMMAND if l as HWND == self.field && (w >> 16) as u32 == EN_CHANGE => {
                if self.has_presets() {
                    self.dirty();
                }
                if matches!(self.page, "Tools" | "Logs" | "notifications") {
                    let was_empty = self.query.is_empty();
                    let had_report = self.has_report;
                    self.query = get(self.field);
                    self.offset = 0;
                    if self.page == "Tools" {
                        self.cursor = 0;
                    } else {
                        self.output();
                    }
                    if was_empty != self.query.is_empty() || had_report != self.has_report {
                        self.arrange();
                    }
                    self.dirty()
                }
            }
            WM_CLOSE => self.click(if self.opts["minimizeToTray"] == true && self.tray {
                Cmd::Tray
            } else {
                Cmd::Exit
            }),
            WM_TIMER if w == 2 => self.motion_tick(),
            WM_TIMER if w == 1 => self.poll(),
            id if id == self.taskbar_message && id != 0 => {
                self.tray = self.tray(NIM_ADD);
                if !self.tray {
                    self.reveal();
                }
            }
            TRAY => match l as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    self.reveal();
                    SetForegroundWindow(self.hwnd);
                }
                WM_RBUTTONUP => self.menu(),
                _ => (),
            },
            _ => return None,
        }
        Some(0)
    }
}
unsafe extern "system" fn window(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(result) = frame::nonclient(hwnd, msg, w, l) {
        return result;
    }
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return 0;
    }
    if msg == WM_ERASEBKGND {
        return 1;
    }
    // EDIT requests its palette synchronously during focus, resizing and
    // WM_PRINTCLIENT. App may already be borrowed inside an event handler.
    if matches!(msg, WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT) {
        let style = Style::new(GetWindowLongPtrW(hwnd, GWLP_USERDATA) != 0);
        let dc = w as HDC;
        SetTextColor(dc, style.ink);
        SetBkColor(dc, style.card);
        SetDCBrushColor(dc, style.card);
        return GetStockObject(DC_BRUSH) as LRESULT;
    }
    let handled = APP.with(|cell| cell.try_borrow_mut().ok()?.as_mut()?.process(msg, w, l));
    handled.unwrap_or_else(|| DefWindowProcW(hwnd, msg, w, l))
}
pub fn start() -> Fallible<()> {
    unsafe {
        let args: Vec<_> = std::env::args_os().collect();
        let ui_only = args.get(1).is_some_and(|s| s == "--ui-smoke");
        let testing = ui_only || args.get(1).is_some_and(|s| s == "--smoke");
        let tray_requested = args.iter().skip(1).any(|a| a == "--tray");
        let bundle = settings::bundle_root(&std::env::current_exe().map_err(err)?)?;
        let class = wide("X2AIR.Rust.Desktop");
        let _mutex = if testing {
            None
        } else {
            let key = wide("Local\\X2AIR.Rust.Client");
            let handle = CreateMutexW(null(), 0, key.as_ptr());
            let already = GetLastError() == ERROR_ALREADY_EXISTS;
            if handle.is_null() {
                return Err(err(std::io::Error::last_os_error()));
            }
            let owned = OwnedHandle::from_raw_handle(handle);
            if already {
                // A manual shortcut may race the first launch while settings are
                // still loading. A second startup entry must not steal focus.
                if !tray_requested {
                    for _ in 0..40 {
                        let first = FindWindowW(class.as_ptr(), null());
                        if !first.is_null() {
                            ShowWindowAsync(first, frame::show_mode(first));
                            SetForegroundWindow(first);
                            break;
                        }
                        thread::sleep(Duration::from_millis(50));
                    }
                }
                return Ok(());
            }
            Some(owned)
        };
        let root = if testing {
            PathBuf::from(args.get(2).ok_or("Укажите временную папку")?)
        } else {
            PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("Не задана LOCALAPPDATA")?)
                .join("x2zapret")
        };
        let data = root.join("rust");
        if ui_only && (args.len() != 3 || root.try_exists().map_err(err)?) {
            return Err("Для проверки интерфейса укажите путь к новой папке.".into());
        }
        if testing && !ui_only && (args.len() != 4 || data.exists() || root.join("legacy").exists())
        {
            return Err("Для проверки нужны пустая папка и путь к тестовому ZIP".into());
        }
        let old = if testing {
            root.join("legacy")
        } else {
            PathBuf::from(std::env::var_os("ProgramData").ok_or("Нет папки ProgramData")?)
                .join("Z-zapret")
        };
        settings::initialize(&data, &old, &bundle)?;
        let opts = settings::load(&data)?;
        let layout = workspace::load(&data);
        let h = GetModuleHandleW(null());
        let icon = LoadIconW(h, 1 as _);
        let wc = WNDCLASSW {
            hInstance: h,
            hIcon: icon,
            lpfnWndProc: Some(window),
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(err(std::io::Error::last_os_error()));
        }
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("x2zapret").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1050,
            758,
            null_mut(),
            null_mut(),
            h,
            null(),
        );
        if hwnd.is_null() {
            return Err(err(std::io::Error::last_os_error()));
        }
        frame::initialize(hwnd);
        let mut res = Resources::new(&bundle);
        let mut edit = |id: usize, style: u32, font| -> Fallible<HWND> {
            let ctrl = CreateWindowExW(
                0,
                wide("EDIT").as_ptr(),
                null(),
                WS_CHILD | WS_TABSTOP | style,
                0,
                0,
                0,
                0,
                hwnd,
                id as _,
                h,
                null(),
            );
            if ctrl.is_null() {
                return Err(err(std::io::Error::last_os_error()));
            }
            SendMessageW(ctrl, WM_SETFONT, res.font(font, false, false) as usize, 0);
            SendMessageW(
                ctrl,
                EM_SETLIMITTEXT,
                if id == 101 { 4096 } else { 2_000_000 },
                0,
            );
            Ok(ctrl)
        };
        let field = edit(101, ES_AUTOHSCROLL as u32, 15)?;
        let report = edit(
            102,
            (ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32 | WS_VSCROLL,
            14,
        )?;
        let mut app = App {
            hwnd,
            field,
            report,
            data,
            bundle,
            opts,
            layout,
            icons: Some(res),
            tray: false,
            engine: Arc::default(),
            active: None,
            background: !testing && connection::background_running(),
            edited_list: None,
            original_ports: String::new(),
            has_report: false,
            page: "Home",
            category: "",
            tools_return: None,
            cursor: 0,
            nav: Default::default(),
            offset: 0,
            list: 0,
            query: String::new(),
            logs: vec![],
            only_errors: false,
            results: BTreeMap::new(),
            job: None,
            cancel: Arc::default(),
            closing: false,
            next_check: Instant::now() + Duration::from_secs(45),
            scheduled: Instant::now() + Duration::from_secs(8),
            tick: Instant::now(),
            hits: vec![],
            pointer: (-1, -1),
            wheel: 0,
            back: None,
            previous: None,
            press: None,
            caption_press: None,
            motion: None,
            reduce_motion: events::reduced_motion(),
            system_light: events::windows_light(),
            metrics: Default::default(),
            params: Default::default(),
            stress: Default::default(),
            gpu_level: 2,
            notices: vec![],
            unread: 0,
            normal_size: (1050, 758),
            maximized: false,
            taskbar_message: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            focus: None,
            w: 0,
            h: 0,
        };
        app.arrange();
        if testing {
            APP.with(|cell| *cell.borrow_mut() = Some(app));
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            UpdateWindow(hwnd);
            let click = |id: &str| -> Fallible<()> {
                let target = APP
                    .with(|cell| {
                        cell.borrow()
                            .as_ref()
                            .unwrap()
                            .hits
                            .iter()
                            .find_map(|(area, cmd)| {
                                if matches!(cmd,Cmd::Page(p) if *p==id) {
                                    Some(*area)
                                } else {
                                    None
                                }
                            })
                    })
                    .ok_or_else(|| format!("Нет перехода к {id}"))?;
                let x = target.0 + target.2 / 2;
                let y = target.1 + BAR + target.3 / 2;
                SendMessageW(hwnd, WM_LBUTTONDOWN, 1, ((y << 16) | x) as isize);
                SendMessageW(hwnd, WM_LBUTTONUP, 0, ((y << 16) | x) as isize);
                UpdateWindow(hwnd);
                if !APP.with(|cell| cell.borrow().as_ref().unwrap().page == id) {
                    return Err(format!("Не открыта страница {id}"));
                }
                Ok(())
            };
            click("Tools")?;
            set(field, "джиттер");
            UpdateWindow(hwnd);
            if !APP.with(|cell| cell.borrow().as_ref().unwrap().query == "джиттер") {
                return Err("Нет события поиска".into());
            }
            click("stability")?;
            click("Home")?;
            for (id, _, _) in NAV {
                click(id)?
            }
            let clicks = buttons::run(hwnd)?;
            let mut app = APP.with(|cell| cell.borrow_mut().take().unwrap());
            let result = app
                .smoke(&root, clicks, ui_only)
                .and_then(|_| app.check_workflows());
            DestroyWindow(hwnd);
            return result;
        }
        app.tray = app.tray(NIM_ADD);
        let mut hidden = app.tray && tray_requested;
        let interrupted = app.data.join("restore-profile.txt").exists();
        if interrupted {
            app.say(true,"Предыдущая проверка была прервана. Нажмите «Включить обход», чтобы вернуть выбранный профиль.".into());
        } else if tray_requested && !app.background && app.opts["rustTrayConnect"] == true {
            // Explorer may not be ready to accept the icon during sign-in.
            // Honour the selected connection mode even when the window stays visible.
            if let Err(e) = app.launch("start", false) {
                hidden = false;
                app.say(true, e);
            }
        } else if !hidden && !app.layout.welcomed {
            app.goto("welcome");
            app.arrange();
        }
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        if !hidden || interrupted {
            ShowWindow(hwnd, SW_SHOW);
            UpdateWindow(hwnd);
        }
        if SetTimer(hwnd, 1, 220, None) == 0 {
            return Err("Не удалось создать таймер".into());
        }
        let mut msg = MSG::default();
        loop {
            let code = GetMessageW(&mut msg, null_mut(), 0, 0);
            if code <= 0 {
                break;
            }
            // Route Alt navigation and mouse buttons over child EDIT controls too.
            if matches!(msg.message, WM_SYSKEYDOWN | WM_XBUTTONUP)
                && APP.with(|cell| {
                    let mut slot = cell.borrow_mut();
                    let Some(app) = slot.as_mut() else {
                        return false;
                    };
                    if ![app.hwnd, app.field, app.report].contains(&msg.hwnd) {
                        return false;
                    }
                    let command = if msg.message == WM_XBUTTONUP {
                        history_button(msg.wParam).map(Cmd::History)
                    } else {
                        alt_navigation(
                            msg.wParam as u16,
                            msg.lParam,
                            GetKeyState(VK_CONTROL as i32) < 0,
                        )
                    };
                    let Some(command) = command else {
                        return false;
                    };
                    if msg.message == WM_XBUTTONUP || msg.lParam & (1 << 30) == 0 {
                        app.click(command);
                    }
                    true
                })
            {
                continue;
            }
            // Trigger each Ctrl shortcut once, including when focus moves to an EDIT.
            if msg.message == WM_KEYDOWN
                && msg.lParam & (1 << 30) != 0
                && matches!(msg.wParam as u16, VK_D | VK_F | VK_J | VK_K | VK_1..=VK_9)
                && GetKeyState(VK_CONTROL as i32) < 0
                && GetKeyState(VK_MENU as i32) >= 0
            {
                continue;
            }
            // Holding Esc after a fast cancellation must not also leave the tool.
            if msg.message == WM_KEYDOWN
                && msg.wParam == VK_ESCAPE as usize
                && msg.lParam & (1 << 30) != 0
            {
                continue;
            }
            if msg.message == WM_KEYDOWN
                && APP.with(|cell| {
                    cell.borrow_mut()
                        .as_mut()
                        .is_some_and(|app| app.keyboard(msg.wParam as u16))
                })
            {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        APP.with(|cell| {
            if let Some(app) = cell.borrow_mut().take() {
                app.tray(NIM_DELETE);
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn result_selection_clamps_shrinking_filters_and_both_ends() {
        for key in [VK_UP, VK_DOWN, VK_HOME, VK_END] {
            assert_eq!(result_index(key, 0, 0), None);
        }
        assert_eq!(result_index(VK_UP, 0, 9), Some(0));
        assert_eq!(result_index(VK_DOWN, 7, 9), Some(8));
        assert_eq!(result_index(VK_DOWN, usize::MAX, 9), Some(8));
        assert_eq!(result_index(VK_END, 0, 50), Some(49));
        assert_eq!(result_index(VK_HOME, 10, 50), Some(0));
        assert_eq!(result_index(VK_LEFT, 4, 50), None);
    }
    #[test]
    fn alt_navigation_leaves_editor_keys_and_altgr_alone() {
        let alt = 1 << 29;
        assert!(matches!(
            alt_navigation(VK_LEFT, alt, false),
            Some(Cmd::History(-1))
        ));
        assert!(matches!(
            alt_navigation(VK_RIGHT, alt, false),
            Some(Cmd::History(1))
        ));
        assert!(matches!(
            alt_navigation(VK_HOME, alt, false),
            Some(Cmd::Page("Home"))
        ));
        for key in [VK_LEFT, VK_RIGHT, VK_HOME] {
            assert!(alt_navigation(key, 0, false).is_none());
            assert!(alt_navigation(key, alt, true).is_none());
        }
        assert!(alt_navigation(VK_F4, alt, false).is_none());
    }
    #[test]
    fn ctrl_search_distinguishes_favorites_from_logs_and_catalog() {
        assert!(matches!(
            search_shortcut(VK_F, true),
            Some(("Tools", Cmd::Favorites))
        ));
        assert!(matches!(
            search_shortcut(VK_F, false),
            Some(("Logs", Cmd::Page("Logs")))
        ));
        assert!(matches!(
            search_shortcut(VK_K, false),
            Some(("Tools", Cmd::Search))
        ));
        assert!(search_shortcut(VK_HOME, false).is_none());
        assert!(search_shortcut(VK_END, true).is_none());
    }
    #[test]
    fn mouse_history_uses_high_word_only() {
        assert_eq!(history_button(((XBUTTON1 as usize) << 16) | 4), Some(-1));
        assert_eq!(history_button((XBUTTON2 as usize) << 16), Some(1));
        assert_eq!(history_button(1), None);
    }
}
