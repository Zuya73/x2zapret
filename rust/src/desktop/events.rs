//! Native event handling. The shell never keeps a RefCell borrow during the default window procedure.
use super::*;
use windows_sys::Win32::System::Registry::*;
pub(super) fn windows_light() -> bool {
    unsafe {
        let mut value = 0u32;
        let mut len = 4;
        RegGetValueW(
            HKEY_CURRENT_USER,
            wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize").as_ptr(),
            wide("AppsUseLightTheme").as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut value as *mut u32).cast(),
            &mut len,
        ) == 0
            && value != 0
    }
}
pub(super) fn reduced_motion() -> bool {
    unsafe {
        let mut value = 0i32;
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            (&mut value as *mut i32).cast(),
            0,
        ) != 0
            && value == 0
    }
}
impl App {
    pub(super) unsafe fn redraw_control(&self, index: Option<usize>) {
        if let Some((a, cmd)) = index.and_then(|i| self.hits.get(i)) {
            let mut r = a.rect(1.);
            // Hover changes the entire catalog panel, including the background
            // behind the star, whose click target is separate from the row.
            if self.page == "Tools" && a.0 >= self.side() && matches!(cmd, Cmd::Page(_)) {
                r.right += view::STAR_GUTTER;
            }
            r.left -= 3;
            r.right += 3;
            r.top += shell::BAR - 3;
            r.bottom += shell::BAR;
            r.bottom += 3;
            InvalidateRect(self.hwnd, &r, 0);
        }
    }
    pub(super) unsafe fn motion_tick(&mut self) {
        let finished = self
            .motion
            .is_none_or(|t| t.elapsed().as_millis() >= interaction::HOVER_MS as u128);
        self.redraw_control(self.previous);
        self.redraw_control(self.at(self.pointer));
        if finished {
            self.motion = None;
            self.previous = None;
            KillTimer(self.hwnd, 2);
        }
    }
    pub(super) unsafe fn point(&mut self, p: (i32, i32)) {
        let from = self.at(self.pointer);
        let to = self.at(p);
        if self.pointer == (-1, -1) && p != (-1, -1) {
            let mut tracking = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                ..Default::default()
            };
            TrackMouseEvent(&mut tracking);
        }
        self.pointer = p;
        if from != to {
            self.redraw_control(self.previous);
            if self.page != "compact"
                && !self.busy()
                && [from, to].into_iter().flatten().any(|i| {
                    self.hits
                        .get(i)
                        .is_some_and(|(a, cmd)| a.0 < self.side() || matches!(cmd, Cmd::Star(_)))
                })
            {
                InvalidateRect(
                    self.hwnd,
                    &Area(
                        self.side(),
                        self.h + shell::BAR - 44,
                        self.w - self.side(),
                        44,
                    )
                    .rect(1.),
                    0,
                );
            }
            self.previous = from;
            self.motion = if !self.reduce_motion && SetTimer(self.hwnd, 2, 16, None) != 0 {
                Some(Instant::now())
            } else {
                None
            };
            self.motion_tick()
        }
        if to.is_some() {
            SetCursor(LoadCursorW(null_mut(), IDC_HAND));
        }
    }
    pub(super) unsafe fn menu(&mut self) {
        let popup = CreatePopupMenu();
        if popup.is_null() {
            return;
        }
        for (i, title) in [
            "Открыть x2zapret",
            "Управление подключением",
            "X2 Tools",
            "Таймер выключения",
            "Проверить обновления",
            "Уведомления",
            "Завершить работу",
        ]
        .iter()
        .enumerate()
        {
            if i == 6 {
                AppendMenuW(popup, MF_SEPARATOR, 0, null());
            }
            AppendMenuW(popup, MF_STRING, i + 1, wide(title).as_ptr());
        }
        let mut pos = POINT::default();
        GetCursorPos(&mut pos);
        SetForegroundWindow(self.hwnd);
        let result = TrackPopupMenu(
            popup,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pos.x,
            pos.y,
            0,
            self.hwnd,
            null(),
        );
        DestroyMenu(popup);
        PostMessageW(self.hwnd, WM_NULL, 0, 0);
        if result == 0 {
            return;
        }
        if result == 7 {
            self.click(Cmd::Exit);
            return;
        }
        ShowWindow(self.hwnd, SW_RESTORE);
        SetForegroundWindow(self.hwnd);
        let page = match result {
            2 => {
                if self.background {
                    "Diagnostics"
                } else {
                    "Home"
                }
            }
            3 => "Tools",
            4 => "timer",
            5 => "updates",
            6 => "notifications",
            _ => return,
        };
        self.click(Cmd::Page(page));
        if result == 5 && self.page == "updates" && !self.busy() {
            // The tray action always checks the latest version. Do not silently
            // restrict it to a version left in the update page's input box.
            let previous = get(self.field);
            set(self.field, "");
            self.click(Cmd::Run("check"));
            set(self.field, &previous);
        }
    }
    pub(super) unsafe fn navigate_focus(&mut self, back: bool) {
        let controls = [self.field, self.report];
        let visible: Vec<_> = controls
            .into_iter()
            .filter(|h| IsWindowVisible(*h) != 0)
            .collect();
        let focused = GetFocus();
        let count = self.hits.len();
        let pos = visible
            .iter()
            .position(|v| *v == focused)
            .map(|i| count + i)
            .or(self.focus);
        let Some(index) = interaction::tab(pos, count + visible.len(), back) else {
            return;
        };
        if index < count {
            self.focus = Some(index);
            // Tab, arrows and Enter must refer to the same result. Sidebar
            // links can share IDs with tools and are not catalog rows.
            if self.page == "Tools"
                && let (area, Cmd::Page(id) | Cmd::Star(id)) = &self.hits[index]
                && area.0 >= self.side()
                && let Some(row) = self.tool_items().iter().position(|tool| tool.id == *id)
                && (self.offset..self.offset + self.rows()).contains(&row)
            {
                self.cursor = row;
            }
            SetFocus(self.hwnd);
        } else {
            self.focus = None;
            SetFocus(visible[index - count]);
        }
        self.dirty();
    }
}
