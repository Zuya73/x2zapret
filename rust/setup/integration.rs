//! Per-user shell integration. No path is passed through a command interpreter.
//! Foreign links and edited shortcuts stay untouched, even during uninstall.
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows::{
    Win32::{Foundation, System::Com::*, UI::Shell::*},
    core::{GUID, Interface, PCWSTR, PWSTR, w},
};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, GENERIC_READ, HWND},
    Storage::FileSystem::{
        DELETE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FileDispositionInfo, SetFileInformationByHandle,
    },
    System::Registry::*,
};

type Outcome<T> = Result<T, String>;
const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Zuya73.X2AIR.Rust";
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const TRAY: &str = "x2zapret Rust";
const APP: &str = "x2zapret-rust.exe";
const LINK: &str = "x2zapret.lnk";
const LEGACY_LINK: &str = "X2AIR.lnk";
const OWNER: &str = "Zuya73.X2AIR.Setup.v1";
const LINKS: [(GUID, &str); 2] = [
    (FOLDERID_Desktop, "DesktopHash"),
    (FOLDERID_Programs, "StartHash"),
];
const MAX_LINK: usize = 1024 * 1024;

fn wide(text: impl AsRef<OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}
fn detail(e: impl std::fmt::Display) -> String {
    format!("Не удалось настроить интеграцию с Windows. {e}")
}

struct Apartment;
impl Apartment {
    fn enter() -> Outcome<Self> {
        // SAFETY: every successful initialization is balanced on this thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
            .ok()
            .map_err(detail)?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

// Both IShellItem::GetDisplayName and SHGetKnownFolderPath return task-allocated strings.
unsafe fn take_path(p: PWSTR) -> PathBuf {
    unsafe {
        let path = OsString::from_wide(p.as_wide());
        CoTaskMemFree(Some(p.0.cast()));
        path.into()
    }
}

pub fn browse(initial: &Path, owner: HWND) -> Option<PathBuf> {
    let _sta = Apartment::enter().ok()?;
    // SAFETY: native dialog and COM interfaces remain on the calling UI thread.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog
            .SetOptions(
                dialog.GetOptions().ok()?
                    | FOS_PICKFOLDERS
                    | FOS_FORCEFILESYSTEM
                    | FOS_PATHMUSTEXIST
                    | FOS_NOCHANGEDIR
                    | FOS_DONTADDTORECENT,
            )
            .ok()?;
        dialog.SetTitle(w!("Выберите папку для x2zapret")).ok()?;
        dialog.SetOkButtonLabel(w!("Выбрать папку")).ok()?;
        if let Some(dir) = initial.ancestors().find(|p| p.is_dir()) {
            let item: windows::core::Result<IShellItem> =
                SHCreateItemFromParsingName(PCWSTR(wide(dir).as_ptr()), None);
            if let Ok(item) = item {
                let _ = dialog.SetFolder(&item);
            }
        }
        dialog.Show(Some(Foundation::HWND(owner))).ok()?;
        Some(take_path(
            dialog
                .GetResult()
                .ok()?
                .GetDisplayName(SIGDN_FILESYSPATH)
                .ok()?,
        ))
    }
}

fn link_path(folder: GUID, create: bool) -> Outcome<PathBuf> {
    let flags = if create {
        KF_FLAG_CREATE
    } else {
        KF_FLAG_DONT_VERIFY
    };
    // SAFETY: the shell chooses the current user's redirected known folder.
    unsafe {
        let path = SHGetKnownFolderPath(&folder, flags, None).map_err(detail)?;
        Ok(take_path(path).join(LINK))
    }
}

// Generate the link in memory so publishing it can use create_new instead of
// IPersistFile::Save, which could silently replace an existing shortcut.
fn shortcut(root: &Path) -> Outcome<Vec<u8>> {
    let exe = wide(root.join(APP));
    let dir = wide(root);
    // SAFETY: COM is initialized by the caller. Buffers live through each call.
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(detail)?;
        link.SetPath(PCWSTR(exe.as_ptr())).map_err(detail)?;
        link.SetWorkingDirectory(PCWSTR(dir.as_ptr()))
            .map_err(detail)?;
        link.SetIconLocation(PCWSTR(exe.as_ptr()), 0)
            .map_err(detail)?;
        link.SetDescription(w!("x2zapret")).map_err(detail)?;
        let stream = SHCreateMemStream(None).ok_or("Недостаточно памяти для ярлыка.")?;
        link.cast::<IPersistStream>()
            .map_err(detail)?
            .Save(&stream, true)
            .map_err(detail)?;
        let mut size = 0;
        stream
            .Seek(0, STREAM_SEEK_END, Some(&mut size))
            .map_err(detail)?;
        if size == 0 || size > MAX_LINK as u64 {
            return Err("Неожиданный размер ярлыка.".into());
        }
        stream.Seek(0, STREAM_SEEK_SET, None).map_err(detail)?;
        let mut bytes = vec![0u8; size as usize];
        let mut read = 0;
        stream
            .Read(bytes.as_mut_ptr().cast(), size as u32, Some(&mut read))
            .ok()
            .map_err(detail)?;
        if read as u64 != size {
            return Err("Не удалось прочитать ярлык целиком.".into());
        }
        Ok(bytes)
    }
}

fn check(status: u32) -> Outcome<()> {
    if status == 0 {
        Ok(())
    } else {
        Err(detail(io::Error::from_raw_os_error(status as i32)))
    }
}
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}
impl Key {
    fn open(path: &str, write: bool) -> Outcome<Option<Self>> {
        let mut h = null_mut();
        let rights = KEY_QUERY_VALUE | if write { KEY_SET_VALUE } else { 0 };
        let status =
            unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, wide(path).as_ptr(), 0, rights, &mut h) };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(status)?;
        Ok(Some(Self(h)))
    }
    fn create() -> Outcome<Self> {
        let (mut h, mut result) = (null_mut(), 0);
        check(unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                wide(KEY).as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                KEY_QUERY_VALUE | KEY_SET_VALUE,
                null(),
                &mut h,
                &mut result,
            )
        })?;
        let key = Self(h);
        if result != REG_CREATED_NEW_KEY {
            return Err("Регистрация x2zapret изменилась. Повторите установку.".into());
        }
        Ok(key)
    }
    fn get(&self, name: &str) -> Outcome<Option<String>> {
        let mut buf = vec![0u16; 32768];
        let mut size = (buf.len() * 2) as u32;
        let status = unsafe {
            RegGetValueW(
                self.0,
                null(),
                wide(name).as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        check(status)?;
        let data = &buf[..(size / 2) as usize];
        let data = data
            .strip_suffix(&[0])
            .ok_or("Неверная запись в реестре.")?;
        if data.contains(&0) {
            return Err("Некорректная строка в реестре.".into());
        }
        String::from_utf16(data).map(Some).map_err(detail)
    }
    fn set(&self, name: &str, value: Option<&str>) -> Outcome<()> {
        let name = wide(name);
        let Some(value) = value else {
            return check(unsafe { RegDeleteValueW(self.0, name.as_ptr()) });
        };
        let value = wide(value);
        check(unsafe {
            RegSetValueExW(
                self.0,
                name.as_ptr(),
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * 2) as u32,
            )
        })
    }
    // Older installers stored hashes only. Never accept arbitrary paths from the registry.
    fn link_name(&self) -> Outcome<&'static str> {
        match self.get("ShortcutFile")?.as_deref() {
            None => Ok(LEGACY_LINK),
            Some(LINK) => Ok(LINK),
            _ => Err("Неизвестный формат регистрации ярлыков.".into()),
        }
    }
    fn root(&self) -> Outcome<PathBuf> {
        let root = PathBuf::from(self.get("InstallLocation")?.unwrap_or_default());
        if !root.is_absolute()
            || root.parent().is_none()
            || self.get("X2Owner")?.as_deref() != Some(OWNER)
            || self.get("UninstallString")? != Some(uninstall(&root))
        {
            return Err("Запись приложения занята другой установкой.".into());
        }
        Ok(root)
    }
    fn delete(self) -> Outcome<()> {
        check(unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, wide(KEY).as_ptr()) })
    }
}

fn uninstall(root: &Path) -> String {
    format!(r#""{}" --uninstall"#, root.join("X2Setup.exe").display())
}

pub fn location() -> Option<PathBuf> {
    Key::open(KEY, false).ok()??.root().ok()
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn delete_on_close(file: &File) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: mark the very handle that we verified, never a reopened path.
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn owned(path: &Path, expected: &str, remove: bool) -> io::Result<Option<Vec<u8>>> {
    if expected.len() != 64 {
        return Ok(None);
    }
    let file = match OpenOptions::new()
        .read(true)
        .access_mode(GENERIC_READ | if remove { DELETE } else { 0 })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .share_mode(FILE_SHARE_READ)
        .open(path)
    {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || meta.len() > MAX_LINK as u64
    {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    (&file).take(MAX_LINK as u64 + 1).read_to_end(&mut bytes)?;
    if digest(&bytes) != expected {
        return Ok(None);
    }
    if remove {
        delete_on_close(&file)?;
    }
    Ok(Some(bytes))
}

fn create_link(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use windows_sys::Win32::Foundation::GENERIC_WRITE;
    let mut file = OpenOptions::new()
        .create_new(true)
        .access_mode(GENERIC_WRITE | DELETE)
        .write(true)
        .share_mode(0)
        .open(path)?;
    if let Err(e) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        let _ = delete_on_close(&file);
        return Err(e);
    }
    Ok(())
}

pub fn options(root: &Path) -> (bool, bool) {
    let existing = || -> Option<(bool, bool)> {
        let key = Key::open(KEY, false).ok()??;
        if key.root().ok()? != root {
            return None;
        }
        let _sta = Apartment::enter().ok()?;
        let filename = key.link_name().ok()?;
        let enabled = |(folder, name)| {
            let hash = key.get(name).ok()??;
            let file = link_path(folder, false).ok()?.with_file_name(filename);
            Some(owned(&file, &hash, false).ok()?.is_some())
        };
        Some((enabled(LINKS[0])?, enabled(LINKS[1])?))
    };
    existing().unwrap_or((true, true))
}

enum Undo {
    Created(PathBuf, String),
    Removed(PathBuf, Vec<u8>),
}

#[derive(Default)]
struct Links(Vec<Undo>);
impl Links {
    fn change(
        &mut self,
        root: &Path,
        path: PathBuf,
        filename: &str,
        hash: String,
        enable: bool,
    ) -> Outcome<String> {
        if hash.is_empty() && !enable {
            return Ok(String::new());
        }
        let previous = path.with_file_name(filename);
        if enable && previous == path && owned(&path, &hash, false).map_err(detail)?.is_some() {
            return Ok(hash);
        }
        // Publish first. A collision must leave the previous link in place.
        let mut next = String::new();
        if enable {
            let bytes = shortcut(root)?;
            create_link(&path, &bytes).map_err(|e| {
                format!(
                    "Не удалось создать {}. Снимите отметку для этого ярлыка. {e}",
                    path.display()
                )
            })?;
            next = digest(&bytes);
            self.0.push(Undo::Created(path.clone(), next.clone()));
        }
        if (!enable || previous != path)
            && let Some(bytes) = owned(&previous, &hash, true).map_err(detail)?
        {
            self.0.push(Undo::Removed(previous, bytes));
        }
        Ok(next)
    }
}
impl Drop for Links {
    fn drop(&mut self) {
        for undo in self.0.drain(..).rev() {
            match undo {
                Undo::Created(path, hash) => {
                    let _ = owned(&path, &hash, true);
                }
                Undo::Removed(path, bytes) => {
                    let _ = create_link(&path, &bytes);
                }
            }
        }
    }
}

pub fn register(root: &Path, desktop: bool, start: bool) -> Outcome<()> {
    let text = root.to_str().ok_or("Недопустимый путь установки.")?;
    if !root.is_absolute() || root.parent().is_none() || text.contains(['"', '\0']) {
        return Err("Укажите полный путь к папке установки.".into());
    }
    let _sta = Apartment::enter()?;
    let existing = Key::open(KEY, true)?;
    if let Some(key) = &existing
        && key.root()? != root
    {
        return Err(
            "x2zapret уже установлен в другой папке. Обновите его там или сначала удалите.".into(),
        );
    }
    let mut links = Links::default();
    let filename = existing
        .as_ref()
        .map(Key::link_name)
        .transpose()?
        .unwrap_or(LINK);
    let mut values = vec![
        ("X2Owner", OWNER.to_owned()),
        ("InstallLocation", text.to_owned()),
        ("UninstallString", uninstall(root)),
        (
            "DisplayIcon",
            format!(r#""{}",0"#, root.join(APP).display()),
        ),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").to_owned()),
        ("Publisher", "Zuya".to_owned()),
        (
            "URLInfoAbout",
            "https://github.com/Zuya73/x2zapret".to_owned(),
        ),
        ("DisplayName", "x2zapret".to_owned()),
        ("ShortcutFile", LINK.to_owned()),
    ];
    for ((folder, name), enabled) in LINKS.into_iter().zip([desktop, start]) {
        let hash = existing
            .as_ref()
            .map(|k| k.get(name))
            .transpose()?
            .flatten()
            .unwrap_or_default();
        values.push((
            name,
            links.change(root, link_path(folder, enabled)?, filename, hash, enabled)?,
        ));
    }
    let fresh = existing.is_none();
    let key = match existing {
        Some(k) => k,
        None => Key::create()?,
    };
    let mut previous = Vec::new();
    let commit = || -> Outcome<()> {
        for (name, value) in values {
            let old = key.get(name)?;
            if old.as_deref() != Some(&value) {
                key.set(name, Some(&value))?;
                previous.push((name, old));
            }
        }
        Ok(())
    };
    if let Err(error) = commit() {
        if fresh {
            key.delete()?;
        } else {
            for (name, value) in previous.into_iter().rev() {
                key.set(name, value.as_deref())?;
            }
        }
        return Err(error);
    }
    links.0.clear();
    Ok(())
}

pub fn unregister(root: &Path) -> Outcome<()> {
    let Some(key) = Key::open(KEY, false)? else {
        return Ok(());
    };
    if key.root()? != root {
        return Err("Регистрация относится к другой установке x2zapret.".into());
    }
    let _sta = Apartment::enter()?;
    let mut links = Links::default();
    let filename = key.link_name()?;
    for (folder, name) in LINKS {
        links.change(
            root,
            link_path(folder, false)?,
            filename,
            key.get(name)?.unwrap_or_default(),
            false,
        )?;
    }
    let cmd = format!(r#""{}" --tray"#, root.join(APP).display());
    let run = Key::open(RUN, false)?;
    let remove_tray = run
        .as_ref()
        .and_then(|k| k.get(TRAY).ok())
        .flatten()
        .as_deref()
        == Some(&cmd);
    let tray = if remove_tray {
        Key::open(RUN, true)?
    } else {
        None
    };
    let tray = tray.filter(|k| k.get(TRAY).ok().flatten().as_deref() == Some(&cmd));
    if let Some(run) = &tray {
        run.set(TRAY, None)?;
    }
    if let Err(error) = key.delete() {
        if let Some(run) = tray
            && run.get(TRAY)?.is_none()
        {
            run.set(TRAY, Some(&cmd))?;
        }
        return Err(error);
    }
    links.0.clear();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn migration_preserves_foreign_links_and_rolls_back_both_folders() {
        let root = std::env::temp_dir().join(format!("x2-links-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let second = root.join("start");
        fs::create_dir(&second).unwrap();
        fs::write(root.join(APP), b"fixture").unwrap();
        let _sta = Apartment::enter().unwrap();
        let old = root.join(LEGACY_LINK);
        let new = root.join(LINK);
        let hash = digest(b"legacy");
        fs::write(&old, b"legacy").unwrap();
        fs::write(second.join(LEGACY_LINK), b"legacy").unwrap();
        fs::write(second.join(LINK), b"foreign").unwrap();
        {
            let mut links = Links::default();
            links
                .change(&root, new.clone(), LEGACY_LINK, hash.clone(), true)
                .unwrap();
            assert!(new.is_file() && !old.exists());
            assert!(
                links
                    .change(&root, second.join(LINK), LEGACY_LINK, hash.clone(), true)
                    .is_err()
            );
        }
        assert!(!new.exists());
        assert_eq!(fs::read(&old).unwrap(), b"legacy");
        assert_eq!(fs::read(second.join(LEGACY_LINK)).unwrap(), b"legacy");
        assert_eq!(fs::read(second.join(LINK)).unwrap(), b"foreign");
        fs::write(&old, b"edited").unwrap();
        let mut links = Links::default();
        let next = links
            .change(&root, new.clone(), LEGACY_LINK, hash, true)
            .unwrap();
        assert!(owned(&new, &next, false).unwrap().is_some());
        links.change(&root, new.clone(), LINK, next, false).unwrap();
        links.0.clear();
        assert!(!new.exists());
        assert_eq!(fs::read(&old).unwrap(), b"edited");
        for file in [
            old,
            second.join(LEGACY_LINK),
            second.join(LINK),
            root.join(APP),
        ] {
            fs::remove_file(file).unwrap();
        }
        fs::remove_dir(second).unwrap();
        fs::remove_dir(root).unwrap();
    }

    #[test]
    fn shortcut_opens_the_client_and_rejects_foreign_replacements() {
        let root = std::env::temp_dir().join(format!("X2 тест ярлыка {}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join(LINK);
        let target = root.join(APP);
        fs::write(&target, b"fixture").unwrap();
        let _sta = Apartment::enter().unwrap();
        let bytes = shortcut(&root).unwrap();
        let hash = digest(&bytes);
        create_link(&path, &bytes).unwrap();
        // SAFETY: only load a shortcut generated by this test, without executing it.
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.cast::<IPersistFile>()
                .unwrap()
                .Load(PCWSTR(wide(&path).as_ptr()), STGM_READ)
                .unwrap();
            let mut dest = [0u16; 1024];
            link.GetPath(&mut dest, null_mut(), 0).unwrap();
            let len = dest.iter().position(|v| *v == 0).unwrap();
            let resolved = PathBuf::from(OsString::from_wide(&dest[..len]));
            assert_eq!(
                resolved.canonicalize().unwrap(),
                target.canonicalize().unwrap()
            );
        }
        let removed = owned(&path, &hash, true).unwrap().unwrap();
        assert!(!path.exists());
        drop(Links(vec![Undo::Removed(path.clone(), removed)]));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        fs::write(&path, b"edited").unwrap();
        assert!(create_link(&path, &bytes).is_err());
        drop(Links(vec![Undo::Created(path.clone(), hash)]));
        assert_eq!(fs::read(&path).unwrap(), b"edited");
        fs::remove_file(path).unwrap();
        fs::remove_file(target).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
