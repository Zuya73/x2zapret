use super::*;
impl App {
    pub(super) unsafe fn smoke(&mut self, root: &std::path::Path) -> Fallible<()> {
        self.scheduled = Instant::now() + Duration::from_secs(3600);
        let verified = connection::verify(&self.bundle)?;
        let mut pages = vec!["Tools", "lists", "ports"];
        pages.extend(catalog::ALL.iter().map(|e| e.id));
        let mut frames = 0;
        for light in [false, true] {
            self.opts["theme"] = json!(if light { "Light" } else { "Dark" });
            for id in &pages {
                self.goto(id);
                self.arrange();
                let screen = GetDC(self.hwnd);
                let dc = CreateCompatibleDC(screen);
                let bitmap = CreateCompatibleBitmap(screen, self.w, self.h);
                ReleaseDC(self.hwnd, screen);
                if dc.is_null() || bitmap.is_null() {
                    return Err("Нет буфера кадра".into());
                }
                let old = SelectObject(dc, bitmap);
                self.paint(dc);
                SelectObject(dc, old);
                if self.hits.is_empty()
                    || self.hits.iter().any(|(Area(x, y, w, h), _)| {
                        *x < 0 || *y < 0 || *w <= 0 || *h <= 0 || x + w > self.w || y + h > self.h
                    })
                {
                    return Err(format!(
                        "Области нажатия {id} {}×{} · {:?}",
                        self.w, self.h, self.hits
                    ));
                }
                if matches!(
                    *id,
                    "Home"
                        | "Tools"
                        | "welcome"
                        | "Settings"
                        | "Tests"
                        | "loadtest"
                        | "gpu-test"
                        | "miner"
                        | "disk"
                        | "timeline"
                        | "health"
                        | "bench"
                ) {
                    let mut info = BITMAPINFO::default();
                    let size = (self.w * self.h * 4) as usize;
                    info.bmiHeader = BITMAPINFOHEADER {
                        biSize: 40,
                        biWidth: self.w,
                        biHeight: self.h,
                        biPlanes: 1,
                        biBitCount: 32,
                        biSizeImage: size as u32,
                        ..Default::default()
                    };
                    let mut bytes = vec![0u8; size + 54];
                    bytes[0..2].copy_from_slice(b"BM");
                    bytes[2..6].copy_from_slice(&((size + 54) as u32).to_le_bytes());
                    bytes[10] = 54;
                    if GetDIBits(
                        dc,
                        bitmap,
                        0,
                        self.h as u32,
                        bytes.as_mut_ptr().add(54) as _,
                        &mut info,
                        DIB_RGB_COLORS,
                    ) != self.h
                    {
                        return Err("Не удалось снять кадр".into());
                    }
                    std::ptr::copy_nonoverlapping(
                        &info.bmiHeader as *const _ as *const u8,
                        bytes.as_mut_ptr().add(14),
                        40,
                    );
                    fs::write(
                        root.join(format!("{id}-{}.bmp", if light { "light" } else { "dark" })),
                        bytes,
                    )
                    .map_err(err)?;
                }
                DeleteObject(bitmap);
                DeleteDC(dc);
                frames += 1;
            }
        }
        let performance = self.stress(&pages)?;
        let window = self.hwnd;
        let window_size = || -> Fallible<(i32, i32)> {
            let mut r = RECT::default();
            if GetWindowRect(window, &mut r) == 0 {
                return Err("Размер окна".into());
            }
            Ok((r.right - r.left, r.bottom - r.top))
        };
        let original = window_size()?;
        self.handle(Cmd::Compact)?;
        let saved = self.normal_size;
        self.handle(Cmd::Pin)?;
        self.handle(Cmd::Opacity)?;
        self.handle(Cmd::Pin)?;
        if self.normal_size != saved {
            return Err("Мини-окно изменило сохранённый размер".into());
        }
        self.handle(Cmd::Compact)?;
        if original != window_size()? {
            return Err("Не восстановлен размер окна".into());
        }
        self.goto("Tools");
        self.handle(Cmd::Next(1))?;
        let offset = self.offset;
        self.handle(Cmd::Page("disk"))?;
        self.handle(Cmd::Page("Tools"))?;
        if offset == 0 || self.offset != offset {
            return Err("Позиция в каталоге".into());
        }
        self.handle(Cmd::Category("Диагностика"))?;
        self.query = "майнер".into();
        self.handle(Cmd::Page("miner"))?;
        self.handle(Cmd::Page("Tools"))?;
        if self.category != "Диагностика" || get(self.field) != "майнер" || self.count() != 1
        {
            return Err("Возврат к запросу X2 Tools".into());
        }
        self.goto("Tools");
        self.handle(Cmd::Star("pc"))?;
        if !Layout::load(&self.data)
            .favorites
            .contains(&"pc".to_string())
        {
            return Err("Избранное".into());
        }
        self.handle(Cmd::Star("pc"))?;
        self.goto("lists");
        set(self.report, "example.org");
        self.handle(Cmd::Save)?;
        self.goto("lists");
        if get(self.report) != "example.org" {
            return Err("Редактор".into());
        }
        self.goto("ports");
        set(self.field, "65536");
        if !self.unsaved() || self.handle(Cmd::Save).is_ok() {
            return Err("Проверка портов".into());
        }
        set(self.field, "443,1000-1100");
        self.handle(Cmd::Save)?;
        self.handle(Cmd::List(1))?;
        self.handle(Cmd::List(0))?;
        if self.unsaved() || get(self.field) != "443,1000-1100" {
            return Err("Сохранение портов".into());
        }
        set(self.field, "1024-65535");
        self.handle(Cmd::Save)?;
        self.goto("dashboard");
        let before = self.layout.visible_cards.clone();
        self.handle(Cmd::MoveCard(0, 1))?;
        let mut expected = before.clone();
        expected.swap(0, 1);
        if Layout::load(&self.data).visible_cards != expected {
            return Err("Порядок карточек".into());
        }
        self.handle(Cmd::MoveCard(0, 1))?;
        self.goto("Strategies");
        self.handle(Cmd::Profile(2))?;
        if self.opts["strategyId"] != connection::profiles()[2].id {
            return Err("Профиль".into());
        }
        self.goto("Diagnostics");
        self.arrange();
        if self.can_export() || IsWindowVisible(self.report) != 0 {
            return Err("Пустой отчёт доступен для экспорта".into());
        }
        self.launch("verify", false)?;
        if self.can_export() {
            return Err("Незавершённый отчёт доступен для экспорта".into());
        }
        self.handle(Cmd::Page("lists"))?;
        set(self.report, "draft.example.org");
        while self.busy() {
            thread::sleep(Duration::from_millis(20));
            self.poll()
        }
        if !self.unsaved() || get(self.report) != "draft.example.org" {
            return Err("Фоновая задача заменила черновик".into());
        }
        self.goto("Diagnostics");
        self.arrange();
        if !self.can_export()
            || IsWindowVisible(self.report) == 0
            || !get(self.report).contains("Проверено файлов")
        {
            return Err("Фоновая диагностика".into());
        }
        let zip = PathBuf::from(std::env::args_os().nth(3).ok_or("Нет тестового ZIP")?);
        let ctx = Context {
            data: self.data.clone(),
            bundle: self.bundle.clone(),
            confirmed: false,
            cancel: Default::default(),
        };
        let offline_profiles = connection::dry_run(&ctx)?;
        let guards = catalog::verify_contract(&ctx)?;
        let hardware = check_diagnostics(&ctx)?;
        fs::write(root.join("Flux-3D.bmp"), x2zapret_rust::gpu::preview()?).map_err(err)?;
        use presets::Control::*;
        self.goto("loadtest");
        if !self.stress.stop {
            return Err("Нет автоостановки по умолчанию".into());
        }
        for action in [Errors, Cpu(3), Ram(2), Time(300)] {
            self.handle(Cmd::Preset(action))?;
        }
        if self.stress.stop
            || self.stress.cpu != 3
            || self.stress.ram != 2
            || !get(self.field).starts_with("300")
        {
            return Err("Сбой выбора режима нагрузки".into());
        }
        for action in [Errors, Cpu(0), Ram(0), Time(10)] {
            self.handle(Cmd::Preset(action))?;
        }
        if !self.stress.stop {
            return Err("Сбой повторного включения остановки".into());
        }
        self.goto("Home");
        let mut engine = Engine::default();
        for key in [
            "service-on",
            "service-off",
            "start",
            "stop",
            "apply",
            "dpi",
            "dpi-selected",
            "quick",
            "selected",
            "full",
        ] {
            if connection::run(&mut engine, key, &ctx).is_ok() {
                return Err(format!("Не сработала защита {key}"));
            }
        }
        let status = connection::run(&mut engine, "service-status", &ctx)?;
        let maintenance = maintenance::smoke(&ctx, &zip)?;
        let live = x2zapret_rust::live::smoke(&ctx)?;
        let system = x2zapret_rust::system::smoke(&ctx)?;
        let mut read_only = vec![];
        for (page, key) in [
            ("pc", "cpu"),
            ("pc", "memory"),
            ("disk", "disks"),
            ("startup-basic", "tray-status"),
        ] {
            let report =
                catalog::dispatch(page, key, "", &ctx).map_err(|e| format!("{page}/{key}: {e}"))?;
            if report.is_empty() {
                return Err(format!("Нет отчёта {page}/{key}"));
            }
            read_only.push(key);
        }
        fs::write(
            root.join("smoke.json"),
            json!({"diagnostics":hardware,"offlineProfiles":offline_profiles,"frames":frames,"stress":performance,"commands":guards,"pages":pages,"verified":verified,"nativeNavigation":true,"compactRestore":true,"service":status,"maintenance":maintenance,"live":live,"system":system,"readOnly":read_only,"version":VERSION})
                .to_string(),
        )
        .map_err(err)?;
        Ok(())
    }
}

// Exercise the normal dispatch path in the isolated CI directory with fixed small budgets.
// The real GPU path is never substituted with WARP in a user-initiated test.
fn check_diagnostics(ctx: &Context) -> Fallible<Value> {
    use x2zapret_rust::{gpu, loadtest, miner};
    let small = Context {
        data: ctx.data.clone(),
        bundle: ctx.bundle.clone(),
        confirmed: true,
        cancel: ctx.cancel.clone(),
    };
    let vectors = loadtest::smoke(ctx)?;
    let cpu = catalog::dispatch("loadtest", "cpu", "1|1", &small)?;
    let ram = catalog::dispatch("loadtest", "ram", "1|16", &small)?;
    use x2zapret_rust::stress::{Options, Sequence};
    let mut cpu_plans = vec![cpu.clone()];
    for cpu in 1..5 {
        cpu_plans.push(catalog::dispatch_with(
            "loadtest",
            "cpu",
            "1|1",
            &small,
            &Options {
                cpu,
                ..Default::default()
            },
        )?);
    }
    let mut ram_plans = vec![ram.clone()];
    for ram in 1..4 {
        ram_plans.push(catalog::dispatch_with(
            "loadtest",
            "ram",
            "2|16",
            &small,
            &Options {
                ram,
                ..Default::default()
            },
        )?);
    }
    let sequence=Sequence::parse(b"[Main Section]\nTests=1\nCycles=2\nTest Sequence=0\n[Test0]\nEnable=1\nFunction=SimpleTest\nPattern Mode=1")?;
    let cfg = catalog::dispatch_with(
        "loadtest",
        "ddr5",
        "2|16",
        &small,
        &Options {
            custom: Some(sequence),
            stop: false,
            ..Default::default()
        },
    )?;
    if !cfg.contains("2 из 2") {
        return Err(format!("Сбой загрузки последовательности. {cfg}"));
    }
    let mut memory = vec![];
    let mut combinations = vec![];
    for key in ["ddr3", "ddr4", "ddr5"] {
        let quick = catalog::dispatch("loadtest", key, "1|16", &small)?;
        memory.push(quick.clone());
        combinations.push(quick);
        for ram in 1..4 {
            let output = catalog::dispatch_with(
                "loadtest",
                key,
                "1|16",
                &small,
                &Options {
                    ram,
                    stop: false,
                    ..Default::default()
                },
            )?;
            if !output.contains(&key.to_uppercase()) || !output.contains("Ошибок проверки · 0")
            {
                return Err(output);
            }
            combinations.push(output);
        }
    }
    let history = catalog::dispatch("bench", "history", "", ctx)?;
    if !history.contains("CPU") || !history.contains("RAM") {
        return Err("Нет данных завершённых тестов".into());
    }
    let health = x2zapret_rust::health::smoke(ctx)?;
    let timeline = x2zapret_rust::timeline::smoke(ctx)?;
    let compute = gpu::smoke(ctx)?;
    let observation = miner::smoke(ctx)?;
    for (id, key) in [
        ("loadtest", "cpu"),
        ("loadtest", "ram"),
        ("gpu-test", "gpu"),
        ("gpu-test", "3d"),
        ("gpu-test", "vram"),
        ("gpu-test", "combined"),
        ("timeline", "record"),
        ("loadtest", "ddr3"),
        ("loadtest", "ddr4"),
        ("loadtest", "ddr5"),
        ("disk", "integrity"),
        ("disk", "all"),
    ] {
        if catalog::dispatch(id, key, "", ctx).err().as_deref() != Some("Требуется подтверждение")
        {
            return Err(format!("Нет подтверждения {id}/{key}"));
        }
    }
    Ok(
        json!({"combinations":combinations,"cpuPlans":cpu_plans,"ramPlans":ram_plans,"config":cfg,"health":health,"timeline":timeline,"memoryProfiles":memory,"cpu":cpu,"ram":ram,"vectors":vectors,"gpu":compute,"observation":observation}),
    )
}
