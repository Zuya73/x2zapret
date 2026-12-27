//! Exercise the actual release executables on a disposable GitHub-hosted desktop.
//! Never send system-wide input or fall back to another process's window.
#![cfg(windows)]

use std::{
    env,
    ffi::OsString,
    fs,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    ptr::null,
    thread::sleep,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::{HWND, RECT, WAIT_OBJECT_0},
        System::Threading::{
            GetExitCodeProcess, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
        },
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

fn pid_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    pid
}

fn window(class: PCWSTR, process: &Child) -> HWND {
    until("visible window in launched process", || unsafe {
        let hwnd = FindWindowW(class, null());
        (pid_of(hwnd) == process.id() && IsWindowVisible(hwnd) != 0).then_some(hwnd)
    })
}

fn post(hwnd: HWND, message: u32, key: usize, pos: isize) {
    assert_ne!(unsafe { PostMessageW(hwnd, message, key, pos) }, 0);
}

// Logical centres of the custom-drawn controls. Convert to the actual
// client size each time, including on a scaled or constrained desktop.
#[derive(Clone, Copy)]
enum Button {
    Browse,
    Desktop,
    Start,
    Primary,
    Cancel,
    Close,
}

impl Button {
    fn position(self, hwnd: HWND) -> Option<isize> {
        let (x, y) = match self {
            Self::Browse => (530, 181),
            Self::Desktop => (410, 253),
            Self::Start => (410, 292),
            Self::Primary => (640, 392),
            Self::Cancel => (457, 392),
            Self::Close => (748, 28),
        };
        let mut r = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut r) } == 0 {
            return None;
        }
        Some(((x * r.right / 780) | ((y * r.bottom / 452) << 16)) as isize)
    }

    fn click(self, hwnd: HWND) {
        let xy = self.position(hwnd).expect("wizard client rectangle");
        post(hwnd, WM_LBUTTONDOWN, 1, xy);
        post(hwnd, WM_LBUTTONUP, 0, xy);
    }
}

fn keys(hwnd: HWND, seq: &[u16]) {
    for &key in seq {
        post(hwnd, WM_KEYDOWN, key as usize, 1);
        // Escape or the final activation may already have destroyed the window.
        unsafe {
            assert!(
                PostMessageW(hwnd, WM_KEYUP, key as usize, 0xc0000001) != 0 || IsWindow(hwnd) == 0
            );
        }
    }
}

fn exited(child: &mut Child) {
    let status = until("clean exit", || child.try_wait().unwrap());
    assert!(status.success(), "{status}");
}

fn finish(child: &mut Child, hwnd: HWND, button: Button) {
    // The receipt becomes visible before the UI consumes the worker's result.
    // While busy the wizard ignores clicks. Retry only in this process and
    // tolerate destruction between the last two messages.
    let status = until("wizard completion", || {
        let status = child.try_wait().unwrap();
        if status.is_none()
            && pid_of(hwnd) == child.id()
            && let Some(xy) = button.position(hwnd)
        {
            unsafe {
                PostMessageW(hwnd, WM_LBUTTONDOWN, 1, xy);
                PostMessageW(hwnd, WM_LBUTTONUP, 0, xy);
            }
        }
        status
    });
    assert!(status.success(), "{status}");
}

fn cancel_browse(hwnd: HWND, wizard: &Child) {
    Button::Browse.click(hwnd);
    let picker = until("folder picker owned by setup", || unsafe {
        let popup = GetWindow(hwnd, GW_ENABLEDPOPUP);
        (!popup.is_null()
            && popup != hwnd
            && pid_of(popup) == wizard.id()
            && GetAncestor(popup, GA_ROOTOWNER) == hwnd
            && IsWindowVisible(popup) != 0
            && IsWindowEnabled(hwnd) == 0)
            .then_some(popup)
    });
    post(picker, WM_CLOSE, 0, 0);
    until("folder picker cancelled", || unsafe {
        (pid_of(hwnd) == wizard.id() && IsWindowEnabled(hwnd) != 0 && IsWindowVisible(picker) == 0)
            .then_some(())
    });
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { windows::Win32::System::Com::CoUninitialize() }
    }
}

fn shortcuts() -> [PathBuf; 2] {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Programs, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
        },
    };
    [FOLDERID_Desktop, FOLDERID_Programs].map(|folder| unsafe {
        let p = SHGetKnownFolderPath(&folder, KF_FLAG_DONT_VERIFY, None).unwrap();
        let file = PathBuf::from(OsString::from_wide(p.as_wide())).join("x2zapret.lnk");
        CoTaskMemFree(Some(p.0.cast()));
        file
    })
}

fn check_links(expected: [bool; 2]) {
    for (link, enabled) in shortcuts().into_iter().zip(expected) {
        assert_eq!(
            link.try_exists().unwrap(),
            enabled,
            "shortcut {}",
            link.display()
        );
        if enabled {
            // Validate the Shell Link header, not just an empty placeholder.
            let bytes = fs::read(&link).unwrap();
            assert!(bytes.len() >= 76 && bytes.starts_with(&76u32.to_le_bytes()));
        }
    }
}

fn close_launched_client(client: &Path, parent: u32) {
    use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, System::Diagnostics::ToolHelp::*};
    let hwnd = until("client launched from setup", || unsafe {
        let hwnd = FindWindowW(APP, null());
        (!hwnd.is_null() && IsWindowVisible(hwnd) != 0).then_some(hwnd)
    });
    // The wizard creates this process. Verify both parent PID and executable
    // path before posting to its window, then wait using a real process handle.
    let pid = pid_of(hwnd);
    unsafe {
        let handle = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        assert!(!handle.is_null());
        let process = OwnedHandle::from_raw_handle(handle);
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        assert_ne!(snap, INVALID_HANDLE_VALUE);
        let snapshot = OwnedHandle::from_raw_handle(snap);
        let mut entry = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        assert_ne!(Process32FirstW(snapshot.as_raw_handle(), &mut entry), 0);
        while entry.th32ProcessID != pid {
            assert_ne!(
                Process32NextW(snapshot.as_raw_handle(), &mut entry),
                0,
                "missing client PID"
            );
        }
        assert_eq!(entry.th32ParentProcessID, parent);
        let mut buf = vec![0u16; 32768];
        let mut len = buf.len() as u32;
        assert_ne!(
            QueryFullProcessImageNameW(
                process.as_raw_handle(),
                PROCESS_NAME_WIN32,
                buf.as_mut_ptr(),
                &mut len
            ),
            0
        );
        let path = PathBuf::from(OsString::from_wide(&buf[..len as usize]));
        assert_eq!(path.canonicalize().unwrap(), client.canonicalize().unwrap());
        assert_eq!(pid_of(hwnd), pid);
        post(hwnd, WM_CLOSE, 0, 0);
        assert_eq!(
            WaitForSingleObject(process.as_raw_handle(), 30000),
            WAIT_OBJECT_0
        );
        let mut code = 0;
        assert_ne!(GetExitCodeProcess(process.as_raw_handle(), &mut code), 0);
        assert_eq!(code, 0);
    }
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
    let root = local.join("Programs/x2zapret");
    let data = local.join("x2zapret/rust");
    assert!(!root.try_exists().unwrap() && !data.try_exists().unwrap());
    for class in [APP, SETUP] {
        assert!(unsafe { FindWindowW(class, null()).is_null() });
    }

    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .unwrap();
    let _apartment = Apartment;

    println!("Cancel setup with Escape, folder picker + Cancel and title-bar Close");
    check_links([false, false]);
    for action in 0..3 {
        let mut wizard = Command::new(&setup).spawn().unwrap();
        let hwnd = window(SETUP, &wizard);
        match action {
            0 => keys(hwnd, &[VK_ESCAPE]),
            1 => {
                cancel_browse(hwnd, &wizard);
                Button::Cancel.click(hwnd);
            }
            _ => Button::Close.click(hwnd),
        }
        exited(&mut wizard);
        assert!(!root.exists() && !data.exists());
        check_links([false, false]);
    }

    println!("Install from the visible wizard without shortcuts and open the installed client");
    // Redirect only this process tree's legacy data root. No changes to the
    // real machine-wide installation or its configuration.
    let old_data = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap()).join("x2-old-profile");
    fs::create_dir(&old_data).unwrap();
    let old = old_data.join("Z-zapret");
    fs::create_dir_all(old.join("lists")).unwrap();
    let preferences = br#"{"minimizeToTray":false,"theme":"Light","tcpPorts":"443,8443"}"#;
    fs::write(old.join("settings.json"), preferences).unwrap();
    let user_list = "lists/list-general-user.txt";
    fs::write(old.join(user_list), b"example.org").unwrap();
    let settings = data.join("settings.json");
    let mut wizard = Command::new(&setup)
        .env("ProgramData", &old_data)
        .spawn()
        .unwrap();
    let hwnd = window(SETUP, &wizard);
    Button::Desktop.click(hwnd);
    Button::Start.click(hwnd);
    Button::Primary.click(hwnd);
    let receipt = root.join(".x2air-install.json");
    until("installation receipt", || receipt.is_file().then_some(()));
    finish(&mut wizard, hwnd, Button::Primary);
    let client = root.join("x2zapret-rust.exe");
    close_launched_client(&client, wizard.id());
    assert_eq!(fs::read(data.join(user_list)).unwrap(), b"example.org");
    assert_eq!(fs::read(old.join("settings.json")).unwrap(), preferences);
    let imported: serde_json::Value =
        serde_json::from_slice(&fs::read(&settings).unwrap()).unwrap();
    assert_eq!(imported["tcpPorts"], "443,8443");
    println!("Migrated previous x2zapret preferences and user list on first launch");
    fs::remove_dir_all(&old_data).unwrap();
    check_links([false, false]);
    assert_eq!(
        fs::read(&client).unwrap(),
        fs::read(env::var_os("X2_UI_CLIENT").unwrap()).unwrap()
    );

    println!("Launch from another directory, check single instance, close normally");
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
    // Update mode has a fixed destination. Its first two tab stops are the
    // desktop and Start menu options. Enable both and activate Repair.
    keys(
        hwnd,
        &[VK_TAB, VK_SPACE, VK_TAB, VK_SPACE, VK_TAB, VK_RETURN],
    );
    until("repaired file", || file.is_file().then_some(()));
    finish(&mut wizard, hwnd, Button::Cancel);
    assert_eq!(fs::read(&file).unwrap(), expected);
    check_links([true, true]);

    println!("Disable only the desktop shortcut and preserve the Start menu shortcut");
    let mut wizard = Command::new(&setup).spawn().unwrap();
    let hwnd = window(SETUP, &wizard);
    Button::Desktop.click(hwnd);
    keys(hwnd, &[VK_RETURN]);
    let desktop = shortcuts()[0].clone();
    until("desktop shortcut disabled", || {
        (!desktop.try_exists().unwrap()).then_some(())
    });
    finish(&mut wizard, hwnd, Button::Cancel);
    check_links([false, true]);
    assert_eq!(fs::read(&settings).unwrap(), saved);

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

    println!("Uninstall requires explicit confirmation. Tab and Space choose Cancel");
    let mut wizard = Command::new(&setup).arg("--uninstall").spawn().unwrap();
    let hwnd = window(SETUP, &wizard);
    keys(hwnd, &[VK_RETURN, VK_TAB, VK_SPACE]);
    exited(&mut wizard);
    assert!(receipt.exists() && client.exists());
    check_links([false, true]);

    println!("Uninstall using explicit mouse confirmation");
    let mut wizard = Command::new(&setup).arg("--uninstall").spawn().unwrap();
    let hwnd = window(SETUP, &wizard);
    Button::Primary.click(hwnd);
    until("removed receipt", || (!receipt.exists()).then_some(()));
    finish(&mut wizard, hwnd, Button::Primary);
    check_links([false, false]);
    assert!(!client.exists() && !root.join("X2Setup.exe").exists());
    assert_eq!(fs::read(data.join(user_list)).unwrap(), b"example.org");
    assert_eq!(fs::read(&settings).unwrap(), saved);
}
