//! Inspect only local files for the exact observed PID + creation time. No
//! process command lines, executable paths or signer identities enter reports.
use crate::maintenance::files;
use std::ffi::OsString;
use std::fs::File;
use std::os::windows::{
    ffi::OsStringExt,
    io::{AsRawHandle, FromRawHandle, OwnedHandle},
};
use std::path::PathBuf;
use windows_sys::Win32::{
    Foundation::{FILETIME, TRUST_E_BAD_DIGEST, TRUST_E_NOSIGNATURE},
    Security::WinTrust::*,
    Storage::FileSystem::GetDriveTypeW,
    System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    },
};

fn query(pid: u32, born: u64) -> Option<i32> {
    // SAFETY: query-only access. The owned handle closes on every return.
    let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if raw.is_null() {
        return None;
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut created = FILETIME::default();
    let mut exit = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: four distinct, writable FILETIMEs, handle remains owned.
    if unsafe {
        GetProcessTimes(
            handle.as_raw_handle(),
            &mut created,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    } == 0
    {
        return None;
    }
    let actual = ((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64;
    // CIM DateTime has microsecond resolution. A reused PID is not the observed process.
    if actual.abs_diff(born) >= 10 {
        return None;
    }
    let mut buf = vec![0u16; 32768];
    let mut len = buf.len() as u32;
    // SAFETY: len is the capacity in writable UTF-16 units.
    if unsafe { QueryFullProcessImageNameW(handle.as_raw_handle(), 0, buf.as_mut_ptr(), &mut len) }
        == 0
    {
        return None;
    }
    if buf.get(len as usize) != Some(&0) {
        return None;
    }
    let wide = buf.get(..len as usize)?;
    if wide.len() < 4
        || !(65..=90).contains(&wide[0]) && !(97..=122).contains(&wide[0])
        || wide[1..3] != [58, 92]
        || wide[3..].contains(&58)
        || wide.contains(&0)
    {
        return None;
    }
    let root = [wide[0], 58, 92, 0];
    // SAFETY: terminated absolute drive root. Exclude network, removable and unknown drives.
    if unsafe { GetDriveTypeW(root.as_ptr()) } != 3 {
        return None;
    }
    let path = PathBuf::from(OsString::from_wide(wide));
    files::check(&path).ok()?;
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > 128 * 1024 * 1024 {
        return None;
    }
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: buf.as_ptr(),
        hFile: file.as_raw_handle(),
        ..Default::default()
    };
    let mut request = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut info },
        dwStateAction: WTD_STATEACTION_IGNORE,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL | WTD_REVOCATION_CHECK_NONE,
        ..Default::default()
    };
    let mut policy = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    // SAFETY: all pointers and file handles remain live for the synchronous call.
    // No persistent verification state or UI, certificate downloads disabled.
    Some(unsafe {
        WinVerifyTrust(
            std::ptr::null_mut(),
            &mut policy,
            (&mut request as *mut WINTRUST_DATA).cast(),
        )
    })
}

pub(super) fn status(pid: u32, born: u64) -> &'static str {
    match query(pid, born) {
        Some(0) => "подтверждена локально",
        Some(TRUST_E_NOSIGNATURE) => "встроенная подпись не найдена",
        Some(TRUST_E_BAD_DIGEST) => {
            "контрольная сумма подписи не совпала. Проверьте файл антивирусом"
        }
        Some(_) => "доверие не подтверждено локально",
        None => "проверка недоступна",
    }
}

#[test]
fn does_not_check_reused_pid() {
    assert_eq!(query(std::process::id(), 1), None);
}
