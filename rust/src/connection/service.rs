//! Optional background connection. No operation on an existing legacy or third-party installation.
use super::*;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::{
    Foundation::*,
    System::{Registry::*, Services::*},
    UI::Shell::{CSIDL_PROGRAM_FILES, SHGetFolderPathW},
};
use windows_sys::core::w;
const TITLE: &str = "x2zapret Rust · Фоновое подключение";
const NAME: *const u16 = w!("zapret");
const DELETE_ACCESS: u32 = 0x10000;
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn last() -> String {
    format!("Служба Windows · {}", std::io::Error::last_os_error())
}
struct Handle(SC_HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseServiceHandle(self.0);
        }
    }
}
fn manager(create: bool) -> Fallible<Handle> {
    let access = SC_MANAGER_CONNECT | if create { SC_MANAGER_CREATE_SERVICE } else { 0 };
    let h = unsafe { OpenSCManagerW(null(), null(), access) };
    if h.is_null() {
        Err(last())
    } else {
        Ok(Handle(h))
    }
}
fn directory() -> Fallible<PathBuf> {
    let mut buf = [0; 260];
    if unsafe {
        SHGetFolderPathW(
            null_mut(),
            CSIDL_PROGRAM_FILES as i32,
            null_mut(),
            0,
            buf.as_mut_ptr(),
        )
    } != 0
    {
        return Err("Не найдена папка Program Files".into());
    }
    let dir = PathBuf::from(
        String::from_utf16(
            &buf[..buf
                .iter()
                .position(|v| *v == 0)
                .ok_or("Недопустимый путь")?],
        )
        .map_err(err)?,
    );
    if !dir.is_absolute() || !dir.is_dir() {
        return Err("Папка Program Files недоступна".into());
    }
    Ok(dir.join("X2AIR-Rust-Service"))
}
fn command(dir: &Path, opts: &Value) -> Report {
    let bin = dir.join("engine");
    let lists = dir.join("runtime-lists");
    let mut line = format!("\"{}\" --chdir", bin.join("winws2.exe").display());
    for arg in arguments(selected(opts), &bin, &lists, opts)? {
        if arg.contains(['"', '\0', '\r', '\n', '%']) || arg.ends_with('\\') {
            return Err("Параметр несовместим со службой".into());
        }
        line.push_str(&format!(" \"{arg}\""));
    }
    if line.encode_utf16().count() >= 32767 {
        return Err("Команда слишком длинная".into());
    }
    Ok(line)
}
fn owned(dir: &Path) -> Fallible<()> {
    let reg = |key: *const u16| -> Report {
        let mut value = vec![0u16; 32768];
        let mut len = (value.len() * 2) as u32;
        let code = unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                w!("SYSTEM\\CurrentControlSet\\Services\\zapret"),
                key,
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
                null_mut(),
                value.as_mut_ptr().cast(),
                &mut len,
            )
        };
        if code != 0 {
            return Err(err(std::io::Error::from_raw_os_error(code as i32)));
        }
        String::from_utf16(
            &value[..value
                .iter()
                .position(|v| *v == 0)
                .ok_or("Ошибка конфигурации")?],
        )
        .map_err(err)
    };
    if reg(w!("DisplayName"))? != TITLE
        || !reg(w!("ImagePath"))?.starts_with(&format!(
            "\"{}\" --chdir ",
            dir.join("engine").join("winws2.exe").display()
        ))
    {
        return Err("Другая установка zapret. Управляйте службой в прежней программе.".into());
    }
    Ok(())
}
fn state(service: &Handle) -> Fallible<u32> {
    let mut status = SERVICE_STATUS::default();
    if unsafe { QueryServiceStatus(service.0, &mut status) } == 0 {
        return Err(last());
    }
    Ok(status.dwCurrentState)
}
fn wait(service: &Handle, expected: u32) -> Fallible<()> {
    for _ in 0..100 {
        let value = state(service)?;
        if value == expected {
            return Ok(());
        }
        if expected == SERVICE_RUNNING && value == SERVICE_STOPPED {
            return Err("Служба завершилась при запуске".into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err("Истекло время ожидания службы Windows".into())
}
fn remove(service: Handle, dir: &Path) -> Report {
    owned(dir)?;
    let status = state(&service)?;
    if status != SERVICE_STOPPED {
        if status != SERVICE_STOP_PENDING
            && unsafe {
                ControlService(
                    service.0,
                    SERVICE_CONTROL_STOP,
                    &mut SERVICE_STATUS::default(),
                )
            } == 0
        {
            return Err(last());
        }
        wait(&service, SERVICE_STOPPED)?;
    }
    if unsafe { DeleteService(service.0) } == 0 {
        return Err(last());
    }
    drop(service);
    let result = fs::remove_dir_all(dir);
    if result.is_err() && dir.exists() {
        return Ok(format!(
            "Служба удалена. Остались файлы в {}",
            dir.display()
        ));
    }
    Ok("Фоновое подключение отключено. Общий драйвер не изменён.".into())
}
pub(super) fn run(ctx: &Context, key: &str, opts: &Value) -> Report {
    let create = key == "service-on";
    let delete = key == "service-off";
    if (create || delete) && (!ctx.confirmed || ctx.cancelled()) {
        return Err("Нет подтверждения изменения службы".into());
    }
    let dir = directory()?;
    let scm = manager(create)?;
    let access = SERVICE_QUERY_STATUS
        | if delete {
            SERVICE_STOP | DELETE_ACCESS
        } else {
            0
        };
    let current = unsafe { OpenServiceW(scm.0, NAME, access) };
    if !current.is_null() {
        let service = Handle(current);
        owned(&dir)?;
        if delete {
            return remove(service, &dir);
        }
        if create {
            return Err("Уже установлено. Для смены профиля сначала отключите службу.".into());
        }
        let id = fs::read_to_string(dir.join("profile.txt")).unwrap_or_default();
        return Ok(format!(
            "Служба x2zapret Rust · {} · профиль {id}",
            if state(&service)? == SERVICE_RUNNING {
                "запущена"
            } else {
                "остановлена"
            }
        ));
    }
    if unsafe { GetLastError() } != ERROR_SERVICE_DOES_NOT_EXIST {
        return Err(last());
    }
    if !create {
        return Ok("Фоновое подключение не установлено.".into());
    }
    super::check_running()?;
    let line = command(&dir, opts)?;
    // Create a fresh directory under Program Files. Never run privileged code from the user's data directory.
    fs::create_dir(&dir).map_err(|e| format!("Не удалось создать {} · {e}", dir.display()))?;
    let setup = (|| -> Fallible<Handle> {
        super::prepare_into(ctx, opts, &dir)?;
        save(&dir.join("profile.txt"), selected(opts).id.as_bytes())?;
        if ctx.cancelled() {
            return Err("Отменено".into());
        }
        let service = unsafe {
            CreateServiceW(
                scm.0,
                NAME,
                wide(TITLE).as_ptr(),
                SERVICE_QUERY_STATUS | SERVICE_START | SERVICE_STOP | DELETE_ACCESS,
                SERVICE_WIN32_OWN_PROCESS,
                SERVICE_AUTO_START,
                SERVICE_ERROR_NORMAL,
                wide(&line).as_ptr(),
                null(),
                null_mut(),
                null(),
                null(),
                null(),
            )
        };
        if service.is_null() {
            return Err(last());
        }
        Ok(Handle(service))
    })();
    let service = match setup {
        Ok(s) => s,
        Err(e) => {
            let _ = fs::remove_dir_all(dir);
            return Err(e);
        }
    };
    let result = if unsafe { StartServiceW(service.0, 0, null()) } == 0 {
        Err(last())
    } else {
        wait(&service, SERVICE_RUNNING)
    };
    if let Err(e) = result {
        let rollback = remove(service, &dir).unwrap_or_else(|e| e);
        return Err(format!("{e} · {rollback}"));
    }
    Ok(
        "Служба включена. Подключение сохраняется после выхода из программы и при перезагрузке."
            .into(),
    )
}

pub fn background_running() -> bool {
    let Ok(scm) = manager(false) else {
        return false;
    };
    let raw = unsafe { OpenServiceW(scm.0, NAME, SERVICE_QUERY_STATUS) };
    if raw.is_null() {
        return false;
    }
    let service = Handle(raw);
    matches!(state(&service), Ok(SERVICE_RUNNING))
        && directory().is_ok_and(|dir| owned(&dir).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn service_command_quotes_all_paths() {
        for p in profiles() {
            let opts = serde_json::json!({"strategyId":p.id});
            let line = command(Path::new(r"C:\Program Files\X2AIR-Rust-Service"), &opts).unwrap();
            assert!(line.starts_with(
                r#""C:\Program Files\X2AIR-Rust-Service\engine\winws2.exe" --chdir "--"#
            ));
            assert_eq!(line.matches('"').count(), 2 + 2 * p.arguments.len());
        }
    }
}
