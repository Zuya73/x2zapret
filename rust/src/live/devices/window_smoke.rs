//! CI only. No hooks, focus, real controller polls, visible windows or desktop capture.
use super::*;

struct Fixture(Window);

impl Fixture {
    fn new() -> Result<Self, String> {
        let instance =
            Window::register().map_err(|_| "Не зарегистрирован класс тестового окна.")?;
        // Never call Window::open: it targets the monitor under the user's pointer.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                CLASS,
                w!("X2 live selftest"),
                WS_POPUP,
                0,
                0,
                720,
                380,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        if hwnd.is_null() {
            return Err("Не удалось создать скрытое окно самопроверки.".into());
        }
        let fixture = Self(Window {
            hwnd,
            hide_cursor: false,
            offscreen: true,
        });
        if unsafe { IsWindowVisible(hwnd) != 0 || GetFocus() == hwnd } {
            return Err("Окно самопроверки должно оставаться скрытым.".into());
        }
        Ok(fixture)
    }

    fn event(&self, message: u32, w: WPARAM, l: LPARAM) -> Result<MSG, String> {
        let hwnd = self.0.hwnd;
        let mut msg = MSG::default();
        // Both calls target the same fresh, hidden HWND in this worker's queue.
        if unsafe {
            PostMessageW(hwnd, message, w, l) == 0
                || PeekMessageW(&mut msg, hwnd, message, message, PM_REMOVE) == 0
        } || msg.hwnd != hwnd
            || msg.message != message
            || msg.wParam != w
            || msg.lParam != l
        {
            return Err("Тестовое сообщение не вернулось в своё окно.".into());
        }
        Ok(msg)
    }

    fn close(self) -> Result<(), String> {
        let hwnd = self.0.hwnd;
        drop(self);
        if unsafe { IsWindow(hwnd) } != 0 {
            return Err("Тестовое окно не закрыто.".into());
        }
        Ok(())
    }
}

fn keyboard_check() -> Result<(), String> {
    let win = Fixture::new()?;
    let mut keys = Keyboard::default();
    for (vk, scan) in [(VK_A, 0x1e), (VK_B, 0x30), (VK_B, 0x30)] {
        keys.receive(&win.event(WM_KEYDOWN, vk as usize, scan << 16)?);
    }
    if keys.held.len() != 2 || keys.maximum != 2 || keys.unique.len() != 2 {
        return Err("Клавиатура · неверная обработка сочетания или повтора.".into());
    }
    win.0.draw(0x101010, &keys.summary())?;
    for (vk, scan) in [(VK_B, 0x30), (VK_A, 0x1e)] {
        keys.receive(&win.event(WM_KEYUP, vk as usize, scan << 16)?);
    }
    if !keys.held.is_empty() {
        return Err("Клавиатура · клавиши остались нажаты.".into());
    }
    win.close()
}

fn mouse_check() -> Result<(), String> {
    let win = Fixture::new()?;
    let mut mouse = Mouse::default();
    for (message, param) in [
        (WM_MOUSEMOVE, 0),
        (WM_LBUTTONDOWN, 0),
        (WM_LBUTTONDBLCLK, 0),
        (WM_RBUTTONDOWN, 0),
        (WM_MBUTTONDOWN, 0),
        (WM_XBUTTONDOWN, 1 << 16),
        (WM_XBUTTONDOWN, 2 << 16),
        (WM_MOUSEWHEEL, 120 << 16),
    ] {
        mouse.receive(&win.event(message, param, 0)?);
    }
    if mouse.clicks != [2, 1, 1, 1, 1]
        || mouse.doubles != 1
        || mouse.wheel != 120
        || mouse.moves.len() != 1
    {
        return Err("Мышь · неверный подсчёт движения, кнопок или колеса.".into());
    }
    win.0.draw(0x101010, &mouse.read())?;
    win.close()
}

fn screen_check() -> Result<(), String> {
    let win = Fixture::new()?;
    for pattern in 0..3 {
        win.0.paint(0, "", Some(pattern))?;
    }
    let mut color = 0;
    for (index, expected) in [0x000000, 0xffffff, 0x0000ff, 0x00ff00, 0xff0000, 0x808080]
        .into_iter()
        .enumerate()
    {
        if color != index || COLORS[color] != expected {
            return Err("Экран · нарушен порядок цветов.".into());
        }
        win.0.draw(COLORS[color], "")?;
        let msg = match index % 3 {
            0 => win.event(WM_KEYDOWN, VK_SPACE as usize, 0)?,
            1 => win.event(WM_LBUTTONDOWN, 0, 0)?,
            _ => win.event(WM_KEYDOWN, VK_RIGHT as usize, 0)?,
        };
        color = screen_event(&msg, color, 6).ok_or("Экран · раннее завершение.")?;
    }
    if color != 0
        || screen_event(&win.event(WM_KEYDOWN, VK_LEFT as usize, 0)?, 0, 6) != Some(5)
        || screen_event(&win.event(WM_KEYDOWN, VK_RIGHT as usize, 1 << 30)?, 5, 6) != Some(5)
        || screen_event(&win.event(WM_RBUTTONDOWN, 0, 0)?, 0, 6).is_some()
        || screen_event(&win.event(WM_KEYDOWN, VK_ESCAPE as usize, 0)?, 0, 6).is_some()
    {
        return Err("Экран · ошибка навигации.".into());
    }
    win.close()
}

fn controller_check() -> Result<(), String> {
    let mut pad = Pad::default();
    let mut state = XINPUT_STATE::default();
    if pad
        .decode(0, Duration::ZERO, ERROR_DEVICE_NOT_CONNECTED, state)
        .is_ok()
    {
        return Err("Геймпад · не распознано отсутствие устройства.".into());
    }
    state.Gamepad.sThumbLX = -16384;
    state.Gamepad.wButtons = XINPUT_GAMEPAD_A;
    pad.decode(0, Duration::from_secs(4), 0, state)?;
    state.Gamepad.sThumbLX = i16::MIN;
    state.Gamepad.wButtons = XINPUT_GAMEPAD_B;
    state.Gamepad.bRightTrigger = 255;
    let report = pad.decode(0, Duration::from_secs(5), 0, state)?;
    if pad.left != 50.
        || pad.right != 0.
        || pad.seen.count_ones() != 2
        || !report.contains("RT 100%")
        || !report.contains("Кнопки B")
    {
        return Err("Геймпад · неверный расчёт дрейфа, кнопок или курка.".into());
    }
    Ok(())
}

pub(super) fn check() -> Report {
    keyboard_check()?;
    mouse_check()?;
    screen_check()?;
    controller_check()?;
    Ok("Клавиатура · скрытое окно, сочетание, повтор и отпускание\nМышь · скрытое окно, пять кнопок, двойной щелчок, движение и колесо\nЭкран · шесть заливок и три шаблона в памяти, переключение и выход\nГеймпад · синтетический XInput, отключение, дрейф, кнопки и курок\nПропущено · физические устройства и осмотр монитора".into())
}

#[cfg(test)]
#[test]
fn verify_hidden_windows_and_controller() {
    super::smoke().unwrap();
}
