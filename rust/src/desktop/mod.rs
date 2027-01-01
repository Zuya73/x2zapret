#![allow(unsafe_op_in_unsafe_fn)]
mod draw;
use draw::{Area, Canvas, Resources, Style};
use std::{
    cell::RefCell,
    fs,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{EM_SETLIMITTEXT, EM_SETREADONLY},
        Input::KeyboardAndMouse::*,
        Shell::*,
        WindowsAndMessaging::*,
    },
};
use x2zapret_rust::{
    api::*,
    catalog::{self},
    connection::{self, Engine},
    interaction, maintenance,
    settings::{self, Fallible, Layout, err},
};
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
#[derive(Clone, Debug)]
enum Cmd {
    Page(&'static str),
    Run(&'static str),
    Preset(presets::Control),
    Category(&'static str),
    Search,
    ClearQuery,
    Recent,
    Jump,
    JumpTo(&'static str),
    Dense,
    SelectTool(usize),
    Adjacent(isize),
    History(i32),
    Star(&'static str),
    Profile(usize),
    Next(i32),
    List(usize),
    Theme,
    Narrow,
    Compact,
    Pin,
    Opacity,
    Option(&'static str),
    Export,
    Filter,
    Cancel,
    Exit,
    Tray,
    Save,
    Folder,
    Favorites,
    Card(&'static str),
    MoveCard(usize, usize),
    ClearNotices,
    Channel(&'static str),
}
const NAV: [(&str, &str, &str); 7] = [
    ("Home", "Обзор", "\u{e80f}"),
    ("Tests", "Автоподбор", "\u{e945}"),
    ("Strategies", "Профили", "\u{e8fd}"),
    ("Diagnostics", "Диагностика", "\u{e9d9}"),
    ("Tools", "X2 Tools", "\u{e90f}"),
    ("Settings", "Настройки", "\u{e713}"),
    ("Logs", "Журнал", "\u{e81c}"),
];
pub fn fatal(e: &str) {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|a| a == "--smoke" || a == "--ui-smoke")
    {
        let _ = fs::write("smoke-error.txt", e);
        return;
    }
    unsafe {
        MessageBoxW(
            null_mut(),
            wide(e).as_ptr(),
            wide("x2zapret").as_ptr(),
            MB_ICONERROR,
        );
    }
}
mod events;
mod jobs;
mod jump;
mod navigation;
mod pages;
mod presets;
mod shell;
mod smoke;
mod stress;
mod tool_controls;
mod view;
mod workspace;
use serde_json::{Value, json};
use std::collections::BTreeMap;
const VERSION: &str = env!("CARGO_PKG_VERSION");
fn diagnostic_progress() -> Option<String> {
    x2zapret_rust::loadtest::progress()
        .or_else(x2zapret_rust::miner::progress)
        .or_else(x2zapret_rust::timeline::progress)
}
struct Job {
    started: Instant,
    key: &'static str,
    worker: thread::JoinHandle<Report>,
    id: &'static str,
    label: &'static str,
}
struct App {
    hwnd: HWND,
    field: HWND,
    report: HWND,
    icons: Option<Resources>,
    tray: bool,
    data: PathBuf,
    bundle: PathBuf,
    opts: Value,
    layout: Layout,
    engine: Arc<Mutex<Engine>>,
    active: Option<String>,
    background: bool,
    edited_list: Option<String>,
    original_ports: String,
    has_report: bool,
    page: &'static str,
    category: &'static str,
    offset: usize,
    list: usize,
    query: String,
    tools_return: Option<navigation::Selection>,
    cursor: usize,
    nav: navigation::Navigation,
    logs: Vec<(bool, String)>,
    only_errors: bool,
    results: BTreeMap<&'static str, String>,
    job: Option<Job>,
    cancel: Arc<AtomicBool>,
    closing: bool,
    next_check: Instant,
    scheduled: Instant,
    tick: Instant,
    hits: Vec<(Area, Cmd)>,
    pointer: (i32, i32),
    wheel: i32,
    back: Option<draw::Surface>,
    previous: Option<usize>,
    motion: Option<Instant>,
    reduce_motion: bool,
    press: Option<usize>,
    caption_press: Option<usize>,
    system_light: bool,
    stress: x2zapret_rust::stress::Options,
    gpu_level: u8,
    params: BTreeMap<&'static str, String>,
    notices: Vec<(Instant, &'static str, String)>,
    unread: usize,
    metrics: workspace::Metrics,
    taskbar_message: u32,
    normal_size: (i32, i32),
    maximized: bool,
    focus: Option<usize>,
    w: i32,
    h: i32,
}
fn toggle(list: &mut Vec<String>, id: &str) {
    if list.iter().any(|s| s == id) {
        list.retain(|s| s != id)
    } else {
        list.push(id.into())
    }
}
fn same_list(saved: &str, on_disk: &str) -> bool {
    // Pasted text can leave a BOM in the editor even after a successful save.
    let normalize = |text: &str| text.trim_start_matches('\u{feff}').replace("\r\n", "\n");
    normalize(saved) == normalize(on_disk)
}
fn get(field: HWND) -> String {
    unsafe {
        let mut buf = vec![0; GetWindowTextLengthW(field) as usize + 1];
        let n = GetWindowTextW(field, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}
fn set(field: HWND, s: &str) {
    unsafe {
        SetWindowTextW(
            field,
            wide(&s.replace("\r\n", "\n").replace('\n', "\r\n")).as_ptr(),
        );
    }
}
impl App {
    fn light(&self) -> bool {
        self.opts["theme"] == "Light" || (self.opts["theme"] == "System" && self.system_light)
    }
    fn side(&self) -> i32 {
        if self.layout.narrow { 72 } else { 218 }
    }
    fn busy(&self) -> bool {
        self.job.is_some()
    }
    fn title(&self) -> &'static str {
        catalog::find(self.page)
            .map(|e| e.title)
            .unwrap_or(match self.page {
                "lists" => "Пользовательские списки",
                "ports" => "Порты и пакеты",
                _ => "X2 Tools",
            })
    }
    fn actions(&self) -> Vec<Action> {
        if let Some(m) = catalog::module(self.page) {
            return (m.actions)(self.page);
        }
        match self.page {
            "Tests" => vec![
                ("quick", "Быстрый · 5 профилей", true),
                ("full", "Полный · 24 профиля", true),
                ("selected", "Текущий профиль", true),
                ("dpi-selected", "DPI · текущий", true),
                ("dpi", "DPI · все профили", true),
                ("apply", "Применить рекомендацию", true),
                ("result", "Последний результат", false),
            ],
            "Diagnostics" => vec![
                ("verify", "Проверить файлы", false),
                ("service-status", "Состояние службы", false),
                ("service-on", "Включить фоновую службу", true),
                ("service-off", "Удалить фоновую службу", true),
                ("check", "Discord и YouTube", false),
            ],
            _ => vec![],
        }
    }
    fn dirty(&self) {
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }
    fn log_matches(&self, row: &(bool, String), query: &str) -> bool {
        (!self.only_errors || row.0) && (query.is_empty() || row.1.to_lowercase().contains(query))
    }
    fn say(&mut self, failed: bool, msg: String) {
        let removed = (self.logs.len() >= 200).then(|| self.logs.remove(0));
        let row = (
            failed,
            format!(
                "{}   {}",
                workspace::clock(),
                msg.chars().take(2400).collect::<String>()
            ),
        );
        // A filtered-out message can still evict a visible row at the limit.
        let refresh = self.page == "Logs" && {
            let query = self.query.to_lowercase();
            self.log_matches(&row, &query)
                || removed
                    .as_ref()
                    .is_some_and(|old| self.log_matches(old, &query))
        };
        self.logs.push(row);
        if refresh {
            self.output();
        }
        self.dirty()
    }
    fn update(&mut self, key: &str, v: Value) -> Fallible<()> {
        settings::change(&self.data, key, v)?;
        self.refresh_options(settings::load(&self.data)?);
        Ok(())
    }
    fn update_layout(&mut self, edit: impl FnOnce(&mut Layout)) -> Fallible<()> {
        // A later successful save must not silently include a failed change.
        let mut next = self.layout.clone();
        edit(&mut next);
        next.save(&self.data)?;
        self.layout = next;
        Ok(())
    }
    fn refresh_options(&mut self, opts: Value) {
        // A restore can finish while a port tab is open. Refresh an untouched
        // field, but never replace a draft or advance its conflict baseline.
        self.opts = opts;
        if self.page == "ports" && self.original_ports != self.port_value() && !self.unsaved() {
            self.load_ports();
        }
    }
    fn handle(&mut self, cmd: Cmd) -> Fallible<()> {
        if self.busy()
            && !matches!(
                cmd,
                Cmd::Cancel
                    | Cmd::Exit
                    | Cmd::Tray
                    | Cmd::Favorites
                    | Cmd::Recent
                    | Cmd::ClearQuery
                    | Cmd::Page(_)
                    | Cmd::Next(_)
                    | Cmd::Search
                    | Cmd::Jump
                    | Cmd::JumpTo(_)
                    | Cmd::Dense
                    | Cmd::SelectTool(_)
                    | Cmd::Adjacent(_)
                    | Cmd::History(_)
                    | Cmd::Category(_)
                    | Cmd::Filter
                    | Cmd::ClearNotices
                    | Cmd::Narrow
                    | Cmd::Compact
                    | Cmd::List(_)
                    | Cmd::Star(_)
                    | Cmd::Folder
                    | Cmd::Export
            )
        {
            return Err("Дождитесь завершения операции или нажмите «Стоп» или Esc.".into());
        }
        self.focus = None;
        match cmd {
            Cmd::Page(id) => self.open_page(id),
            Cmd::Search => self.open_catalog(""),
            Cmd::Recent => self.open_catalog("Недавние"),
            Cmd::ClearQuery => {
                if matches!(self.page, "Tools" | "Logs" | "notifications") {
                    self.query.clear();
                    set(self.field, "");
                    if self.page == "Tools" {
                        self.choose_tool(0);
                    } else {
                        self.output();
                    }
                }
            }
            Cmd::Jump => unsafe { self.show_jump() },
            Cmd::JumpTo(id) => self.jump_to(id)?,
            Cmd::Dense => {
                if self.page == "Tools" {
                    self.update_layout(|layout| layout.dense ^= true)?;
                    self.choose_tool(self.cursor);
                }
            }
            Cmd::SelectTool(index) => self.choose_tool(index),
            Cmd::History(dir) => self.move_history(dir),
            Cmd::Adjacent(step) => self.adjacent(step),
            Cmd::Favorites => self.open_catalog("Избранное"),
            Cmd::ClearNotices => {
                self.notices.clear();
                self.unread = 0;
                self.output()
            }
            Cmd::Channel(name) => self.update_layout(|layout| toggle(&mut layout.muted, name))?,
            Cmd::Card(id) => {
                if self.layout.visible_cards.len() == 1 && self.layout.visible_cards[0] == id {
                    return Err("Оставьте хотя бы одну карточку".into());
                }
                self.update_layout(|layout| toggle(&mut layout.visible_cards, id))?;
            }
            Cmd::MoveCard(a, b) => {
                if a.max(b) < self.layout.visible_cards.len() {
                    self.update_layout(|layout| layout.visible_cards.swap(a, b))?;
                }
            }
            Cmd::Run(key) => self.launch(key, false)?,
            Cmd::Preset(control) => self.select_preset(control)?,
            Cmd::Star(id) => {
                let previous = (self.page == "Tools").then(|| self.selection());
                self.update_layout(|layout| toggle(&mut layout.favorites, id))?;
                if let Some(selected) = previous {
                    self.restore_selection(selected);
                }
            }
            Cmd::Category(name) => self.change_category(name),
            Cmd::Profile(i) => {
                if self.active.is_some() || self.background {
                    return Err("Сначала отключите текущий профиль".into());
                }
                self.update("strategyId", json!(connection::profiles()[i].id))?;
                self.open_page("Home")
            }
            Cmd::Next(direction) => {
                let n = self.count();
                let step = self.rows();
                let offset = interaction::offset(self.offset, direction, step, n);
                if self.page == "Tools" && self.offset != offset {
                    self.cursor = offset;
                }
                self.offset = offset;
            }
            Cmd::List(i) => {
                if !matches!(self.page, "lists" | "ports") || i >= self.editor_tabs() {
                    return Err("Неизвестная вкладка редактора".into());
                }
                if i != self.list {
                    self.list = i;
                    if self.page == "ports" {
                        self.load_ports();
                    } else {
                        self.output();
                    }
                }
            }
            Cmd::Theme => self.update(
                "theme",
                json!(match self.opts["theme"].as_str() {
                    Some("Light") => "System",
                    Some("System") => "Dark",
                    _ => "Light",
                }),
            )?,
            Cmd::Narrow => self.update_layout(|layout| layout.narrow ^= true)?,
            Cmd::Compact => self.open_page(if self.page == "compact" {
                if self.tools_return.is_some() {
                    "Tools"
                } else {
                    "Home"
                }
            } else {
                "compact"
            }),
            Cmd::Pin => {
                self.update_layout(|layout| layout.pinned ^= true)?;
                unsafe { self.apply_window_effects() }
            }
            Cmd::Opacity => {
                self.update_layout(|layout| {
                    layout.opacity = Some(match layout.opacity.unwrap_or(1.0) {
                        v if v > 0.95 => 0.85,
                        v if v > 0.8 => 0.7,
                        _ => 1.0,
                    });
                })?;
                unsafe { self.apply_window_effects() }
            }
            Cmd::Option(key) => match key {
                "discordFake" | "gameFake" => {
                    let values: Vec<_> = connection::hashes()
                        .into_keys()
                        .filter(|v| v.ends_with(".bin") && !v.starts_with("ACTIVE_"))
                        .collect();
                    if values.is_empty() {
                        return Err("Нет файлов каталога".into());
                    }
                    let pos = values
                        .iter()
                        .position(|v| self.opts[key] == *v)
                        .map_or(0, |i| (i + 1) % values.len());
                    self.update(key, json!(values[pos]))?
                }
                "monitorConnection" | "autoReconnect" => {
                    let enable = self.opts[key] != true;
                    if key == "autoReconnect" && enable {
                        if unsafe {
                            MessageBoxW(self.hwnd,wide("При повторных сбоях клиент сможет перезапустить подключение и сменить профиль. Включить?").as_ptr(),wide("Автопереподключение").as_ptr(),MB_YESNO|MB_DEFBUTTON2)
                        } != IDYES
                        {
                            return Ok(());
                        }
                        self.update("monitorConnection", json!(true))?;
                    }
                    if key == "monitorConnection" && !enable {
                        self.update("autoReconnect", json!(false))?
                    }
                    self.update(key, json!(enable))?
                }
                "minimizeToTray" => self.update(key, json!(self.opts[key] != true))?,
                "ipSet" | "gameFilter" => {
                    let values: &[&str] = if key == "ipSet" {
                        &["None", "Loaded", "Any"]
                    } else {
                        &["Disabled", "Tcp", "Udp", "TcpAndUdp"]
                    };
                    let i = values
                        .iter()
                        .position(|v| self.opts[key] == *v)
                        .unwrap_or(0);
                    self.update(key, json!(values[(i + 1) % values.len()]))?
                }
                "welcome" => {
                    self.update_layout(|layout| layout.welcomed = true)?;
                    self.goto("Home")
                }
                _ => self.update_layout(|layout| toggle(&mut layout.muted, key))?,
            },
            Cmd::Export => {
                if !self.can_export() {
                    return Err("Нет готового отчёта".into());
                }
                let dir = self.data.join("reports");
                let file = dir.join(format!(
                    "{}-{}.txt",
                    self.page,
                    std::time::UNIX_EPOCH.elapsed().map_err(err)?.as_millis()
                ));
                settings::save(&file, get(self.report).as_bytes())?;
                self.say(false, format!("Сохранено в {}", file.display()));
                unsafe { self.open(&dir.to_string_lossy())? }
            }
            Cmd::Filter => {
                self.only_errors ^= true;
                self.output()
            }
            Cmd::Save => {
                if self.page == "lists" {
                    let s = get(self.report);
                    let on_disk = fs::read_to_string(
                        self.data.join("lists").join(settings::LISTS[self.list]),
                    )
                    .map_err(err)?;
                    if self
                        .edited_list
                        .as_ref()
                        .is_none_or(|old| !same_list(old, &on_disk))
                    {
                        return Err("Список изменился на диске. Скопируйте свои правки и откройте его заново.".into());
                    }
                    settings::validate_list(self.list, &s)?;
                    settings::save(
                        &self.data.join("lists").join(settings::LISTS[self.list]),
                        s.as_bytes(),
                    )?
                } else if self.page == "ports" {
                    self.refresh_options(settings::load(&self.data)?);
                    let ports = get(self.field);
                    if !settings::valid_ports(&ports) {
                        return Err("Укажите порты от 1 до 65535 через запятую или диапазон".into());
                    }
                    if self.original_ports != self.port_value() {
                        return Err("Порты изменились на диске. Скопируйте свои правки и откройте вкладку заново.".into());
                    }
                    self.update(self.port_key(), json!(ports))?;
                    // The settings writer trims spaces around comma-separated ranges.
                    self.original_ports = self.port_value().to_owned();
                    if self.original_ports != ports {
                        set(self.field, &self.original_ports);
                    }
                } else {
                    return Err("На этой странице нет редактора".into());
                }
                if self.page == "lists" {
                    self.edited_list = Some(get(self.report));
                }
                self.say(
                    false,
                    "Сохранено. Изменения вступят в силу при следующем подключении.".into(),
                );
            }
            Cmd::Folder => unsafe { self.open(&self.data.to_string_lossy())? },
            Cmd::Cancel => self.cancel.store(true, Ordering::Relaxed),
            Cmd::Tray => unsafe {
                if self.tray {
                    ShowWindow(self.hwnd, SW_HIDE);
                } else {
                    ShowWindow(self.hwnd, SW_MINIMIZE);
                }
            },
            Cmd::Exit => {
                self.closing = true;
                self.cancel.store(true, Ordering::Relaxed);
                if !self.busy() {
                    unsafe {
                        DestroyWindow(self.hwnd);
                    }
                    return Ok(());
                }
            }
        }
        Ok(())
    }
    fn unsaved(&self) -> bool {
        match self.page {
            "ports" => self.original_ports != get(self.field),
            "lists" => self
                .edited_list
                .as_ref()
                .is_some_and(|s| *s != get(self.report)),
            _ => false,
        }
    }
    fn click(&mut self, cmd: Cmd) {
        if matches!(cmd, Cmd::List(i) if i == self.list) {
            return;
        }
        if let Cmd::History(dir) = cmd
            && !self.history_available(dir)
        {
            return;
        }
        let restore_search = matches!(cmd, Cmd::Page("Tools") | Cmd::History(_) | Cmd::Compact);
        let search = restore_search
            || (self.page == "Tools" && matches!(cmd, Cmd::Star(_)))
            || matches!(
                cmd,
                Cmd::Search
                    | Cmd::ClearQuery
                    | Cmd::Favorites
                    | Cmd::Recent
                    | Cmd::Category(_)
                    | Cmd::Filter
                    | Cmd::Dense
            );
        if matches!(
            cmd,
            Cmd::Favorites
                | Cmd::Recent
                | Cmd::Page(_)
                | Cmd::History(_)
                | Cmd::JumpTo(_)
                | Cmd::Search
                | Cmd::Adjacent(_)
                | Cmd::Compact
                | Cmd::List(_)
                | Cmd::Exit
        ) && self.unsaved()
            && unsafe {
                MessageBoxW(
                    self.hwnd,
                    wide("Перейти дальше без сохранения изменений?").as_ptr(),
                    wide("Несохранённые изменения").as_ptr(),
                    MB_YESNO | MB_DEFBUTTON2,
                )
            } != IDYES
        {
            return;
        }
        if let Err(e) = self.handle(cmd) {
            self.say(true, e);
        }
        if self.closing && !self.busy() {
            return;
        }
        let place = matches!(self.page, "Tools" | "Logs" | "notifications")
            && self.query.is_empty()
            && self.focus.is_none();
        self.arrange();
        self.dirty();
        if (search && matches!(self.page, "Tools" | "Logs" | "notifications"))
            || (place && unsafe { GetFocus() } == self.hwnd)
        {
            unsafe {
                SetFocus(self.field);
                // Restoring a visit rewrites the EDIT text, resetting its caret.
                // Filtering in place must preserve an existing selection.
                if restore_search && !self.query.is_empty() {
                    let end = GetWindowTextLengthW(self.field);
                    SendMessageW(
                        self.field,
                        windows_sys::Win32::UI::Controls::EM_SETSEL,
                        end as usize,
                        end as isize,
                    );
                }
            }
        }
    }
}
pub use shell::start;

#[cfg(test)]
mod tests {
    use super::same_list;

    #[test]
    fn pasted_bom_does_not_cause_a_false_save_conflict() {
        let pasted = "\u{feff}example.org\r\n# test";
        assert!(same_list(pasted, pasted));
        assert!(same_list(pasted, "example.org\n# test"));
        assert!(same_list("example.org\n# test", pasted));
        assert!(!same_list(pasted, "\u{feff}other.example.org\n# test"));
        assert!(!same_list(pasted, "example.org\n# edited"));
    }
}
