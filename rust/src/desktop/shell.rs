use super::*;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use windows_sys::Win32::System::Threading::CreateMutexW;
thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}
const TRAY: u32 = WM_APP + 10;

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
        let s = wide("x2zapret  ·  ЛКМ открыть  ·  ПКМ выход");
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
    pub(super) unsafe fn resize_compact(&self) {
        let small = self.page == "compact";
        let top = if small && self.layout.pinned {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        if IsZoomed(self.hwnd) != 0 {
            ShowWindow(self.hwnd, SW_RESTORE);
        }
        SetWindowPos(
            self.hwnd,
            top,
            0,
            0,
            if small { 408 } else { 1050 },
            if small { 225 } else { 758 },
            SWP_NOMOVE,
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
    fn at(&self, p: (i32, i32)) -> Option<usize> {
        self.hits.iter().position(|(a, _)| a.contains(p.0, p.1))
    }
    unsafe fn keyboard(&mut self, v: u16) -> bool {
        let ctrl = GetKeyState(VK_CONTROL as i32) < 0;
        if ctrl && (v == VK_K || v == VK_F) {
            self.click(Cmd::Page(if v == VK_K { "Tools" } else { "Logs" }));
            if !self.busy() {
                SetFocus(self.field);
            }
            return true;
        }
        match v {
            VK_ESCAPE => self.click(if self.busy() {
                Cmd::Cancel
            } else {
                Cmd::Page("Home")
            }),
            VK_TAB => {
                let len = self.hits.len();
                if len == 0 {
                    return false;
                }
                let rev = GetKeyState(VK_SHIFT as i32) < 0;
                if let Some(i) = self.focus {
                    if (rev && i == 0) || (!rev && i + 1 >= len) {
                        for ctrl in [self.field, self.report] {
                            if IsWindowVisible(ctrl) != 0 {
                                SetFocus(ctrl);
                                self.focus = None;
                                self.dirty();
                                return true;
                            }
                        }
                    }
                }
                self.focus = Some(match (self.focus, rev) {
                    (None, false) => 0,
                    (None, true) => len - 1,
                    (Some(i), true) => (i + len - 1) % len,
                    (Some(i), false) => (i + 1) % len,
                });
                SetFocus(self.hwnd);
                self.dirty()
            }
            VK_RETURN if GetFocus() == self.field && self.page == "Tools" => {
                if let Some(e) =
                    catalog::search(&self.query, self.category, &self.layout.favorites).first()
                {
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
        let back = CreateCompatibleDC(dc);
        let bmp = CreateCompatibleBitmap(dc, self.w, self.h);
        if !back.is_null() && !bmp.is_null() {
            let old = SelectObject(back, bmp);
            self.paint(back);
            BitBlt(dc, 0, 0, self.w, self.h, back, 0, 0, SRCCOPY);
            SelectObject(back, old);
        } else {
            self.paint(dc)
        }
        if !bmp.is_null() {
            DeleteObject(bmp);
        }
        if !back.is_null() {
            DeleteDC(back);
        }
        EndPaint(self.hwnd, &paint);
    }
    unsafe fn process(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        let p = (l as i16 as i32, (l >> 16) as i16 as i32);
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
            WM_MOUSEMOVE => {
                if self.at(self.pointer) != self.at(p) {
                    self.dirty()
                }
                self.pointer = p;
                if self.at(p).is_some() {
                    SetCursor(LoadCursorW(null_mut(), IDC_HAND));
                }
            }
            WM_LBUTTONUP => {
                if let Some(i) = self.at(p) {
                    let cmd = self.hits[i].1.clone();
                    SetFocus(self.hwnd);
                    self.click(cmd)
                }
            }
            WM_MOUSEWHEEL if matches!(self.page, "Tools" | "Strategies") => {
                self.click(Cmd::Next(if (w >> 16) as i16 > 0 { -1 } else { 1 }))
            }
            WM_COMMAND if l as HWND == self.field && (w >> 16) as u32 == EN_CHANGE => {
                if matches!(self.page, "Tools" | "Logs" | "notifications") {
                    self.query = get(self.field);
                    self.offset = 0;
                    if self.page != "Tools" {
                        self.output()
                    }
                    self.dirty()
                }
            }
            WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
                let style = Style::new(self.light());
                SetTextColor(w as HDC, style.ink);
                SetBkColor(w as HDC, style.card);
                return self.icons.as_ref().map_or(0, |r| r.brush as isize);
            }
            WM_CLOSE => self.click(if self.opts["minimizeToTray"] == true && self.tray {
                Cmd::Tray
            } else {
                Cmd::Exit
            }),
            WM_TIMER => self.poll(),
            TRAY => match l as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    ShowWindow(self.hwnd, SW_RESTORE);
                    SetForegroundWindow(self.hwnd);
                }
                WM_RBUTTONUP => {
                    if MessageBoxW(
                        self.hwnd,
                        wide("Завершить работу клиента и остановить активное подключение?")
                            .as_ptr(),
                        wide("x2zapret").as_ptr(),
                        MB_YESNO | MB_DEFBUTTON2,
                    ) == IDYES
                    {
                        self.click(Cmd::Exit)
                    }
                }
                _ => (),
            },
            _ => return DefWindowProcW(self.hwnd, msg, w, l),
        }
        0
    }
}
unsafe extern "system" fn window(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return 0;
    }
    if msg == WM_ERASEBKGND {
        return 1;
    }
    APP.with(|cell| {
        if let Ok(mut slot) = cell.try_borrow_mut() {
            if let Some(app) = slot.as_mut() {
                return app.process(msg, w, l);
            }
        }
        DefWindowProcW(hwnd, msg, w, l)
    })
}
pub fn start() -> Fallible<()> {
    unsafe {
        let args: Vec<_> = std::env::args_os().collect();
        let testing = args.get(1).is_some_and(|s| s == "--smoke");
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
                let first = FindWindowW(class.as_ptr(), null());
                if !first.is_null() {
                    ShowWindow(first, SW_RESTORE);
                    SetForegroundWindow(first);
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
        if testing && (args.len() != 4 || data.exists() || root.join("legacy").exists()) {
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
        let layout = Layout::load(&data);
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
            wide("x2zapret   /   X2AIR").as_ptr(),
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
            page: "Home",
            category: "",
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
                let y = target.1 + target.3 / 2;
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
            let mut app = APP.with(|cell| cell.borrow_mut().take().unwrap());
            let result = app.smoke(&root);
            DestroyWindow(hwnd);
            return result;
        }
        app.tray = app.tray(NIM_ADD);
        let hidden = app.tray && args.iter().any(|a| a == "--tray");
        APP.with(|cell| *cell.borrow_mut() = Some(app));
        if !hidden {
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
