//! Device test window owned by the worker thread. Input is local to this window only.
use super::{audio::Mic, metrics::drift};
use crate::api::{Context, Report};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Input::{KeyboardAndMouse::*, XboxController::*},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

mod patterns;
mod window_smoke;

pub(super) fn smoke() -> Report {
    // Separate message queue: the CI checks never consume the main window's messages.
    std::thread::Builder::new()
        .name("live-window-check".into())
        .spawn(window_smoke::check)
        .map_err(|_| "Не удалось запустить проверку окон.")?
        .join()
        .map_err(|_| "Остановлена проверка окон.")?
}

const CLASS: *const u16 = w!("X2LivePeripheralWindow");
const COLORS: [u32; 6] = [0x000000, 0xffffff, 0x0000ff, 0x00ff00, 0xff0000, 0x808080];

struct Window {
    hwnd: HWND,
    hide_cursor: bool,
    offscreen: bool,
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            if self.hide_cursor {
                ShowCursor(1);
            }
            if IsWindow(self.hwnd) != 0 {
                DestroyWindow(self.hwnd);
            }
        }
    }
}

fn last_error() -> String {
    std::io::Error::last_os_error().to_string()
}
impl Window {
    fn register() -> Result<HINSTANCE, String> {
        unsafe {
            let instance = GetModuleHandleW(null());
            if instance.is_null() {
                return Err(last_error());
            }
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: instance,
                lpszClassName: CLASS,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                style: CS_DBLCLKS,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(last_error());
            }
            Ok(instance)
        }
    }

    fn open(screen: bool) -> Result<Self, String> {
        let instance = Self::register()?;
        unsafe {
            let mut cursor = POINT::default();
            if GetCursorPos(&mut cursor) == 0 {
                return Err(last_error());
            }
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return Err(last_error());
            }
            let bounds = if screen { info.rcMonitor } else { info.rcWork };
            let mut width = bounds.right - bounds.left;
            let mut height = bounds.bottom - bounds.top;
            let (mut x, mut y) = (bounds.left, bounds.top);
            if !screen {
                x += (width - 720).max(0) / 2;
                y += (height - 380).max(0) / 2;
                width = width.min(720);
                height = height.min(380);
            }
            let hwnd = CreateWindowExW(
                if screen { WS_EX_TOPMOST } else { 0 },
                CLASS,
                w!("X2 Tools  ·  Проверка устройств"),
                WS_VISIBLE
                    | if screen {
                        WS_POPUP
                    } else {
                        WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX
                    },
                x,
                y,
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
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            if screen {
                ShowCursor(0);
            }
            Ok(Self {
                hwnd,
                hide_cursor: screen,
                offscreen: false,
            })
        }
    }

    fn draw(&self, bg: u32, text: &str) -> Result<(), String> {
        self.paint(bg, text, None)
    }
    fn paint(&self, bg: u32, text: &str, pattern: Option<usize>) -> Result<(), String> {
        unsafe {
            let mut rect = RECT::default();
            if GetClientRect(self.hwnd, &mut rect) == 0 {
                return Err(last_error());
            }
            if rect.right < 1 || rect.bottom < 1 {
                return if self.offscreen {
                    Err("У тестового окна нет клиентской области.".into())
                } else {
                    Ok(())
                };
            }
            let dc = GetDC(self.hwnd);
            if dc.is_null() {
                return Err(last_error());
            }
            // A memory DC avoids flicker while the meter or controller text changes.
            let mem = CreateCompatibleDC(dc);
            let bmp = CreateCompatibleBitmap(dc, rect.right, rect.bottom);
            if self.offscreen && (mem.is_null() || bmp.is_null()) {
                if !bmp.is_null() {
                    DeleteObject(bmp);
                }
                if !mem.is_null() {
                    DeleteDC(mem);
                }
                ReleaseDC(self.hwnd, dc);
                return Err("Не удалось создать тестовый буфер.".into());
            }
            let target = if mem.is_null() || bmp.is_null() {
                dc
            } else {
                mem
            };
            let previous = if target == mem {
                SelectObject(mem, bmp)
            } else {
                null_mut()
            };
            let brush = GetStockObject(DC_BRUSH);
            SetDCBrushColor(target, bg);
            let mut painted = FillRect(target, &rect, brush) != 0;
            if let Some(index) = pattern {
                painted &= patterns::draw(target, rect, index);
            }
            if !text.is_empty() {
                let font = CreateFontW(
                    -21,
                    0,
                    0,
                    0,
                    FW_MEDIUM as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    CLEARTYPE_QUALITY as u32,
                    0,
                    w!("Segoe UI"),
                );
                let old = if !font.is_null() {
                    SelectObject(target, font)
                } else {
                    null_mut()
                };
                SetBkMode(target, TRANSPARENT as i32);
                SetTextColor(target, 0xeeeeee);
                let mut area = rect;
                area.left += 26;
                area.right -= 26;
                area.top += 24;
                let chars = text.encode_utf16().collect::<Vec<_>>();
                painted &= DrawTextW(
                    target,
                    chars.as_ptr(),
                    chars.len() as i32,
                    &mut area,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                ) != 0;
                if !old.is_null() {
                    SelectObject(target, old);
                }
                if !font.is_null() {
                    DeleteObject(font);
                }
            }
            if target == mem {
                if self.offscreen {
                    // Verify only our own in-memory bitmap. Never read or write the desktop DC.
                    let pixel = GetPixel(mem, 1, 1);
                    painted &= !previous.is_null()
                        && pixel != CLR_INVALID
                        && (pattern.is_some() || pixel == GetNearestColor(mem, bg));
                } else {
                    painted &= BitBlt(dc, 0, 0, rect.right, rect.bottom, mem, 0, 0, SRCCOPY) != 0;
                }
                SelectObject(mem, previous);
            }
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            if !mem.is_null() {
                DeleteDC(mem);
            }
            ReleaseDC(self.hwnd, dc);
            if !painted {
                return Err("Не удалось отрисовать тестовое окно.".into());
            }
            Ok(())
        }
    }
}

#[derive(Default)]
struct Keyboard {
    held: BTreeMap<u32, String>,
    unique: BTreeSet<u32>,
    maximum: usize,
}
impl Keyboard {
    fn receive(&mut self, msg: &MSG) {
        let scan = (msg.lParam as u32 >> 16) & 0x1ff;
        let key = if scan == 0 {
            0x200 | msg.wParam as u32
        } else {
            scan
        };
        match msg.message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let mut chars = [0u16; 80];
                let len = unsafe {
                    GetKeyNameTextW(msg.lParam as i32, chars.as_mut_ptr(), chars.len() as i32)
                };
                let name = if len > 0 {
                    String::from_utf16_lossy(&chars[..len as usize])
                } else {
                    format!("VK {}", msg.wParam)
                };
                self.held.insert(key, name);
                self.unique.insert(key);
                self.maximum = self.maximum.max(self.held.len());
            }
            WM_KEYUP | WM_SYSKEYUP => {
                self.held.remove(&key);
            }
            _ => {}
        }
    }
    fn summary(&self) -> String {
        format!(
            "Разных клавиш {} · максимум одновременно {}",
            self.unique.len(),
            self.maximum
        )
    }
}

#[derive(Default)]
struct Mouse {
    moves: VecDeque<Instant>,
    peak: usize,
    clicks: [u32; 5],
    last: [Option<u32>; 5],
    doubles: u32,
    rapid: u32,
    interval: Option<u32>,
    wheel: i64,
}
impl Mouse {
    fn receive(&mut self, msg: &MSG) {
        let button = match msg.message {
            WM_MOUSEMOVE => {
                self.moves.push_back(Instant::now());
                return;
            }
            WM_MOUSEWHEEL => {
                self.wheel += ((msg.wParam >> 16) as i16) as i64;
                return;
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => 0,
            WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => 1,
            WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => 2,
            WM_XBUTTONDOWN | WM_XBUTTONDBLCLK => {
                if msg.wParam >> 16 == 1 {
                    3
                } else {
                    4
                }
            }
            _ => return,
        };
        if matches!(
            msg.message,
            WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK | WM_MBUTTONDBLCLK | WM_XBUTTONDBLCLK
        ) {
            self.doubles += 1;
        }
        self.interval = self.last[button].map(|t| msg.time.wrapping_sub(t));
        if self.interval.is_some_and(|t| t < 50) {
            self.rapid += 1;
        }
        self.last[button] = Some(msg.time);
        self.clicks[button] += 1;
    }
    fn read(&mut self) -> String {
        while self
            .moves
            .front()
            .is_some_and(|t| t.elapsed() >= Duration::from_secs(1))
        {
            self.moves.pop_front();
        }
        self.peak = self.peak.max(self.moves.len());
        let [l, r, m, x1, x2] = self.clicks;
        format!(
            "Всего {} · последний интервал {}\nЛевая {l} · правая {r} · средняя {m} · X1 {x1} · X2 {x2}\nДвойные щелчки {} · повторы до 50 мс {} · колесо {:.1}\n\nСобытия движения за 1 с {} · пик {} Гц\nWindows может объединять события. Повторы не доказывают неисправность.",
            self.clicks.iter().sum::<u32>(),
            self.interval
                .map(|ms| format!("{ms} мс"))
                .unwrap_or_else(|| "—".into()),
            self.doubles,
            self.rapid,
            self.wheel as f64 / 120.,
            self.moves.len(),
            self.peak
        )
    }
}

#[derive(Default)]
struct Pad {
    left: f64,
    right: f64,
    seen: u16,
}
impl Pad {
    fn read(&mut self, index: u32, elapsed: Duration) -> Report {
        let mut state = XINPUT_STATE::default();
        let code = unsafe { XInputGetState(index, &mut state) };
        self.decode(index, elapsed, code, state)
    }
    fn decode(&mut self, index: u32, elapsed: Duration, code: u32, state: XINPUT_STATE) -> Report {
        if code != 0 {
            return Err(format!(
                "Геймпад {} недоступен. Код XInput {code}.",
                index + 1
            ));
        }
        let p = state.Gamepad;
        let l = drift(p.sThumbLX, p.sThumbLY);
        let r = drift(p.sThumbRX, p.sThumbRY);
        let mode = if elapsed.as_secs() < 5 {
            self.left = self.left.max(l);
            self.right = self.right.max(r);
            format!("Не трогайте стики ещё {} с.", 5 - elapsed.as_secs())
        } else {
            "Двигайте стики, нажимайте кнопки и курки.".into()
        };
        self.seen |= p.wButtons & 0xf3ff;
        let names = [
            "↑", "↓", "←", "→", "Start", "Back", "LS", "RS", "LB", "RB", "", "", "A", "B", "X", "Y",
        ];
        let keys = names
            .iter()
            .enumerate()
            .filter(|(i, name)| !name.is_empty() && p.wButtons & (1 << i) != 0)
            .map(|(_, n)| *n)
            .collect::<Vec<_>>()
            .join(" + ");
        Ok(format!(
            "{mode}\n\nСтики L {l:.1}%  R {r:.1}% · LT {:.0}%  RT {:.0}%\nLX {} · LY {} · RX {} · RY {}\nКнопки {keys}\n\n{}",
            p.bLeftTrigger as f64 / 2.55,
            p.bRightTrigger as f64 / 2.55,
            p.sThumbLX,
            p.sThumbLY,
            p.sThumbRX,
            p.sThumbRY,
            self.summary()
        ))
    }
    fn summary(&self) -> String {
        format!(
            "Пиковое отклонение за первые 5 с · L {:.1}% · R {:.1}%\nРазных кнопок {}. Учитывайте настройку мёртвой зоны.",
            self.left,
            self.right,
            self.seen.count_ones()
        )
    }
}

fn measures_delay(id: &str, msg: &MSG) -> bool {
    match id {
        "keyboard" => {
            matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) && msg.lParam & (1 << 30) == 0
        }
        // With CS_DBLCLKS the second button press replaces the usual DOWN message.
        "mouse" => matches!(
            msg.message,
            WM_MOUSEMOVE
                | WM_MOUSEWHEEL
                | WM_LBUTTONDOWN
                | WM_LBUTTONDBLCLK
                | WM_RBUTTONDOWN
                | WM_RBUTTONDBLCLK
                | WM_MBUTTONDOWN
                | WM_MBUTTONDBLCLK
                | WM_XBUTTONDOWN
                | WM_XBUTTONDBLCLK
        ),
        _ => false,
    }
}

fn screen_event(msg: &MSG, color: usize, count: usize) -> Option<usize> {
    let key = msg.message == WM_KEYDOWN && msg.lParam & (1 << 30) == 0;
    if msg.message == WM_RBUTTONDOWN || key && msg.wParam == VK_ESCAPE as usize {
        None
    } else if key && msg.wParam == VK_LEFT as usize {
        Some((color + count - 1) % count)
    } else if matches!(msg.message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK)
        || key && (msg.wParam == VK_RIGHT as usize || msg.wParam == VK_SPACE as usize)
    {
        Some((color + 1) % count)
    } else {
        Some(color)
    }
}

pub(super) fn test(id: &str, input: &str, ctx: &Context) -> Report {
    let index = if id == "gamepad" && !input.is_empty() {
        input
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=4).contains(n))
            .ok_or("Укажите номер от 1 до 4.")?
            - 1
    } else {
        0
    };
    let mut mic = if id == "audio" {
        Some(Mic::open()?)
    } else {
        None
    };
    let screen = matches!(id, "screen" | "patterns");
    let count = if id == "patterns" { 3 } else { COLORS.len() };
    let mut delay = super::quality::Delay::default();
    let mut color = if screen && !input.is_empty() {
        input
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=count).contains(n))
            .ok_or("Укажите номер цвета от 1 до 6.")?
            - 1
    } else {
        0
    };
    let window = Window::open(screen)?;
    let start = Instant::now();
    let mut keyboard = Keyboard::default();
    let mut mouse = Mouse::default();
    let mut pad = Pad::default();
    let mut draw_at = start;
    let mut viewed = 0u8;
    let mut dirty = true;
    let mut previous = String::new();
    let mut msg = MSG::default();
    let limit = Duration::from_secs(if id == "audio" { 20 } else { 300 });
    'poll: while start.elapsed() < limit
        && !ctx.cancelled()
        && unsafe { IsWindow(window.hwnd) } != 0
    {
        // Process only this window's messages. No global input hooks or recording.
        for _ in 0..256 {
            if unsafe { PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) } == 0 {
                break;
            }
            // Service system helper windows on this thread without inspecting their input.
            if msg.hwnd != window.hwnd && msg.message != WM_QUIT {
                unsafe {
                    DispatchMessageW(&msg);
                }
                continue;
            }
            let key = msg.message == WM_KEYDOWN && msg.lParam & (1 << 30) == 0;
            if matches!(msg.message, WM_QUIT | WM_CLOSE) || key && msg.wParam == VK_ESCAPE as usize
            {
                break 'poll;
            }
            if matches!(msg.message, WM_PAINT | WM_SIZE) {
                dirty = true;
            }
            if measures_delay(id, &msg) {
                delay.push(msg.time, unsafe {
                    windows_sys::Win32::System::SystemInformation::GetTickCount()
                });
            }
            match id {
                "keyboard" if msg.message == WM_RBUTTONDOWN => {
                    keyboard = Keyboard::default();
                    delay = Default::default();
                }
                "keyboard" => keyboard.receive(&msg),
                "mouse" if key && msg.wParam == VK_R as usize => {
                    mouse = Mouse::default();
                    delay = Default::default();
                }
                "mouse" => mouse.receive(&msg),
                "screen" | "patterns" => match screen_event(&msg, color, count) {
                    None => break 'poll,
                    Some(next) => {
                        dirty |= next != color;
                        color = next;
                    }
                },
                _ => {}
            }
            unsafe {
                DispatchMessageW(&msg);
            }
            if unsafe { IsWindow(window.hwnd) } == 0 {
                break 'poll;
            }
        }
        if unsafe { GetFocus() } != window.hwnd {
            keyboard.held.clear();
        }
        // Drain movement messages at their arrival rate. Redraw only at the UI cadence.
        let now = Instant::now();
        if !dirty && now < draw_at {
            let timeout = (draw_at - now).as_millis() as u32 + 1;
            if unsafe {
                MsgWaitForMultipleObjectsEx(0, null(), timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
            } == WAIT_FAILED
            {
                return Err(last_error());
            }
            continue;
        }
        draw_at = now + Duration::from_millis(32);
        let mut text = match id {
            "keyboard" => format!(
                "Клавиатура · Esc — выход · правая кнопка — сброс\n\n{}\n\nНажаты ({})  {}",
                keyboard.summary(),
                keyboard.held.len(),
                keyboard
                    .held
                    .values()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" + ")
            ),
            "mouse" => format!("Мышь   ·   Esc — выход   ·   R — сброс\n\n{}", mouse.read()),
            "gamepad" => format!(
                "XInput   ·   Esc — закончить\n\n{}",
                pad.read(index, start.elapsed())?
            ),
            "audio" => {
                let audio = mic.as_mut().ok_or("Микрофон не выбран.")?;
                audio.poll()?;
                let bar = (audio.current * 0.4).round() as usize;
                format!(
                    "Микрофон   ·   Esc — закончить\n\n{} Осталось {} с\nУровень {:.1}% · пик {:.1}%\n\n{}{}",
                    audio.levels.instruction(),
                    20u64.saturating_sub(start.elapsed().as_secs()),
                    audio.current,
                    audio.peak,
                    "▰".repeat(bar),
                    "▱".repeat(40 - bar)
                )
            }
            _ => String::new(),
        };
        if matches!(id, "mouse" | "keyboard") {
            text += &format!("\n\n{}", delay.report());
        }
        if dirty || text != previous {
            if id == "patterns" {
                window.paint(0, "", Some(color))?;
            } else {
                window.draw(if screen { COLORS[color] } else { 0x101010 }, &text)?;
            }
            if screen {
                viewed |= 1 << color;
            }
            previous = text;
            dirty = false;
        }
    }
    match id {
        "audio" => {
            let mic = mic.ok_or("Нет данных микрофона.")?;
            if mic.samples == 0 {
                return Err("Нет данных. Проверьте устройство и разрешения Windows.".into());
            }
            let note = if mic.peak >= 99. {
                "Возможна перегрузка. Уменьшите усиление."
            } else if mic.peak < 0.4 {
                "Сигнал слабый. Проверьте источник и кнопку отключения."
            } else {
                "Сигнал зарегистрирован."
            };
            Ok(format!(
                "Пик {:.1}%. {note}\n{}",
                mic.peak,
                mic.levels.report()
            ))
        }
        "gamepad" if start.elapsed().as_secs() < 5 => {
            Ok("Замер дрейфа остановлен до завершения 5 секунд.".into())
        }
        "gamepad" => Ok(pad.summary()),
        "mouse" => Ok(format!("{}\n{}", mouse.read(), delay.report())),
        "keyboard" => Ok(format!("{}\n{}", keyboard.summary(), delay.report())),
        "patterns" => Ok(format!(
            "Показано шаблонов {} из 3. Оцените равномерность градиента, различимость тёмных и светлых оттенков, чёткость полос при родном разрешении экрана.",
            viewed.count_ones()
        )),
        _ => Ok(format!(
            "Показано цветов {} из 6. Оцените пиксели визуально на каждом цвете.",
            viewed.count_ones()
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delay_includes_double_clicks_and_system_keys_but_skips_repeats() {
        let mut msg = MSG::default();
        for message in [
            WM_LBUTTONDBLCLK,
            WM_RBUTTONDBLCLK,
            WM_MBUTTONDBLCLK,
            WM_XBUTTONDBLCLK,
        ] {
            msg.message = message;
            assert!(measures_delay("mouse", &msg));
            assert!(!measures_delay("keyboard", &msg));
        }
        for message in [WM_KEYDOWN, WM_SYSKEYDOWN] {
            msg.message = message;
            msg.lParam = 0;
            assert!(measures_delay("keyboard", &msg));
            assert!(!measures_delay("mouse", &msg));
            msg.lParam = 1 << 30;
            assert!(!measures_delay("keyboard", &msg));
        }
    }

    #[test]
    fn click_intervals_are_per_button_and_survive_timer_wrap() {
        let mut mouse = Mouse::default();
        for (message, time) in [
            (WM_LBUTTONDOWN, u32::MAX - 10),
            (WM_RBUTTONDOWN, 1),
            (WM_LBUTTONDBLCLK, 10),
            (WM_LBUTTONDOWN, 60),
        ] {
            mouse.receive(&MSG {
                message,
                time,
                ..Default::default()
            });
        }
        assert_eq!(mouse.clicks, [3, 1, 0, 0, 0]);
        assert_eq!(mouse.interval, Some(50));
        assert_eq!(mouse.doubles, 1);
        assert_eq!(mouse.rapid, 1);
    }
    #[test]
    fn keyboard_repeats_and_extended_scan_codes() {
        let mut keys = Keyboard::default();
        for scan in [0x1c, 0x1c, 0x11c] {
            keys.receive(&MSG {
                message: WM_KEYDOWN,
                lParam: scan << 16,
                ..Default::default()
            });
        }
        assert_eq!(
            (keys.held.len(), keys.maximum, keys.unique.len()),
            (2, 2, 2)
        );
        keys.receive(&MSG {
            message: WM_KEYUP,
            lParam: 0x11c << 16,
            ..Default::default()
        });
        assert!(keys.held.contains_key(&0x1c));
        assert_eq!(keys.held.len(), 1);
    }
}
