//! Exercise the actual release executables on a disposable GitHub-hosted desktop.
//! Never send system-wide input or fall back to another process's window.
#![cfg(windows)]

use std::{
    env, fs,
    path::PathBuf,
    process::{Child, Command},
    ptr::null,
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, RECT},
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

const SETUP: PCWSTR = w!("Zuya73.X2AIR.Install");
const APP: PCWSTR = w!("X2AIR.Rust.Desktop");

fn until<T>(label: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "timeout: {label}"
        );
        sleep(Duration::from_millis(50));
    }
}

fn window(class: PCWSTR, process: &Child) -> HWND {
    until("visible window in launched process", || unsafe {
        let hwnd = FindWindowW(class, null());
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        (pid == process.id() && IsWindowVisible(hwnd) != 0).then_some(hwnd)
    })
}

fn post(hwnd: HWND, message: u32, key: usize, pos: isize) {
    assert_ne!(unsafe { PostMessageW(hwnd, message, key, pos) }, 0);
}

fn click(hwnd: HWND, x: i32, y: i32) {
    let mut r = RECT::default();
    assert_ne!(unsafe { GetClientRect(hwnd, &mut r) }, 0);
    let xy = (x * r.right / 780) | ((y * r.bottom / 452) << 16);
    post(hwnd, WM_LBUTTONDOWN, 1, xy as isize);
    post(hwnd, WM_LBUTTONUP, 0, xy as isize);
}

fn exited(child: &mut Child) {
    let status = until("clean exit", || child.try_wait().unwrap());
    assert!(status.success(), "{status}");
}

fn finish(child: &mut Child, hwnd: HWND) {
    // The wizard ignores close while its worker is still committing. Wait until
    // the UI has consumed the completion event, not just for the files to appear.
    let status = until("wizard completion", || {
        let status = child.try_wait().unwrap();
        if status.is_none() {
            unsafe {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
        }
        status
    });
    assert!(status.success(), "{status}");
}

#[test]
#[ignore = "requires a packaged installer and an empty disposable Windows profile"]
fn packaged_windows_session() {
    assert_eq!(
        env::var("RUNNER_ENVIRONMENT").as_deref(),
        Ok("github-hosted")
    );
    assert_eq!(env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    let setup = PathBuf::from(env::var_os("X2_UI_SETUP").unwrap());
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").unwrap());
    let root = local.join("Programs/X2AIR");
    let data = local.join("x2zapret/rust");
    assert!(!root.try_exists().unwrap() && !data.try_exists().unwrap());
    for class in [APP, SETUP] {
        assert!(unsafe { FindWindowW(class, null()).is_null() });
    }

    println!("Cancel clean setup with Escape");
    let mut wizard = Command::new(&setup).spawn().unwrap();
    post(window(SETUP, &wizard), WM_KEYDOWN, VK_ESCAPE as usize, 1);
    exited(&mut wizard);
    assert!(!root.exists());

    println!("Install from the visible wizard and verify the installed executable");
    let mut wizard = Command::new(&setup).spawn().unwrap();
    let hwnd = window(SETUP, &wizard);
    click(hwnd, 410, 253);
    click(hwnd, 410, 253);
    click(hwnd, 640, 392);
    let receipt = root.join(".x2air-install.json");
    until("installation receipt", || receipt.is_file().then_some(()));
    finish(&mut wizard, hwnd);
    let client = root.join("x2zapret-rust.exe");
    assert_eq!(
        fs::read(&client).unwrap(),
        fs::read(env::var_os("X2_UI_CLIENT").unwrap()).unwrap()
    );

    println!("Launch from another directory, check single instance, close normally");
    fs::create_dir_all(&data).unwrap();
    let settings = data.join("settings.json");
    fs::write(&settings, br#"{"minimizeToTray":false,"theme":"Light"}"#).unwrap();
    let mut first = Command::new(&client).spawn().unwrap();
    let hwnd = window(APP, &first);
    for mode in [Some("--tray"), None] {
        let mut second = Command::new(&client).args(mode).spawn().unwrap();
        exited(&mut second);
        assert_eq!(window(APP, &first), hwnd);
    }
    post(hwnd, WM_CLOSE, 0, 0);
    exited(&mut first);
    let saved = fs::read(&settings).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&saved).unwrap()["theme"],
        "Light"
    );

    println!("Repair a missing file using Enter and preserve user preferences");
    let file = root.join("README.md");
    let expected = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    let mut wizard = Command::new(&setup).spawn().unwrap();
    let hwnd = window(SETUP, &wizard);
    post(hwnd, WM_KEYDOWN, VK_RETURN as usize, 1);
    until("repaired file", || file.is_file().then_some(()));
    finish(&mut wizard, hwnd);
    assert_eq!(fs::read(&file).unwrap(), expected);

    println!("Check installed DiskSpd with eight short read/write measurements");
    let scratch = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap()).join("x2-ui-disk");
    fs::create_dir(&scratch).unwrap();
    let ctx = x2zapret_rust::api::Context {
        data: data.clone(),
        bundle: root.clone(),
        confirmed: true,
        cancel: Default::default(),
    };
    let run_disk = |action, spec: &str| {
        let input = format!("{}|{spec}", scratch.display());
        let report = x2zapret_rust::catalog::dispatch("disk", action, &input, &ctx).unwrap();
        assert_eq!(
            fs::read_dir(&scratch).unwrap().count(),
            0,
            "test file leaked"
        );
        report
    };
    assert!(run_disk("integrity", "64").contains("Все байты совпали"));
    let report = run_disk("all", "256|1|1");
    assert_eq!(report.matches("Чтение:").count(), 4);
    assert_eq!(report.matches("Запись:").count(), 4);
    fs::remove_dir(&scratch).unwrap();

    println!("Uninstall using explicit mouse confirmation");
    let mut wizard = Command::new(&setup).arg("--uninstall").spawn().unwrap();
    let hwnd = window(SETUP, &wizard);
    click(hwnd, 640, 392);
    until("removed receipt", || (!receipt.exists()).then_some(()));
    finish(&mut wizard, hwnd);
    assert!(!client.exists() && !root.join("X2Setup.exe").exists());
    assert_eq!(fs::read(&settings).unwrap(), saved);
}
