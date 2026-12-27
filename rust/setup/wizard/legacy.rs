//! Guide a user with the previous system-wide install through Windows Settings.
//! Never execute a path from an uninstall string, or remove files from Program Files.
use super::{ResultOf, TITLE, wide};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::{
    Win32::UI::{
        Shell::{CSIDL_PROGRAM_FILES, SHGetFolderPathW, ShellExecuteW},
        WindowsAndMessaging::*,
    },
    core::w,
};

fn previous_installation(root: &Path) -> bool {
    let dir = root.join("x2zapret");
    dir.join("x2zapret.exe").is_file() && dir.join("Uninstall.exe").is_file()
}

pub(super) fn prepare() -> ResultOf<bool> {
    let mut buffer = [0u16; 260];
    // This is an optional migration hint. A missing folder must not block setup.
    if unsafe {
        SHGetFolderPathW(
            null_mut(),
            CSIDL_PROGRAM_FILES as i32,
            null_mut(),
            0,
            buffer.as_mut_ptr(),
        )
    } != 0
    {
        return Ok(true);
    }
    let Some(end) = buffer.iter().position(|c| *c == 0) else {
        return Ok(true);
    };
    let path = String::from_utf16_lossy(&buffer[..end]);
    let root = Path::new(&path);
    if !root.is_absolute() || !previous_installation(root) {
        return Ok(true);
    }
    let question = wide(
        "Обнаружена прежняя версия x2zapret в Program Files.\n\nЗакройте её через значок рядом с часами. Открыть список приложений Windows для удаления x2zapret?\n\nДа — перейти к удалению.\nНет — установить x2zapret отдельно.\nОтмена — выйти из мастера.",
    );
    match unsafe {
        MessageBoxW(
            null_mut(),
            question.as_ptr(),
            TITLE,
            MB_YESNOCANCEL | MB_ICONINFORMATION,
        )
    } {
        IDYES => (),
        IDNO => return Ok(true),
        _ => return Ok(false),
    }
    let opened = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            w!("ms-settings:appsfeatures"),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    if opened as isize <= 32 {
        return Err("Не удалось открыть список приложений. Удалите прежний x2zapret через параметры Windows и снова откройте мастер.".into());
    }
    let wait = wide(
        "В списке приложений выберите x2zapret и нажмите «Удалить». Дождитесь окончания удаления, затем нажмите «Повторить».\n\nНе удаляйте папку с настройками %ProgramData%\\Z-zapret.",
    );
    while previous_installation(root) {
        if unsafe {
            MessageBoxW(
                null_mut(),
                wait.as_ptr(),
                TITLE,
                MB_RETRYCANCEL | MB_ICONINFORMATION,
            )
        } != IDRETRY
        {
            return Ok(false);
        }
    }
    Ok(true)
}

#[test]
fn detects_installed_pair_but_not_portable_or_new_clients() {
    let root = std::env::temp_dir().join(format!("x2-previous-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let dir = root.join("x2zapret");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("x2zapret.exe"), b"fixture").unwrap();
    assert!(!previous_installation(&root));
    std::fs::write(dir.join("Uninstall.exe"), b"fixture").unwrap();
    assert!(previous_installation(&root));
    std::fs::rename(dir.join("x2zapret.exe"), dir.join("x2zapret-rust.exe")).unwrap();
    assert!(!previous_installation(&root));
    std::fs::remove_dir_all(&root).unwrap();
}
