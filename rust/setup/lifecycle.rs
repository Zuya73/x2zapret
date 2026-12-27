//! Per-user installation only. The setup executable never elevates or starts a driver.
use crate::{engine, integration, wizard};
use std::fs;
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::null;
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError},
    System::Threading::{CREATE_NO_WINDOW, CreateMutexW},
    UI::Shell::{CSIDL_LOCAL_APPDATA, SHGetFolderPathW},
};
use windows_sys::core::w;

pub type ResultOf<T> = Result<T, String>;
pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone)]
pub struct Plan {
    pub root: PathBuf,
    pub desktop: bool,
    pub start: bool,
    pub update: bool,
    pub remove: bool,
}

impl Plan {
    pub fn run(&self, progress: impl Fn(u32)) -> ResultOf<()> {
        let _client = lock(
            w!("Local\\X2AIR.Rust.Client"),
            "Завершите работу x2zapret через значок рядом с часами и повторите.",
        )?;
        if self.remove {
            if integration::location().as_ref() != Some(&self.root)
                || !engine::installed(&self.root)
            {
                return Err("Не удалось подтвердить папку x2zapret. Удаление отменено.".into());
            }
            progress(15);
            engine::remove(&self.root, || integration::unregister(&self.root))?;
            progress(90);
            progress(100);
            Ok(())
        } else {
            engine::install(&self.root, progress, || {
                integration::register(&self.root, self.desktop, self.start)
            })
        }
    }

    pub fn launch(&self) -> ResultOf<()> {
        Command::new(engine::verified_client(&self.root)?)
            .current_dir(&self.root)
            .spawn()
            .map(|_| ())
            .map_err(err)
    }
}

fn local_data() -> ResultOf<PathBuf> {
    let mut path = [0u16; 260];
    if unsafe {
        SHGetFolderPathW(
            std::ptr::null_mut(),
            CSIDL_LOCAL_APPDATA as i32,
            std::ptr::null_mut(),
            0,
            path.as_mut_ptr(),
        )
    } != 0
    {
        return Err("Не удалось открыть папку пользователя.".into());
    }
    let path = String::from_utf16(&path[..path.iter().position(|v| *v == 0).unwrap_or_default()])
        .map_err(err)?;
    if !Path::new(&path).is_absolute() {
        return Err("Папка пользователя недоступна.".into());
    }
    Ok(path.into())
}

fn lock(name: *const u16, message: &str) -> ResultOf<OwnedHandle> {
    let handle = unsafe { CreateMutexW(null(), 0, name) };
    let status = unsafe { GetLastError() };
    if handle.is_null() {
        return Err("Не удалось запустить мастер установки.".into());
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
    if status == ERROR_ALREADY_EXISTS {
        return Err(message.into());
    }
    Ok(handle)
}

// Run a registered copy from a fresh private directory so the engine can
// replace/remove X2Setup.exe itself. No destination is taken from command-line input.
fn detach(exe: &Path, remove: bool) -> ResultOf<()> {
    let base = std::env::temp_dir();
    let dir = base.join(format!(
        "X2AIR-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(err)?
            .as_nanos()
    ));
    fs::create_dir(&dir).map_err(err)?;
    let copy = dir.join("X2Setup.exe");
    let result = fs::copy(exe, &copy).and_then(|_| {
        let mut command = Command::new(&copy);
        if remove {
            command.arg("--uninstall");
        }
        command.current_dir(&base).spawn()
    });
    let child = match result {
        Ok(child) => child,
        Err(e) => {
            let _ = fs::remove_file(copy);
            let _ = fs::remove_dir(dir);
            return Err(err(e));
        }
    };
    // Only the disposable copy is cleaned up. Pass paths as data, never as script.
    let mut sys = [0u16; 260];
    let len = unsafe {
        windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW(sys.as_mut_ptr(), 260)
    } as usize;
    if len > 0 && len < sys.len() {
        let powershell = PathBuf::from(String::from_utf16_lossy(&sys[..len]))
            .join(r"WindowsPowerShell\v1.0\powershell.exe");
        let _=Command::new(powershell).current_dir(base).creation_flags(CREATE_NO_WINDOW)
            .env("X2_TEMP_HELPER",copy).env("X2_TEMP_PID",child.id().to_string())
            .args(["-NoProfile","-NonInteractive","-Command",
                "Wait-Process -Id $env:X2_TEMP_PID -ErrorAction SilentlyContinue; [IO.File]::Delete($env:X2_TEMP_HELPER); [IO.Directory]::Delete([IO.Path]::GetDirectoryName($env:X2_TEMP_HELPER), $false)"])
            .spawn();
    }
    Ok(())
}

pub fn start() -> ResultOf<()> {
    let mode = std::env::args_os().nth(1);
    let remove = mode.as_deref() == Some(std::ffi::OsStr::new("--uninstall"));
    let test = mode.as_deref() == Some(std::ffi::OsStr::new("--self-test"));
    if std::env::args_os().len() > 2 || (mode.is_some() && !remove && !test) {
        return Err("Откройте установщик без параметров.".into());
    }
    if engine::size() == 0 {
        return Err("Установщик без файлов приложения. Загрузите полный выпуск x2zapret.".into());
    }
    let location = integration::location();
    if test && (location.is_some() || std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true")) {
        return Err("Для самопроверки нужен чистый тестовый профиль.".into());
    }
    if let Some(root) = &location {
        let exe = std::env::current_exe().map_err(err)?;
        if exe
            .canonicalize()
            .ok()
            .is_some_and(|p| root.join("X2Setup.exe").canonicalize().ok() == Some(p))
        {
            return detach(&exe, remove);
        }
    } else if remove {
        return Err("Для этого пользователя x2zapret не установлен.".into());
    }
    let _guard = lock(
        w!("Local\\Zuya73.X2AIR.Setup"),
        "Мастер x2zapret уже открыт.",
    )?;
    let update = location.is_some();
    let root = location.unwrap_or(local_data()?.join("Programs").join("x2zapret"));
    let (desktop, start) = integration::options(&root);
    let plan = Plan {
        root,
        desktop,
        start,
        update,
        remove,
    };
    if test {
        return self_test(plan);
    }
    wizard::show(plan)
}

// Used only by the disposable Windows runner. Never replace a registered installation.
fn self_test(mut plan: Plan) -> ResultOf<()> {
    let work = PathBuf::from(std::env::var_os("RUNNER_TEMP").ok_or("RUNNER_TEMP")?)
        .join("x2zapret Setup Проверка");
    let output = std::env::current_dir()
        .map_err(err)?
        .join("artifacts/setup-check");
    fs::create_dir(&output).map_err(err)?;
    fs::create_dir(&work).map_err(err)?;
    wizard::preview(&plan, &output)?;
    plan.root = work.join("x2zapret");
    plan.start = true;
    plan.desktop = true;
    wizard::check_operation(&plan)?;
    let verify = || -> ResultOf<()> {
        if integration::location().as_ref() != Some(&plan.root)
            || integration::options(&plan.root) != (true, true)
        {
            return Err("Не созданы ярлыки или запись удаления".into());
        }
        engine::verified_client(&plan.root)?;
        let marker = plan.root.join("personal.txt");
        fs::write(&marker, b"keep").map_err(err)?;
        {
            let _running = lock(w!("Local\\X2AIR.Rust.Client"), "Проверка занятости клиента")?;
            if plan.run(|_| {}).is_ok() {
                return Err("Установка разрешена во время работы клиента.".into());
            }
        }
        let mut update = plan.clone();
        update.update = true;
        update.desktop = false;
        wizard::check_operation(&update)?;
        if integration::options(&plan.root) != (false, true) {
            return Err("Ярлыки не обновлены".into());
        }
        let probe = plan.root.join("README.md");
        let bytes = fs::read(&probe).map_err(err)?;
        fs::remove_file(&probe).map_err(err)?;
        if engine::install(&plan.root, |_| {}, || Err("rollback".into()))
            .err()
            .as_deref()
            != Some("rollback")
            || probe.exists()
            || !engine::installed(&plan.root)
        {
            return Err("Не проверен откат установки".into());
        }
        wizard::check_operation(&update)?;
        if fs::read(&probe).map_err(err)? != bytes {
            return Err("Установщик не восстановил отсутствующий файл".into());
        }
        if engine::remove(&plan.root, || Err("rollback".into()))
            .err()
            .as_deref()
            != Some("rollback")
            || !engine::installed(&plan.root)
            || integration::options(&plan.root) != (false, true)
            || fs::read(&marker).map_err(err)? != b"keep"
        {
            return Err("Не проверен откат удаления".into());
        }
        engine::verified_client(&plan.root)?;
        Ok(())
    }();
    plan.remove = true;
    wizard::check_operation(&plan)?;
    verify?;
    if integration::location().is_some()
        || plan.root.join("x2zapret-rust.exe").exists()
        || plan.root.join("X2Setup.exe").exists()
        || fs::read(plan.root.join("personal.txt")).map_err(err)? != b"keep"
    {
        return Err("Ошибка удаления".into());
    }
    plan.remove = false;
    plan.desktop = false;
    plan.start = false;
    wizard::check_operation(&plan)?;
    let reinstalled = integration::location().as_ref() == Some(&plan.root)
        && integration::options(&plan.root) == (false, false)
        && engine::verified_client(&plan.root).is_ok()
        && fs::read(plan.root.join("personal.txt")).is_ok_and(|bytes| bytes == b"keep");
    if reinstalled {
        fs::remove_file(plan.root.join("personal.txt")).map_err(err)?;
    }
    plan.remove = true;
    wizard::check_operation(&plan)?;
    if !reinstalled || integration::location().is_some() || plan.root.exists() {
        return Err("Не проверена повторная установка с сохранением данных".into());
    }
    fs::remove_dir(work).map_err(err)?;
    fs::write(
        output.join("ok.txt"),
        "install update rollback uninstall reinstall",
    )
    .map_err(err)
}
