//! Single-window setup. All file and registration work runs outside the message pump.
#![allow(unsafe_op_in_unsafe_fn)]
mod legacy;
mod paint;
use crate::{
    integration,
    lifecycle::{Plan, ResultOf, err},
};
use std::result::Result::Ok;
use std::{
    cell::RefCell,
    path::Path,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver},
    time::Instant,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::{Gdi::*, GdiPlus::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

const W: i32 = 780;
const H: i32 = 452;
const TITLE: *const u16 = w!("x2zapret · Мастер установки");
type Rect = (i32, i32, i32, i32);
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
pub fn error(text: &str) {
    unsafe {
        MessageBoxW(null_mut(), wide(text).as_ptr(), TITLE, MB_ICONERROR);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Item {
    Browse,
    Desktop,
    Start,
    Primary,
    Close,
    Cancel,
}
impl Item {
    fn rect(self) -> Rect {
        match self {
            Self::Browse => (320, 157, 420, 48),
            Self::Desktop => (320, 237, 420, 32),
            Self::Start => (320, 276, 420, 32),
            Self::Primary => (542, 368, 198, 48),
            Self::Close => (728, 10, 40, 36),
            Self::Cancel => (392, 368, 130, 48),
        }
    }
}
enum Stage {
    Ready,
    Busy,
    Done,
}
enum Event {
    Progress(u32),
    Finished(ResultOf<()>),
}
struct Wizard {
    plan: Plan,
    stage: Stage,
    scale: f32,
    focus: Option<Item>,
    hover: Option<Item>,
    pressed: Option<Item>,
    progress: u32,
    receiver: Option<Receiver<Event>>,
    began: Instant,
    art: Option<paint::Surface>,
}
impl Wizard {
    fn new(plan: Plan, scale: f32) -> Self {
        Self {
            plan,
            stage: Stage::Ready,
            scale,
            focus: None,
            hover: None,
            pressed: None,
            progress: 0,
            receiver: None,
            began: Instant::now(),
            art: None,
        }
    }
    fn items(&self) -> &'static [Item] {
        use Item::*;
        match self.stage {
            Stage::Ready if self.plan.remove => &[Cancel, Primary, Close],
            Stage::Ready if self.plan.update => &[Desktop, Start, Primary, Cancel, Close],
            Stage::Ready => &[Browse, Desktop, Start, Primary, Cancel, Close],
            Stage::Busy => &[],
            Stage::Done if self.plan.remove => &[Primary, Close],
            Stage::Done => &[Primary, Cancel, Close],
        }
    }
    fn hit(&self, p: LPARAM) -> Option<Item> {
        let x = (p as i16 as f32 / self.scale).floor() as i32;
        let y = ((p >> 16) as i16 as f32 / self.scale).floor() as i32;
        self.items().iter().copied().find(|i| {
            let (l, t, w, h) = i.rect();
            x >= l && x < l + w && y >= t && y < t + h
        })
    }
    fn cycle(&mut self, back: bool) {
        let items = self.items();
        if items.is_empty() {
            return;
        }
        let at = self.focus.and_then(|i| items.iter().position(|v| *v == i));
        self.focus = Some(
            items[if back {
                (at.unwrap_or(0) + items.len() - 1) % items.len()
            } else {
                at.map_or(0, |i| (i + 1) % items.len())
            }],
        )
    }
    fn begin(&mut self) -> ResultOf<()> {
        let plan = self.plan.clone();
        let (send, recv) = mpsc::channel();
        std::thread::Builder::new()
            .name("x2zapret Setup".into())
            .spawn(move || {
                let result = plan.run(|v| {
                    let _ = send.send(Event::Progress(v));
                });
                let _ = send.send(Event::Finished(result));
            })
            .map_err(err)?;
        self.stage = Stage::Busy;
        self.began = Instant::now();
        self.receiver = Some(recv);
        self.progress = 0;
        self.focus = None;
        self.hover = None;
        Ok(())
    }
    fn tick(&mut self) -> ResultOf<()> {
        let Some(rx) = &self.receiver else {
            return Ok(());
        };
        let result = loop {
            match rx.try_recv() {
                Ok(Event::Progress(v)) => self.progress = v.min(100),
                Ok(Event::Finished(result)) => break result,
                Err(mpsc::TryRecvError::Empty) => return Ok(()),
                Err(_) => break Err("Рабочий поток остановился.".into()),
            }
        };
        self.receiver = None;
        self.stage = if result.is_ok() {
            Stage::Done
        } else {
            Stage::Ready
        };
        result
    }
}
thread_local! {static STATE: RefCell<Option<Wizard>>=const{RefCell::new(None)};}
fn change<T>(f: impl FnOnce(&mut Wizard) -> T) -> Option<T> {
    STATE.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}
fn px(v: i32, scale: f32) -> i32 {
    (v as f32 * scale).round() as i32
}
unsafe fn refresh(hwnd: HWND) {
    InvalidateRect(hwnd, null(), 0);
}
unsafe fn activate(hwnd: HWND, item: Item) {
    if change(|s| s.items().contains(&item)) != Some(true) {
        return;
    }
    match item {
        Item::Cancel | Item::Close => {
            DestroyWindow(hwnd);
        }
        Item::Desktop => {
            change(|s| s.plan.desktop = !s.plan.desktop);
        }
        Item::Start => {
            change(|s| s.plan.start = !s.plan.start);
        }
        Item::Browse => {
            let Some(current) = change(|s| s.plan.root.clone()) else {
                return;
            };
            if let Some(mut dir) = integration::browse(&current, hwnd) {
                if !dir.file_name().is_some_and(|f| {
                    f.eq_ignore_ascii_case("x2zapret") || f.eq_ignore_ascii_case("X2AIR")
                }) {
                    dir.push("x2zapret")
                }
                change(|s| s.plan.root = dir);
            }
        }
        Item::Primary => {
            if let Some((remove, plan)) = change(|s| {
                (
                    s.plan.remove,
                    matches!(s.stage, Stage::Done).then(|| s.plan.clone()),
                )
            }) {
                if let Some(done) = plan {
                    if !remove && let Err(e) = done.launch() {
                        error(&e);
                        return;
                    }
                    DestroyWindow(hwnd);
                } else if SetTimer(hwnd, 1, 30, None) == 0 {
                    error("Не удалось запустить таймер мастера.");
                } else if let Some(Err(e)) = change(Wizard::begin) {
                    KillTimer(hwnd, 1);
                    error(&e)
                }
            }
        }
    }
    if IsWindow(hwnd) != 0 {
        refresh(hwnd);
    }
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let dc = BeginPaint(hwnd, &mut ps);
            change(|s| paint::show(s, dc));
            EndPaint(hwnd, &ps);
        }
        WM_CLOSE => {
            if change(|s| !matches!(s.stage, Stage::Busy)) == Some(true) {
                DestroyWindow(hwnd);
            }
        }
        WM_DESTROY => PostQuitMessage(0),
        WM_DPICHANGED => {
            let scale = fit((wp as u16 as f32) / 96.);
            let r = &*(lp as *const RECT);
            change(|s| {
                s.scale = scale;
                s.art = None;
            });
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                px(W, scale),
                px(H, scale),
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            refresh(hwnd)
        }
        WM_MOUSEMOVE => {
            let hover = change(|s| {
                let old = s.hover;
                s.hover = s.hit(lp);
                (s.hover, old != s.hover)
            });
            if let Some((item, dirty)) = hover {
                SetCursor(LoadCursorW(
                    null_mut(),
                    if item.is_some() { IDC_HAND } else { IDC_ARROW },
                ));
                if dirty {
                    refresh(hwnd);
                }
            }
        }
        WM_LBUTTONDOWN => {
            let hit = change(|s| {
                s.focus = None;
                s.pressed = s.hit(lp);
                s.pressed
            })
            .flatten();
            if hit.is_some() {
                SetCapture(hwnd);
                refresh(hwnd)
            } else if change(|s| ((lp >> 16) as i16 as f32) < 46. * s.scale) == Some(true) {
                SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
            }
        }
        WM_CAPTURECHANGED => {
            change(|s| s.pressed = None);
            refresh(hwnd)
        }
        WM_LBUTTONUP => {
            let item = change(|s| s.pressed.take().filter(|v| Some(*v) == s.hit(lp))).flatten();
            ReleaseCapture();
            if let Some(item) = item {
                activate(hwnd, item)
            }
        }
        WM_KEYDOWN if lp & (1 << 30) == 0 => match wp as u16 {
            VK_ESCAPE => {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            VK_TAB | VK_UP | VK_DOWN => {
                let back = wp as u16 == VK_UP || GetKeyState(VK_SHIFT as i32) < 0;
                change(|s| s.cycle(back));
                refresh(hwnd);
            }
            VK_SPACE | VK_RETURN => {
                let item = change(|s| {
                    s.focus.or(if s.plan.remove {
                        None
                    } else {
                        Some(Item::Primary)
                    })
                })
                .flatten();
                if let Some(item) = item {
                    activate(hwnd, item)
                }
            }
            _ => {}
        },
        WM_TIMER if wp == 1 => {
            let result = change(|s| (s.tick(), s.receiver.is_none()));
            if let Some((r, true)) = result {
                KillTimer(hwnd, 1);
                if let Err(e) = r {
                    MessageBoxW(hwnd, wide(&e).as_ptr(), TITLE, MB_ICONWARNING);
                }
            }
            refresh(hwnd)
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

unsafe fn fit(scale: f32) -> f32 {
    scale
        .min((GetSystemMetrics(SM_CXSCREEN) - 16) as f32 / W as f32)
        .min((GetSystemMetrics(SM_CYSCREEN) - 64) as f32 / H as f32)
        .max(0.65)
}
pub fn show(plan: Plan) -> ResultOf<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        if !plan.update && !plan.remove && !legacy::prepare()? {
            return Ok(());
        }
        let _graphics = paint::Graphics::init()?;
        let instance = GetModuleHandleW(null());
        let class = w!("Zuya73.X2AIR.Install");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: LoadIconW(instance, std::ptr::without_provenance(1)),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            lpszClassName: class,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(err(std::io::Error::last_os_error()));
        }
        let scale = fit(GetDpiForSystem() as f32 / 96.);
        let width = px(W, scale);
        let height = px(H, scale);
        STATE.with(|cell| cell.replace(Some(Wizard::new(plan, scale))));
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class,
            TITLE,
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            (GetSystemMetrics(SM_CXSCREEN) - width) / 2,
            (GetSystemMetrics(SM_CYSCREEN) - height) / 2,
            width,
            height,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return Err(err(std::io::Error::last_os_error()));
        }
        ShowWindow(hwnd, SW_SHOWNORMAL);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        STATE.with(|cell| cell.replace(None));
    }
    Ok(())
}

pub fn preview(plan: &Plan, dir: &Path) -> ResultOf<()> {
    unsafe {
        let _graphics = paint::Graphics::init()?;
        let mut state = Wizard::new(plan.clone(), 1.);
        state.plan.root = Path::new(r"C:\Users\User\AppData\Local\Programs\x2zapret").into();
        state.plan.desktop = true;
        state.plan.start = true;
        paint::capture(&mut state, &dir.join("Setup.bmp"))?;
        state.stage = Stage::Done;
        paint::capture(&mut state, &dir.join("Setup-done.bmp"))?;
        state.stage = Stage::Ready;
        state.plan.remove = true;
        paint::capture(&mut state, &dir.join("Setup-remove.bmp"))?;
        for scale in [1., 1.25, 1.5, 2.] {
            state.scale = scale;
            for (update, remove) in [(false, false), (true, false), (true, true)] {
                state.plan.update = update;
                state.plan.remove = remove;
                state.focus = None;
                for &item in state.items() {
                    let (x, y, w, h) = item.rect();
                    let p = px(x + w / 2, scale) | (px(y + h / 2, scale) << 16);
                    state.cycle(false);
                    if state.hit(p as isize) != Some(item) || state.focus != Some(item) {
                        return Err("Проверка навигации мастера".into());
                    }
                }
            }
        }
    }
    Ok(())
}

// Exercise the same worker, channel and state transitions as the interactive window.
pub fn check_operation(plan: &Plan) -> ResultOf<()> {
    let mut state = Wizard::new(plan.clone(), 1.);
    state.begin()?;
    if !state.items().is_empty() {
        return Err("Активны кнопки во время установки".into());
    }
    while matches!(state.stage, Stage::Busy) {
        std::thread::sleep(std::time::Duration::from_millis(20));
        state.tick()?;
    }
    if state.progress != 100 || !matches!(state.stage, Stage::Done) {
        return Err("Операция мастера не завершилась".into());
    }
    Ok(())
}
