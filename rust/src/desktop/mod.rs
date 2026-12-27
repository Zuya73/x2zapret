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
    Category(&'static str),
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
    if std::env::args().any(|a| a == "--smoke") {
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
mod shell;
mod smoke;
mod stress;
mod view;
mod workspace;
use serde_json::{Value, json};
use std::collections::BTreeMap;
const VERSION: &str = env!("CARGO_PKG_VERSION");
struct Job {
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
    page: &'static str,
    category: &'static str,
    offset: usize,
    list: usize,
    query: String,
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
    system_light: bool,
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
    fn say(&mut self, failed: bool, msg: String) {
        if self.logs.len() >= 200 {
            self.logs.remove(0);
        }
        self.logs.push((
            failed,
            format!(
                "{}   {}",
                workspace::clock(),
                msg.chars().take(2400).collect::<String>()
            ),
        ));
        self.dirty()
    }
    fn update(&mut self, key: &str, v: Value) -> Fallible<()> {
        settings::change(&self.data, key, v)?;
        self.opts = settings::load(&self.data)?;
        Ok(())
    }
    fn launch(&mut self, key: &'static str, scheduled: bool) -> Fallible<()> {
        let id = if key == "watch" {
            "Diagnostics"
        } else if scheduled {
            "updates"
        } else {
            self.page
        };
        let (_, label, confirm) = if key == "watch" {
            ("watch", "Проверка доступа", false)
        } else if scheduled {
            ("scheduled", "Проверка обновлений", false)
        } else {
            self.actions()
                .into_iter()
                .chain([
                    ("start", "Включить обход", false),
                    ("telegram","Скачать с GitHub и запустить стороннюю программу TG WS Proxy v1.12.0 для Telegram",true),
                    ("stop", "Отключить обход", false),
                    ("check", "Проверить доступ", false),
                ])
                .find(|a| a.0 == key)
                .ok_or("Недоступная операция")?
        };
        let input = if scheduled {
            String::new()
        } else {
            get(self.field)
        };
        if confirm {
            let details = match key {
                "service-on" => {
                    "Windows будет запускать сетевой модуль при загрузке компьютера от имени системы. Он продолжит работу после выхода из приложения. Для отключения выберите «Удалить фоновую службу»."
                }
                "service-off" => {
                    "Служба Rust будет остановлена и удалена вместе с её копией движка. Пользовательские настройки останутся на месте."
                }
                "tray-connect" => {
                    "При каждом входе в Windows приложение будет запускаться в трее и пытаться включать выбранный профиль."
                }
                "dpi" | "dpi-selected" => {
                    "Проверка передачи данных обращается к серверам из списка Hyperion. Отправляются только случайные тестовые данные, по 64 КиБ на запрос. Полный цикл может занять много времени и использовать значительный объём трафика. Учитывайте тариф."
                }
                "merge" => {
                    "Windows будет использовать просмотренные адреса для сайтов. Существующие записи вне блока x2zapret сохранятся."
                }
                "remove" if id == "support" => {
                    "Будет удалён только блок x2zapret. Исходный файл hosts сохранится в резервной копии."
                }
                "cache" if id == "support" => {
                    "Будут удалены временные файлы кэша всех выпусков Discord. Полностью закройте Discord."
                }
                "timestamps" => {
                    "Общесистемная настройка TCP. Включайте только для профилей, которым нужны временные метки."
                }
                "reset" if id == "network" => {
                    "Сброс TCP/IP и Winsock удалит ручные настройки IP и DNS. Сохраните параметры сети. Потребуется перезагрузка Windows."
                }
                "apply" if id == "Tests" => {
                    "Подключение переключится на профиль, который прошёл повторную проверку."
                }
                _ => &input,
            };
            let msg = format!("{label}?\n\n{}\n\n{}", self.title(), details);
            if unsafe {
                MessageBoxW(
                    self.hwnd,
                    wide(&msg).as_ptr(),
                    wide("Подтверждение действия").as_ptr(),
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                )
            } != IDYES
            {
                return Ok(());
            }
        }
        if id == "backups" && key == "restore" {
            connection::check_running()?;
        }
        self.cancel = Arc::default();
        let ctx = Context {
            bundle: self.bundle.clone(),
            data: self.data.clone(),
            cancel: self.cancel.clone(),
            confirmed: confirm || matches!(id, "Home" | "compact"),
        };
        let engine = self.engine.clone();
        let worker = thread::Builder::new()
            .name(id.into())
            .spawn(move || {
                if key == "telegram" {
                    return maintenance::open_telegram(&ctx);
                }
                if key == "scheduled" {
                    return maintenance::run(id, key, "", &ctx);
                }
                if catalog::module(id).is_some() {
                    catalog::dispatch(id, key, &input, &ctx)
                } else {
                    let mut e = engine.lock().map_err(|_| "Ошибка модуля подключения")?;
                    connection::run(&mut e, key, &ctx)
                }
            })
            .map_err(err)?;
        self.job = Some(Job { worker, id, label });
        self.tick = Instant::now();
        if !scheduled {
            self.results.insert(id, format!("{label}…"));
            self.output();
        }
        Ok(())
    }
    fn poll(&mut self) {
        if self
            .job
            .as_ref()
            .is_some_and(|job| job.worker.is_finished())
        {
            let job = self.job.take().unwrap();
            let result = job
                .worker
                .join()
                .unwrap_or_else(|_| Err("Рабочий поток завершился с ошибкой".into()));
            if job.id == "Diagnostics" {
                self.background = connection::background_running();
            }
            let bad = result.is_err();
            if bad && job.id == "Home" && unsafe { IsWindowVisible(self.hwnd) == 0 } {
                unsafe {
                    ShowWindow(self.hwnd, SW_RESTORE);
                }
            }
            let msg = result.unwrap_or_else(|e| format!("Ошибка · {e}"));
            if !msg.is_empty() {
                self.notice(job.id, bad, &format!("{}  ·  {}", job.label, msg));
                self.say(bad, format!("{}  ·  {}", job.label, msg));
                self.results.insert(job.id, msg);
            }
            if let Ok(opts) = settings::load(&self.data) {
                self.opts = opts
            }
            if job.id == "backups" {
                self.layout = workspace::load(&self.data)
            }
            if (self.page == job.id || matches!(self.page, "Logs" | "notifications"))
                && self.page != "lists"
            {
                self.output()
            }
            if self.closing {
                unsafe {
                    DestroyWindow(self.hwnd);
                }
                return;
            }
            self.tick = Instant::now() - Duration::from_secs(1);
            self.arrange();
            self.dirty()
        }
        if self.tick.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.tick = Instant::now();
        self.refresh_metrics();
        if self.busy() {
            self.dirty();
            return;
        }
        let active = self.engine.try_lock().ok().and_then(|mut e| e.active());
        if active != self.active {
            self.active = active;
            self.next_check = Instant::now() + Duration::from_secs(45);
            self.dirty()
        }
        if self.active.is_some()
            && self.opts["monitorConnection"] == true
            && Instant::now() >= self.next_check
        {
            self.next_check = Instant::now() + Duration::from_secs(45);
            let _ = self.launch("watch", true);
            return;
        }
        if Instant::now() >= self.scheduled {
            self.scheduled = Instant::now() + Duration::from_secs(21600);
            if self.opts["autoUpdate"] == true {
                let _ = self.launch("scheduled", true);
            }
        }
    }
    fn output(&mut self) {
        let text = match self.page {
            "lists" => {
                match fs::read_to_string(self.data.join("lists").join(settings::LISTS[self.list])) {
                    Ok(s) => s.trim_start_matches('\u{feff}').into(),
                    Err(e) => {
                        self.say(true, err(e));
                        String::new()
                    }
                }
            }
            "notifications" => {
                let q = self.query.to_lowercase();
                self.notices
                    .iter()
                    .rev()
                    .filter(|r| {
                        (!self.only_errors || r.1 == workspace::CHANNELS[0])
                            && r.2.to_lowercase().contains(&q)
                    })
                    .map(|r| format!("{}  ·  {}", r.1, r.2))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            }
            "Logs" => self
                .logs
                .iter()
                .rev()
                .filter(|(bad, text)| {
                    (!self.only_errors || *bad)
                        && text.to_lowercase().contains(&self.query.to_lowercase())
                })
                .map(|(_, text)| text.as_str())
                .collect::<Vec<_>>()
                .join("\n\n"),
            _ => self.results.get(self.page).cloned().unwrap_or_default(),
        };
        set(self.report, &text);
        self.edited_list = if self.page == "lists" {
            Some(get(self.report))
        } else {
            None
        };
    }
    fn goto(&mut self, id: &'static str) {
        if catalog::module(self.page).is_some() {
            self.params.insert(self.page, get(self.field));
        }
        let compact = self.page == "compact";
        if self.page == "welcome" && id != "welcome" && !self.layout.welcomed {
            self.layout.welcomed = true;
            let _ = self.layout.save(&self.data);
        }
        self.page = id;
        if id == "notifications" {
            self.unread = 0;
        }
        self.wheel = 0;
        self.list = 0;
        self.query.clear();
        self.offset = 0;
        self.category = "";
        self.focus = None;
        set(
            self.field,
            if id == "ports" {
                self.opts["tcpPorts"].as_str().unwrap_or("")
            } else {
                self.params.get(id).map_or("", String::as_str)
            },
        );
        if compact != (id == "compact") {
            unsafe {
                self.resize_compact();
            }
        }
        self.output();
    }
    fn handle(&mut self, cmd: Cmd) -> Fallible<()> {
        if self.busy()
            && !matches!(
                cmd,
                Cmd::Cancel
                    | Cmd::Exit
                    | Cmd::Tray
                    | Cmd::Favorites
                    | Cmd::Page(_)
                    | Cmd::Next(_)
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
            return Err("Дождитесь завершения операции или нажмите «Отмена».".into());
        }
        self.focus = None;
        match cmd {
            Cmd::Page(id) => self.goto(id),
            Cmd::Favorites => {
                self.goto("Tools");
                self.category = "Избранное";
            }
            Cmd::ClearNotices => {
                self.notices.clear();
                self.unread = 0;
                self.output()
            }
            Cmd::Channel(name) => {
                toggle(&mut self.layout.muted, name);
                self.layout.save(&self.data)?;
            }
            Cmd::Card(id) => {
                if self.layout.visible_cards.len() == 1 && self.layout.visible_cards[0] == id {
                    return Err("Оставьте хотя бы одну карточку".into());
                }
                toggle(&mut self.layout.visible_cards, id);
                self.layout.save(&self.data)?;
            }
            Cmd::MoveCard(a, b) => {
                if a.max(b) < self.layout.visible_cards.len() {
                    self.layout.visible_cards.swap(a, b);
                    self.layout.save(&self.data)?
                }
            }
            Cmd::Run(key) => self.launch(key, false)?,
            Cmd::Star(id) => {
                toggle(&mut self.layout.favorites, id);
                self.layout.save(&self.data)?;
                self.offset = 0
            }
            Cmd::Category(name) => {
                self.category = name;
                self.offset = 0
            }
            Cmd::Profile(i) => {
                if self.active.is_some() || self.background {
                    return Err("Сначала отключите текущий профиль".into());
                }
                self.update("strategyId", json!(connection::profiles()[i].id))?;
                self.goto("Home")
            }
            Cmd::Next(direction) => {
                let n = self.count();
                let step = self.rows();
                self.offset = interaction::offset(self.offset, direction, step, n);
            }
            Cmd::List(i) => {
                self.list = i;
                if self.page == "ports" {
                    set(
                        self.field,
                        self.opts[if i == 0 { "tcpPorts" } else { "udpPorts" }]
                            .as_str()
                            .unwrap_or(""),
                    )
                } else {
                    self.output()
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
            Cmd::Narrow => {
                self.layout.narrow ^= true;
                self.layout.save(&self.data)?
            }
            Cmd::Compact => self.goto(if self.page == "compact" {
                "Home"
            } else {
                "compact"
            }),
            Cmd::Pin => {
                self.layout.pinned ^= true;
                self.layout.save(&self.data)?;
                unsafe { self.resize_compact() }
            }
            Cmd::Opacity => {
                self.layout.opacity = Some(match self.layout.opacity.unwrap_or(1.0) {
                    v if v > 0.95 => 0.85,
                    v if v > 0.8 => 0.7,
                    _ => 1.0,
                });
                self.layout.save(&self.data)?;
                unsafe { self.resize_compact() }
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
                    self.layout.welcomed = true;
                    self.layout.save(&self.data)?;
                    self.goto("Home")
                }
                _ => {
                    toggle(&mut self.layout.muted, key);
                    self.layout.save(&self.data)?
                }
            },
            Cmd::Export => {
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
                    if self.edited_list.as_ref().is_none_or(|old| {
                        old.replace("\r\n", "\n")
                            != on_disk.trim_start_matches('\u{feff}').replace("\r\n", "\n")
                    }) {
                        return Err("Список изменился на диске. Скопируйте свои правки и откройте его заново.".into());
                    }
                    settings::validate_list(self.list, &s)?;
                    settings::save(
                        &self.data.join("lists").join(settings::LISTS[self.list]),
                        s.as_bytes(),
                    )?
                } else {
                    let ports = get(self.field);
                    if !settings::valid_ports(&ports) {
                        return Err("Укажите порты от 1 до 65535 через запятую или диапазон".into());
                    }
                    self.update(
                        if self.list == 0 {
                            "tcpPorts"
                        } else {
                            "udpPorts"
                        },
                        json!(ports),
                    )?;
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
            "ports" => {
                self.opts[if self.list == 0 {
                    "tcpPorts"
                } else {
                    "udpPorts"
                }]
                .as_str()
                .unwrap_or("")
                    != get(self.field)
            }
            "lists" => self
                .edited_list
                .as_ref()
                .is_some_and(|s| *s != get(self.report)),
            _ => false,
        }
    }
    fn click(&mut self, cmd: Cmd) {
        if matches!(
            cmd,
            Cmd::Favorites | Cmd::Page(_) | Cmd::Compact | Cmd::List(_) | Cmd::Exit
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
        if place && unsafe { GetFocus() } == self.hwnd {
            unsafe {
                SetFocus(self.field);
            }
        }
    }
}
pub use shell::start;
