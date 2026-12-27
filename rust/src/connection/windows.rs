use super::*;
use std::ptr::null;
use std::{
    os::windows::{
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::CommandExt,
    },
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::*,
    System::{Diagnostics::ToolHelp::*, JobObjects::*},
};
fn command(exe: &Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.creation_flags(0x08000000);
    cmd
}
fn tool(name: &str) -> Command {
    command(
        &PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
            .join("System32")
            .join(name),
    )
}
pub fn check_running() -> Fallible<()> {
    // All handles returned by the snapshot are released by OwnedHandle.
    unsafe {
        let h = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if h == INVALID_HANDLE_VALUE {
            return Err(err(std::io::Error::last_os_error()));
        }
        let _handle = OwnedHandle::from_raw_handle(h);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of_val(&entry) as u32;
        let mut next = Process32FirstW(h, &mut entry);
        while next != 0 {
            let name = String::from_utf16_lossy(
                &entry.szExeFile[..entry
                    .szExeFile
                    .iter()
                    .position(|v| *v == 0)
                    .unwrap_or(entry.szExeFile.len())],
            );
            if matches!(name.to_lowercase().as_str(), "winws.exe" | "winws2.exe") {
                return Err(
                    "Работает другой экземпляр сетевого модуля. Остановите его в прежнем клиенте."
                        .into(),
                );
            }
            next = Process32NextW(h, &mut entry);
        }
    }
    Ok(())
}

#[derive(Default)]
pub struct Engine {
    watch: super::watch::Watch,
    child: Option<(Child, OwnedHandle, String)>,
}
impl Engine {
    pub fn active(&mut self) -> Option<String> {
        let (child, _, id) = self.child.as_mut()?;
        if matches!(child.try_wait(), Ok(None)) {
            return Some(id.clone());
        }
        self.stop();
        None
    }
    pub fn stop(&mut self) {
        if let Some((mut process, job, _)) = self.child.take() {
            drop(job);
            let _ = process.kill();
            let _ = process.wait();
        }
    }
    fn start(&mut self, ctx: &Context, profile: &Profile, opts: &Value) -> Fallible<()> {
        if self.active().is_some() {
            return Err("Сначала отключите активный профиль".into());
        }
        check_running()?;
        let bin = ctx.data.join("engine");
        let args = arguments(profile, &bin, &ctx.data.join("runtime-lists"), opts)?;
        let log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(ctx.data.join("engine.log"))
            .map_err(err)?;
        let job = unsafe {
            let h = CreateJobObjectW(null(), null());
            if h.is_null() {
                return Err(err(std::io::Error::last_os_error()));
            }
            let handle = OwnedHandle::from_raw_handle(h);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&info) as u32,
            ) == 0
            {
                return Err(err(std::io::Error::last_os_error()));
            }
            handle
        };
        if ctx.cancelled() {
            return Err("Операция отменена".into());
        }
        let mut child = command(&bin.join("winws2.exe"))
            .args(args)
            .current_dir(&bin)
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(err)?)
            .stderr(log)
            .spawn()
            .map_err(err)?;
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
            let error = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(err(error));
        }
        self.child = Some((child, job, profile.id.clone()));
        thread::sleep(Duration::from_millis(1200));
        if self.active().is_none() {
            return Err(
                "Сетевой модуль завершился. Проверьте права администратора и журнал движка.".into(),
            );
        }
        if ctx.cancelled() {
            self.stop();
            return Err("Операция отменена".into());
        }
        Ok(())
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.stop()
    }
}
fn probe(url: &str) -> Result<u64, String> {
    let out = tool("curl.exe")
        .args([
            "-q",
            "--silent",
            "--show-error",
            "--max-time",
            "6",
            "--output",
            "NUL",
            "--write-out",
            "%{http_code} %{time_total}",
            url,
        ])
        .output()
        .map_err(err)?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut values = text.split_whitespace();
    let code = values
        .next()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or_default();
    if !out.status.success() || !(200..400).contains(&code) {
        return Err(format!(
            "HTTP {code} · {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    values
        .next()
        .and_then(|v| v.parse::<f64>().ok())
        .map(|v| (v * 1000.).round() as u64)
        .ok_or("Нет времени ответа".to_string())
}
fn services() -> (usize, u64, String) {
    let checks = thread::scope(|s| {
        [
            ("Discord", "https://discord.com"),
            ("YouTube", "https://www.youtube.com"),
        ]
        .map(|(name, url)| s.spawn(move || (name, probe(url))))
        .map(|t| {
            t.join()
                .unwrap_or(("Проверка", Err("Нет результата".into())))
        })
    });
    let (mut n, mut total) = (0, 0);
    let mut lines = vec![];
    for (title, res) in checks {
        match res {
            Ok(ms) => {
                n += 1;
                total += ms;
                lines.push(format!("{title} · {ms} мс"))
            }
            Err(e) => lines.push(format!("{title} · {e}")),
        }
    }
    (n, total, lines.join("   /   "))
}
fn auto(engine: &mut Engine, ctx: &Context, opts: &Value, count: usize) -> Report {
    if engine.active().is_some() {
        return Err("Перед сравнением отключите текущий профиль. Это сохраняет состояние предыдущего подключения.".into());
    }
    check_running()?;
    prepare(ctx, opts)?;
    let mut report = vec![format!("Без модуля   {}", services().2)];
    let mut best = None;
    for profile in profiles().iter().take(count) {
        if ctx.cancelled() {
            return Err("Подбор отменён.".into());
        }
        engine.start(ctx, profile, opts)?;
        let (n, ms, line) = services();
        let alive = engine.active().is_some();
        engine.stop();
        if !alive {
            return Err("Модуль завершился во время проверки".into());
        }
        if n == 2 && best.is_none_or(|(v, _)| ms < v) {
            best = Some((ms, profile))
        }
        report.push(format!("{}   {line}", profile.name));
    }
    if let Some((_, p)) = best {
        engine.start(ctx, p, opts)?;
        let (n, _, _) = services();
        engine.stop();
        if n == 2 && !ctx.cancelled() {
            report.insert(0, format!("Рекомендуемый профиль · {} ({})", p.name, p.id));
        } else {
            report.insert(0, "Результат не подтвердился.".into());
        }
    } else {
        report.insert(
            0,
            "Оба сайта одновременно не ответили ни на одном профиле.".into(),
        );
    }
    let text = report.join("\n");
    save(&ctx.data.join("last-test.txt"), text.as_bytes())?;
    Ok(text)
}
pub fn run(engine: &mut Engine, key: &str, ctx: &Context) -> Report {
    let opts = settings::load(&ctx.data)?;
    if !ctx.confirmed
        && !matches!(
            key,
            "check" | "verify" | "result" | "watch" | "service-status"
        )
    {
        return Err("Требуется подтверждение".into());
    }
    match key {
        "start" => {
            if engine.active().is_some() {
                return Err("Модуль уже работает".into());
            }
            check_running()?;
            prepare(ctx, &opts)?;
            let p = selected(&opts);
            engine.start(ctx, p, &opts)?;
            Ok(format!("Включён профиль «{}».", p.name))
        }
        "stop" => {
            engine.stop();
            Ok("Обход отключён.".into())
        }
        "check" => Ok(services().2),
        "watch" => watch(engine, ctx, &opts),
        "service-status" | "service-on" | "service-off" => super::service::run(ctx, key, &opts),
        "verify" => Ok(format!(
            "Проверено файлов движка: {}. Профилей: {}.\n{}",
            verify(&ctx.bundle)?,
            profiles().len(),
            check_running()
                .err()
                .unwrap_or_else(|| "Других запущенных модулей нет.".into())
        )),
        "quick" => auto(engine, ctx, &opts, 5),
        "full" => auto(engine, ctx, &opts, profiles().len()),
        "result" => fs::read_to_string(ctx.data.join("last-test.txt")).map_err(err),
        _ => Err("Неизвестное действие".into()),
    }
}

fn watch(engine: &mut Engine, ctx: &Context, opts: &Value) -> Report {
    let Some(id) = engine.active() else {
        return Ok(String::new());
    };
    let (n, _, line) = services();
    let online = n == 2
        || probe("https://www.google.com/generate_204").is_ok()
        || probe("https://www.cloudflare.com").is_ok();
    if !engine
        .watch
        .should_retry(n == 2, online, opts["autoReconnect"] == true)
        || ctx.cancelled()
    {
        return if n == 2 { Ok(String::new()) } else { Err(line) };
    }
    let previous = profiles()
        .iter()
        .find(|p| p.id == id)
        .ok_or("Неизвестный активный профиль")?;
    if engine.active().as_deref() != Some(&id) {
        return Err("Профиль изменён".into());
    }
    engine.stop();
    let attempts =
        std::iter::once(previous).chain(profiles().iter().filter(|p| p.id != id).take(3));
    for p in attempts {
        if ctx.cancelled() {
            break;
        }
        if engine.start(ctx, p, opts).is_err() {
            continue;
        }
        if services().0 == 2
            && !ctx.cancelled()
            && services().0 == 2
            && engine.active().is_some()
            && !ctx.cancelled()
        {
            if let Err(e) = settings::change(&ctx.data, "strategyId", serde_json::json!(p.id)) {
                engine.stop();
                engine.start(ctx, previous, opts)?;
                return Err(e);
            }
            return Ok(format!("Доступ восстановлен · {}", p.name));
        }
        engine.stop();
    }
    let restore = Context {
        data: ctx.data.clone(),
        bundle: ctx.bundle.clone(),
        confirmed: true,
        cancel: Default::default(),
    };
    engine.start(&restore, previous, opts)?;
    Err(format!("Вернули прежний профиль · {line}"))
}
