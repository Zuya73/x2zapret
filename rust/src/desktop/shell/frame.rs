use super::*;
use windows_sys::Win32::{
    Graphics::Dwm::{DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DwmSetWindowAttribute},
    UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
};

pub(super) const HEIGHT: i32 = 36;
pub(super) const BUTTON_WIDTH: i32 = 46;

pub(super) unsafe fn initialize(hwnd: HWND) {
    // Older versions of DWM can ignore the optional border color.
    let color = DWMWA_COLOR_NONE;
    DwmSetWindowAttribute(
        hwnd,
        DWMWA_BORDER_COLOR as u32,
        (&color as *const u32).cast(),
        size_of::<u32>() as u32,
    );
    SetWindowPos(
        hwnd,
        null_mut(),
        0,
        0,
        0,
        0,
        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

fn hit(x: i32, y: i32, width: i32, height: i32, edge_x: i32, edge_y: i32) -> u32 {
    let left = x < edge_x;
    let right = x >= width - edge_x;
    let top = y < edge_y;
    let bottom = y >= height - edge_y;
    match () {
        _ if top && left => HTTOPLEFT,
        _ if top && right => HTTOPRIGHT,
        _ if bottom && left => HTBOTTOMLEFT,
        _ if bottom && right => HTBOTTOMRIGHT,
        _ if top => HTTOP,
        _ if bottom => HTBOTTOM,
        _ if left => HTLEFT,
        _ if right => HTRIGHT,
        _ if y < HEIGHT && x < width - 3 * BUTTON_WIDTH => HTCAPTION,
        _ => HTCLIENT,
    }
}

pub(super) unsafe fn nonclient(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    match msg {
        WM_NCCALCSIZE if l != 0 => {
            // Keep the entire proposed rectangle as the client area. Maximized
            // overlapped windows extend beyond the monitor's work area.
            if IsZoomed(hwnd) != 0 {
                let rect = if w != 0 {
                    &mut (*(l as *mut NCCALCSIZE_PARAMS)).rgrc[0]
                } else {
                    &mut *(l as *mut RECT)
                };
                let monitor = MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(monitor, &mut info) != 0 {
                    *rect = info.rcWork;
                }
            }
            Some(0)
        }
        WM_NCHITTEST => {
            // Screen coordinates can be negative on secondary displays.
            let mut point = POINT {
                x: l as i16 as i32,
                y: (l >> 16) as i16 as i32,
            };
            let mut client = RECT::default();
            if ScreenToClient(hwnd, &mut point) == 0 || GetClientRect(hwnd, &mut client) == 0 {
                return None;
            }
            let (dx, dy) = if IsZoomed(hwnd) != 0 {
                (0, 0)
            } else {
                let dpi = GetDpiForWindow(hwnd);
                let padding = GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                (
                    GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) + padding,
                    GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + padding,
                )
            };
            Some(hit(point.x, point.y, client.right, client.bottom, dx, dy) as LRESULT)
        }
        _ => None,
    }
}

// An expanded mini-window must keep its caption buttons on the same display.
// A screen can be smaller than the minimum tracking size, so anchor at its origin.
fn fit(origin: i32, size: i32, low: i32, high: i32) -> i32 {
    origin.clamp(low, (high - size).max(low))
}

pub(super) unsafe fn resize(hwnd: HWND, size: (i32, i32)) {
    let mut rect = RECT::default();
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (x, y, flags) = if GetWindowRect(hwnd, &mut rect) != 0
        && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) != 0
    {
        let work = info.rcWork;
        (
            fit(rect.left, size.0, work.left, work.right),
            fit(rect.top, size.1, work.top, work.bottom),
            0,
        )
    } else {
        (0, 0, SWP_NOMOVE)
    };
    SetWindowPos(
        hwnd,
        null_mut(),
        x,
        y,
        size.0,
        size.1,
        flags | SWP_NOZORDER | SWP_NOACTIVATE,
    );
}

pub(super) unsafe fn show_mode(hwnd: HWND) -> SHOW_WINDOW_CMD {
    if IsIconic(hwnd) != 0 {
        SW_RESTORE
    } else {
        SW_SHOW
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expanding_at_monitor_edges_preserves_visible_caption() {
        assert_eq!(fit(1512, 1050, 0, 1920), 870);
        assert_eq!(fit(815, 758, 0, 1040), 282);
        assert_eq!(fit(-408, 1050, -1920, 0), -1050);
        assert_eq!(fit(40, 1050, 0, 1920), 40);
        assert_eq!(fit(-30, 1050, 0, 960), 0);
    }

    #[test]
    fn resize_edges_take_priority_over_caption_and_buttons() {
        for (x, y, expected) in [
            (7, 5, HTTOPLEFT),
            (992, 5, HTTOPRIGHT),
            (7, 694, HTBOTTOMLEFT),
            (992, 694, HTBOTTOMRIGHT),
            (500, 5, HTTOP),
            (500, 694, HTBOTTOM),
            (7, 18, HTLEFT),
            (992, 18, HTRIGHT),
            (8, 6, HTCAPTION),
            (991, 693, HTCLIENT),
        ] {
            assert_eq!(hit(x, y, 1000, 700, 8, 6), expected);
        }
    }

    #[test]
    fn maximized_caption_leaves_three_client_buttons_and_no_resize_edges() {
        for width in [390, 1000, 1920] {
            for y in [0, HEIGHT - 1] {
                assert_eq!(hit(0, y, width, 700, 0, 0), HTCAPTION);
                assert_eq!(hit(width - 139, y, width, 700, 0, 0), HTCAPTION);
                for x in width - 138..width {
                    assert_eq!(hit(x, y, width, 700, 0, 0), HTCLIENT);
                }
            }
            assert_eq!(hit(0, HEIGHT, width, 700, 0, 0), HTCLIENT);
            assert_eq!(hit(width - 1, 699, width, 700, 0, 0), HTCLIENT);
        }
    }
}
