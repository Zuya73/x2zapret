//! Only the render thread creates, pumps and destroys this HWND. No global input hooks.
use super::ResultOf;
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const CLASS: *const u16 = w!("X2FluxBraid");
pub(super) struct Window(pub(super) HWND);

fn last_error() -> String {
    format!("Окно 3D · {}", std::io::Error::last_os_error())
}

impl Window {
    pub(super) fn open() -> ResultOf<Self> {
        // SAFETY: all input pointers are static strings. The thread retains no references to MSGs.
        unsafe {
            let instance = GetModuleHandleW(null());
            if instance.is_null() {
                return Err(last_error());
            }
            let class = WNDCLASSW {
                hInstance: instance,
                lpszClassName: CLASS,
                lpfnWndProc: Some(DefWindowProcW),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(last_error());
            }
            let mut cursor = POINT::default();
            GetCursorPos(&mut cursor);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(
                MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST),
                &mut info,
            ) == 0
            {
                return Err(last_error());
            }
            let work = info.rcWork;
            let avail_x = work.right - work.left;
            let avail_y = work.bottom - work.top;
            let unit = 80.min((avail_x - 40) / 16).min((avail_y - 96) / 9);
            if unit < 20 {
                return Err("Недостаточно места для окна 3D.".into());
            }
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: 16 * unit,
                bottom: 9 * unit,
            };
            let style = WS_CAPTION | WS_SYSMENU;
            if AdjustWindowRect(&mut rect, style, 0) == 0 {
                return Err(last_error());
            }
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            let hwnd = CreateWindowExW(
                0,
                CLASS,
                w!("x2zapret · Flux · Esc — остановить"),
                style,
                work.left + (avail_x - width) / 2,
                work.top + (avail_y - height) / 2,
                width,
                height,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return Err(last_error());
            }
            Ok(Self(hwnd))
        }
    }

    pub(super) fn show(&self) {
        // SAFETY: this window is owned by the calling thread.
        unsafe {
            ShowWindow(self.0, SW_SHOW);
            SetForegroundWindow(self.0);
            SetFocus(self.0);
        }
    }

    pub(super) fn caption(&self, fps: f64, width: u32, height: u32) {
        let status = crate::loadtest::progress().unwrap_or_default();
        let title = format!(
            "x2zapret  ·  Flux  ·  {fps:.1} FPS  ·  {width}×{height}  ·  Esc — стоп  ·  {status}\0"
        );
        let text = title.encode_utf16().collect::<Vec<_>>();
        unsafe {
            SetWindowTextW(self.0, text.as_ptr());
        }
    }

    pub(super) fn closed(&self) -> bool {
        // SAFETY: handle is local to this thread. Limit the pump so user input
        // cannot indefinitely postpone cancellation or the time budget.
        unsafe {
            let mut msg = MSG::default();
            for _ in 0..128 {
                if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                if msg.message == WM_QUIT
                    || msg.hwnd == self.0
                        && (msg.message == WM_CLOSE
                            || (msg.message == WM_KEYDOWN && msg.wParam == VK_ESCAPE as usize))
                {
                    return true;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            IsWindow(self.0) == 0 || IsIconic(self.0) != 0
        }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(self.0) != 0 {
                DestroyWindow(self.0);
            }
        }
    }
}

// Exercise the same pump on hidden windows. No swap chain or hardware adapter is used here.
pub(super) fn smoke() -> ResultOf<()> {
    for (message, key) in [(WM_KEYDOWN, VK_ESCAPE as usize), (WM_CLOSE, 0)] {
        let w = Window::open()?;
        if unsafe { PostMessageW(w.0, message, key, 0) } == 0 || !w.closed() {
            return Err("Не сработала остановка окна 3D.".into());
        }
    }
    Ok(())
}
