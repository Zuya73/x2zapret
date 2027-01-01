//! Confirm actions on the UI thread, run work in the background and route results to their originating page.
use super::*;
// Only classify explicit worker cancellation messages as a normal stop.
// A hardware failure or a timeout racing with Escape must remain visible.
fn user_stopped(key: &str, requested: bool, error: &str) -> bool {
    let message = error.trim_end_matches('.');
    (key == "3d" && message == "Проверка 3D остановлена")
        || requested
            && matches!(
                message,
                "Отменено"
                    | "Операция отменена"
                    | "Операция остановлена"
                    | "Подбор отменён"
                    | "Проверка отменена"
                    | "Проверка остановлена"
                    | "Проверка остановлена пользователем"
                    | "Проверка остановлена пользователем. Результат неполный"
                    | "Проверка 3D отменена"
                    | "Распаковка остановлена"
                    | "Импорт отменён"
            )
}
impl App {
    pub(super) fn launch(&mut self, key: &'static str, scheduled: bool) -> Fallible<()> {
        let id = if scheduled && key == "watch" {
            "Diagnostics"
        } else if scheduled {
            "updates"
        } else {
            self.page
        };
        let (_, label, confirm) = if scheduled && key == "watch" {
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
        let stress = self.stress.clone();
        let input = if id == "gpu-test" {
            presets::gpu_input(&input, key, self.gpu_level)
        } else {
            input
        };
        if confirm {
            let details = match key {
                "3d" if id == "gpu-test" => {
                    "Сохраните работу. Нагрузка Direct3D 11 откроется в отдельном окне. Проверяйте артефакты визуально. Следите за нагревом. Свыше 30 с нужен датчик. Для остановки нажмите Esc или закройте сцену."
                }
                "combined" if id == "gpu-test" => {
                    "Одновременная нагрузка CPU и GPU требует датчики обоих компонентов. Сохраните работу. Это косвенная проверка стабильности. Для остановки нажмите «Стоп» или Esc."
                }
                _ if matches!(id, "gpu-test" | "loadtest") => {
                    "Сохраните работу. Без доступного датчика обычный режим не сможет остановить тест по температуре. В строгом режиме датчик обязателен. Следите за нагревом. Для остановки нажмите «Стоп» или Esc. Числовой результат сохраняется локально."
                }
                "record" if id == "timeline" => {
                    "До 30 минут наблюдения. Последние пять минут и сводка сохраняются на этом ПК. Если указан адрес, к нему отправляются запросы ping. Для завершения и сохранения нажмите «Стоп» или Esc."
                }
                "integrity" if id == "disk" => {
                    "В выбранной папке будет создан временный файл. Клиент запишет и сверит тестовые данные, затем удалит свой файл. Проверка не охватывает весь диск."
                }
                "seq" | "random" | "all" if id == "disk" => {
                    "DiskSpd многократно перезаписывает временный файл. Общий объём записи может значительно превышать размер файла. Не прерывайте питание и следите за температурой накопителя."
                }
                "mic" if id == "audio" => {
                    "Микрофон будет активен до 20 секунд. Сначала соблюдайте тишину 3 секунды, затем говорите. Аудио не сохраняется."
                }
                "installer" if id == "updates" => {
                    "Программа скачает установщик x2zapret с GitHub, проверит SHA-256 и создаст резервную копию данных. Затем откроется папка загрузки. Установщик нужно запустить вручную."
                }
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
            let mut params = if !input.is_empty()
                && (matches!(id, "disk" | "gpu-test" | "loadtest" | "timeline")
                    || (id == "updates" && key == "installer"))
            {
                format!("\n\nПараметры · {input}")
            } else {
                String::new()
            };
            if matches!(id, "gpu-test" | "loadtest") && key != "3d" {
                params += &format!(
                    "\n\n{} · {}",
                    stress.label(key),
                    if stress.stop {
                        "Стоп при первой ошибке"
                    } else {
                        "Продолжать до 1000 ошибок"
                    }
                );
                if id == "loadtest" && key != "cpu" && (stress.ram > 0 || stress.custom.is_some()) {
                    params += "\nПри автоматическом выборе объёма тест может занять до 75% доступной памяти.";
                }
                params += "\nДатчик обязателен свыше 60 с для CPU и RAM, свыше 30 с для GPU.";
            }
            let msg = format!("{label}?\n\n{}\n\n{}{params}", self.title(), details);
            let response = unsafe {
                MessageBoxW(
                    self.hwnd,
                    wide(&msg).as_ptr(),
                    wide("Подтверждение действия").as_ptr(),
                    MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
                )
            };
            shell::record_dialog_result(response);
            if response != IDYES {
                return Ok(());
            }
        }
        if shell::probing() {
            return Err("Запуск задач во время проверки кнопок запрещён.".into());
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
                    catalog::dispatch_with(id, key, &input, &ctx, &stress)
                } else {
                    let mut e = engine.lock().map_err(|_| "Ошибка модуля подключения")?;
                    connection::run(&mut e, key, &ctx)
                }
            })
            .map_err(err)?;
        self.job = Some(Job {
            worker,
            id,
            key,
            label,
            started: Instant::now(),
        });
        self.tick = Instant::now();
        if !scheduled {
            self.results.insert(id, format!("{label}…"));
            self.output();
        }
        Ok(())
    }
    pub(super) fn poll(&mut self) {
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
            let cancelled = result
                .as_ref()
                .is_err_and(|e| user_stopped(job.key, self.cancel.load(Ordering::Relaxed), e));
            let bad = result.is_err() && !cancelled;
            if bad && job.id == "Home" && unsafe { IsWindowVisible(self.hwnd) == 0 } {
                unsafe {
                    self.reveal();
                }
            }
            let msg = result.unwrap_or_else(|e| {
                if cancelled {
                    "Остановлено по запросу.".into()
                } else {
                    format!("Ошибка · {e}")
                }
            });
            if job.id == "updates" && job.key == "installer" && !bad && !cancelled && !self.closing
            {
                let folder = maintenance::setup_downloads(&self.data);
                if let Err(e) = unsafe { self.open(&folder.to_string_lossy()) } {
                    self.say(true, e);
                }
            }
            if !msg.is_empty() {
                self.notice(job.id, bad, &format!("{}  ·  {}", job.label, msg));
                self.say(bad, format!("{}  ·  {}", job.label, msg));
                self.results.insert(job.id, msg);
                // Silent checks leave the current report and its selection intact.
                if (self.page == job.id || self.page == "notifications") && self.page != "lists" {
                    self.output()
                }
            }
            if let Ok(opts) = settings::load(&self.data) {
                self.refresh_options(opts)
            }
            if job.id == "backups" {
                self.layout = workspace::load(&self.data)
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
        if self.has_presets() && self.busy() {
            self.dirty();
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
}

impl App {
    // Runs only in the isolated --smoke profile. Use the real UI cancellation
    // and completion paths without starting a hardware workload.
    pub(super) unsafe fn check_workflows(&mut self) -> Fallible<()> {
        use windows_sys::Win32::UI::Controls::{EM_GETSEL, EM_SETSEL};

        const REPORT: &str = "Готовый отчёт о версиях";
        self.results.insert("updates", REPORT.into());
        self.handle(Cmd::Page("updates"))?;
        self.job = Some(Job {
            id: "updates",
            key: "scheduled",
            label: "Проверка обновлений",
            started: Instant::now(),
            worker: thread::spawn(|| Ok(String::new())),
        });
        self.arrange();
        if !self.can_export() || IsWindowVisible(self.report) == 0 {
            return Err("Фоновая проверка заблокировала готовый отчёт".into());
        }
        SendMessageW(self.report, EM_SETSEL, 2, 7);
        let start = Instant::now();
        while self.busy() && start.elapsed() < Duration::from_secs(5) {
            self.poll();
            thread::sleep(Duration::from_millis(1));
        }
        if self.busy()
            || get(self.report) != REPORT
            || SendMessageW(self.report, EM_GETSEL, 0, 0) != (2 | (7 << 16))
        {
            return Err("Пустой ответ фоновой проверки сбросил выделение отчёта".into());
        }
        for page in ["Logs", "notifications"] {
            self.open_catalog("История");
            self.handle(Cmd::Page(page))?;
            self.query = "проверка".into();
            set(self.field, &self.query);
            self.handle(Cmd::Filter)?;
            self.handle(Cmd::Page(page))?;
            if self.query != "проверка" || get(self.field) != self.query || !self.only_errors
            {
                return Err(format!("Повторное открытие {page} сбросило фильтр"));
            }
            self.keyboard(VK_ESCAPE);
            self.keyboard(VK_ESCAPE);
            if self.page != "Tools"
                || self.category != "История"
                || self.tool_items().get(self.cursor).map(|e| e.id) != Some(page)
            {
                return Err(format!("Потерян возврат из {page} к инструментам"));
            }
        }
        self.handle(Cmd::Page("Logs"))?;
        self.query = "проверка".into();
        set(self.field, &self.query);
        self.only_errors = true;
        self.handle(Cmd::Page("notifications"))?;
        if self.only_errors || !self.query.is_empty() || !get(self.field).is_empty() {
            return Err("Фильтр журнала скрыл уведомления".into());
        }
        self.handle(Cmd::History(-1))?;
        if self.page != "Logs"
            || self.query != "проверка"
            || get(self.field) != self.query
            || !self.only_errors
        {
            return Err("История не восстановила фильтр журнала".into());
        }
        self.handle(Cmd::History(1))?;
        if self.page != "notifications" || !self.query.is_empty() || self.only_errors {
            return Err("История не восстановила фильтр уведомлений".into());
        }
        self.notice("smart", false, "SSD 1 прошёл проверку");
        self.notice("smart", true, "SSD 2 недоступен");
        self.query = "НАКОПИТЕЛИ".into();
        set(self.field, &self.query);
        self.output();
        let report = get(self.report);
        if !report.contains("SSD 1 прошёл проверку") || report.contains("SSD 2 недоступен")
        {
            return Err("Не работает поиск по названию канала уведомлений".into());
        }
        self.handle(Cmd::Filter)?;
        if get(self.report).contains("SSD 1 прошёл проверку") {
            return Err("Поиск по каналу обошёл фильтр ошибок".into());
        }
        self.handle(Cmd::Page("Logs"))?;
        if self.only_errors {
            return Err("Фильтр уведомлений скрыл записи журнала".into());
        }
        let previous_logs = std::mem::take(&mut self.logs);
        self.query = "локальная запись".into();
        set(self.field, &self.query);
        self.handle(Cmd::Filter)?;
        self.say(true, "Локальная запись об ошибке".into());
        self.arrange();
        let visible = get(self.report);
        if !self.can_export() || !visible.contains("Локальная запись об ошибке")
        {
            return Err("Открытый журнал пропустил локальную ошибку".into());
        }
        SendMessageW(self.report, EM_SETSEL, 2, 7);
        self.say(false, "Локальная запись без ошибки".into());
        self.say(true, "Другая ошибка".into());
        if get(self.report) != visible
            || SendMessageW(self.report, EM_GETSEL, 0, 0) != (2 | (7 << 16))
        {
            return Err("Скрытые записи изменили отфильтрованный журнал".into());
        }
        self.logs.resize(200, (false, String::new()));
        self.say(false, "Смена самой старой записи".into());
        if self.can_export() || !get(self.report).is_empty() {
            return Err("Журнал сохранил вытесненную запись".into());
        }
        self.logs = previous_logs;
        for (page, tab, error) in [
            ("ports", 1, "Операция отменена."),
            ("lists", 2, "Проверка остановлена."),
        ] {
            self.handle(Cmd::Page(page))?;
            self.handle(Cmd::List(tab))?;
            let edit = if page == "ports" {
                self.field
            } else {
                self.report
            };
            let original = get(edit);
            self.handle(Cmd::Page("health"))?;
            self.cancel = Arc::default();
            let cancel = self.cancel.clone();
            self.job = Some(Job {
                id: "health",
                key: "check",
                label: "Проверка остановки",
                started: Instant::now(),
                worker: thread::spawn(move || {
                    let started = Instant::now();
                    while !cancel.load(Ordering::Relaxed) {
                        if started.elapsed() > Duration::from_secs(5) {
                            return Err("Рабочий поток не получил запрос остановки".into());
                        }
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(error.into())
                }),
            });
            self.click(Cmd::History(-1));
            if self.page != page || self.list != tab || get(edit) != original || self.unsaved() {
                return Err(format!("История изменила вкладку редактора {page}"));
            }
            let draft = if page == "ports" {
                "8080,8443"
            } else {
                "# Черновик"
            };
            set(edit, draft);
            self.handle(Cmd::List(tab))?;
            if !self.unsaved() || get(edit) != draft {
                return Err(format!("Повторный выбор вкладки удалил правки {page}"));
            }
            SetFocus(edit);
            if page == "ports" {
                // Simulate a restore writing the selected tab during the job.
                settings::change(&self.data, self.port_key(), json!("5353"))?;
                self.keyboard(VK_ESCAPE);
            } else {
                self.smoke_frame(None)?;
                let stop = self
                    .hits
                    .iter()
                    .find(|(_, cmd)| matches!(cmd, Cmd::Cancel))
                    .ok_or("Нет кнопки Стоп при переходе из задачи")?
                    .1
                    .clone();
                self.click(stop);
            }
            if !self.cancel.load(Ordering::Relaxed) {
                return Err(format!("Не передан запрос остановки из {page}"));
            }
            let start = Instant::now();
            while self.busy() && start.elapsed() < Duration::from_secs(5) {
                self.poll();
                thread::sleep(Duration::from_millis(1));
            }
            if self.busy()
                || self.page != page
                || self.list != tab
                || get(edit) != draft
                || !self.unsaved()
                || self.logs.last().is_none_or(|(bad, _)| *bad)
                || self.results.get("health").map(String::as_str) != Some("Остановлено по запросу.")
            {
                return Err(format!(
                    "Остановка повредила редактор {page} или попала в ошибки"
                ));
            }
            if page == "ports" {
                if self.handle(Cmd::Save).is_ok()
                    || get(edit) != draft
                    || settings::load(&self.data)?[self.port_key()] != "5353"
                {
                    return Err(
                        "Редактор перезаписал восстановленные порты или потерял черновик".into(),
                    );
                }
                self.handle(Cmd::List(0))?;
                self.handle(Cmd::List(tab))?;
                if get(edit) != "5353" || self.unsaved() {
                    return Err("Вкладка не загрузила восстановленные порты".into());
                }
                self.update(self.port_key(), json!(original))?;
                if get(edit) != original || self.unsaved() {
                    return Err("Чистая вкладка не обновила порты".into());
                }
            } else {
                set(edit, &original);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::user_stopped;

    #[test]
    fn cancelled_profile_selection_does_not_hide_recovery_errors() {
        for key in ["quick", "selected", "full", "dpi", "dpi-selected"] {
            for message in ["Подбор отменён", "Подбор отменён."] {
                assert!(user_stopped(key, true, message));
                assert!(!user_stopped(key, false, message));
            }
            assert!(!user_stopped(
                key,
                true,
                "Не удалось вернуть профиль general · Подбор отменён."
            ));
        }
    }

    #[test]
    fn only_a_requested_stop_or_scene_exit_is_a_cancellation() {
        for message in [
            "Отменено",
            "Операция отменена.",
            "Проверка остановлена.",
            "Проверка остановлена пользователем. Результат неполный.",
            "Проверка 3D отменена.",
            "Импорт отменён.",
            "Распаковка остановлена.",
        ] {
            assert!(user_stopped("check", true, message));
            assert!(!user_stopped("check", false, message));
        }
        assert!(user_stopped("3d", false, "Проверка 3D остановлена."));
        for message in [
            "GPU не ответил за 4 секунды. Проверка остановлена.",
            "Проверка RAM остановлена из-за нехватки свободной памяти.",
            "Операция отменена. Не удалось восстановить исходный профиль.",
        ] {
            assert!(!user_stopped("3d", true, message));
        }
    }
}
