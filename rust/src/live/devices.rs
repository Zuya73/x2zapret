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

const COLORS: [u32; 6] = [0x000000, 0xffffff, 0x0000ff, 0x00ff00, 0xff0000, 0x808080];

struct Window {
    hwnd: HWND,
    hide_cursor: bool,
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
    fn open(screen: bool) -> Result<Self, String> {
        unsafe {
            let instance = GetModuleHandleW(null());
            if instance.is_null() {
                return Err(last_error());
            }
            let name = w!("X2LivePeripheralWindow");
            let class = WNDCLASSW {
                lpfnWndProc: Some(DefWindowProcW),
                hInstance: instance,
                lpszClassName: name,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                style: CS_DBLCLKS,
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 && GetLastError() != ERROR_CLASS_ALREADY_EXISTS {
                return Err(last_error());
            }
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
                name,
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
            })
        }
    }

    fn draw(&self, bg: u32, text: &str) -> Result<(), String> {
        unsafe {
            let mut rect = RECT::default();
            if GetClientRect(self.hwnd, &mut rect) == 0 {
                return Err(last_error());
            }
            if rect.right < 1 || rect.bottom < 1 {
                return Ok(());
            }
            let dc = GetDC(self.hwnd);
            if dc.is_null() {
                return Err(last_error());
            }
            // A memory DC avoids flicker while the meter or controller text changes.
            let mem = CreateCompatibleDC(dc);
            let bmp = CreateCompatibleBitmap(dc, rect.right, rect.bottom);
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
                DrawTextW(
                    target,
                    chars.as_ptr(),
                    chars.len() as i32,
                    &mut area,
                    DT_LEFT | DT_NOPREFIX | DT_WORDBREAK,
                );
                if !old.is_null() {
                    SelectObject(target, old);
                }
                if !font.is_null() {
                    DeleteObject(font);
                }
            }
            if target == mem {
                painted &= BitBlt(dc, 0, 0, rect.right, rect.bottom, mem, 0, 0, SRCCOPY) != 0;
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
        let key = ((msg.lParam as u32 >> 16) & 0x1ff).max(1);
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
        if self.last[button].is_some_and(|t| msg.time.wrapping_sub(t) < 50) {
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
            "Левая {l} · правая {r} · средняя {m} · X1 {x1} · X2 {x2}\nДвойные щелчки {} · повторы до 50 мс {} · колесо {:.1}\n\nСобытия движения за 1 с {} · пик {} Гц\nWindows может объединять события. Повторы не доказывают неисправность.",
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
        self.seen |= p.wButtons;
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
            "{mode}\n\nСтики L {l:.1}%  R {r:.1}% · LT {:.0}%  RT {:.0}%\nКнопки {keys}\n\n{}",
            p.bLeftTrigger as f64 / 2.55,
            p.bRightTrigger as f64 / 2.55,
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
    let screen = id == "screen";
    let window = Window::open(screen)?;
    let start = Instant::now();
    let mut keyboard = Keyboard::default();
    let mut mouse = Mouse::default();
    let mut pad = Pad::default();
    let mut color = 0;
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
            if unsafe { PeekMessageW(&mut msg, window.hwnd, 0, 0, PM_REMOVE) } == 0 {
                break;
            }
            let key = msg.message == WM_KEYDOWN && msg.lParam & (1 << 30) == 0;
            if matches!(msg.message, WM_QUIT | WM_CLOSE) || key && msg.wParam == VK_ESCAPE as usize
            {
                break 'poll;
            }
            if matches!(msg.message, WM_PAINT | WM_SIZE) {
                dirty = true;
            }
            match id {
                "keyboard" => keyboard.receive(&msg),
                "mouse" => mouse.receive(&msg),
                "screen" => {
                    if msg.message == WM_RBUTTONDOWN {
                        break 'poll;
                    }
                    if key && msg.wParam == VK_LEFT as usize {
                        color = (color + 5) % 6;
                        dirty = true;
                    }
                    if matches!(msg.message, WM_LBUTTONDOWN | WM_LBUTTONDBLCLK)
                        || key
                            && (msg.wParam == VK_RIGHT as usize || msg.wParam == VK_SPACE as usize)
                    {
                        color = (color + 1) % 6;
                        dirty = true;
                    }
                }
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
        let text = match id {
            "keyboard" => format!(
                "Клавиатура   ·   Esc — закончить\n\n{}\n\nНажаты  {}",
                keyboard.summary(),
                keyboard
                    .held
                    .values()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" + ")
            ),
            "mouse" => format!("Мышь   ·   Esc — закончить\n\n{}", mouse.read()),
            "gamepad" => format!(
                "XInput   ·   Esc — закончить\n\n{}",
                pad.read(index, start.elapsed())?
            ),
            "audio" => {
                let audio = mic.as_mut().ok_or("Микрофон не выбран.")?;
                audio.poll()?;
                let bar = (audio.current * 0.4).round() as usize;
                format!(
                    "Микрофон   ·   Esc — закончить\n\nГоворите ещё {} с\nУровень {:.1}% · пик {:.1}%\n\n{}{}",
                    20u64.saturating_sub(start.elapsed().as_secs()),
                    audio.current,
                    audio.peak,
                    "▰".repeat(bar),
                    "▱".repeat(40 - bar)
                )
            }
            _ => String::new(),
        };
        if dirty || text != previous {
            window.draw(if screen { COLORS[color] } else { 0x101010 }, &text)?;
            previous = text;
            dirty = false;
        }
        std::thread::sleep(Duration::from_millis(32));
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
            Ok(format!("Пик {:.1}%. {note}", mic.peak))
        }
        "gamepad" if start.elapsed().as_secs() < 5 => {
            Ok("Замер дрейфа остановлен до завершения 5 секунд.".into())
        }
        "gamepad" => Ok(pad.summary()),
        "mouse" => Ok(mouse.read()),
        "keyboard" => Ok(keyboard.summary()),
        _ => Ok("Проверка экрана завершена. Для оценки осмотрите пиксели на каждом цвете.".into()),
    }
}
