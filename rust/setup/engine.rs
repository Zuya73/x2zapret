//! Per-user installation. Never recursively delete the destination or take a path
//! from an on-disk manifest. All targets come from the embedded file table.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, Metadata};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};

type Outcome<T> = Result<T, String>;
type Entry<'a> = (&'a str, &'a [u8], &'a str);
const PAYLOAD: &[Entry<'_>] = include!(concat!(env!("OUT_DIR"), "/x2_payload.rs"));
const CLIENT: &str = "x2zapret-rust.exe";
const SETUP: &str = "X2Setup.exe";
const RECEIPT: &str = ".x2air-install.json";
const RETAINED: &str = ".x2air-retained";
const PRODUCT: &str = "Zuya73/x2zapret/rust/v1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    product: String,
    version: String,
    files: BTreeMap<String, String>,
}

fn error(e: io::Error) -> String {
    format!("Не удалось изменить файлы. Закройте x2zapret и проверьте доступ к папке. {e}")
}

fn valid_name(s: &str) -> bool {
    let stem = s.split('.').next().unwrap().trim_end().to_ascii_uppercase();
    let port = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"));
    !s.is_empty()
        && !s.ends_with(['.', ' '])
        && !s.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !s.chars().any(char::is_control)
        && !matches!(
            stem.as_str(),
            "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
        )
        && !port
            .is_some_and(|s| matches!(s, "¹" | "²" | "³") || matches!(s.as_bytes(), [b'0'..=b'9']))
}

fn overlaps_data(root: &Path, local: &Path) -> bool {
    let store = local.join("x2zapret/rust");
    let fold = |path: &Path| {
        path.components()
            .map(|v| v.as_os_str().to_string_lossy().to_lowercase())
            .collect::<Vec<_>>()
    };
    let store = fold(&store);
    let root = fold(root);
    root.starts_with(&store) || store.starts_with(&root)
}

fn safe_root(root: &Path) -> Outcome<()> {
    #[cfg(windows)]
    if !matches!(root.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
    {
        return Err("Выберите папку на локальном диске.".into());
    }
    if !root.is_absolute()
        || root.parent().is_none()
        || root.components().any(|part| match part {
            Component::Normal(name) => !name.to_str().is_some_and(valid_name),
            Component::ParentDir | Component::CurDir => true,
            _ => false,
        })
    {
        return Err("Выберите отдельную папку без переходов между каталогами.".into());
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA")
        && overlaps_data(root, Path::new(&local))
    {
        return Err("Выберите отдельную папку вне хранилища настроек x2zapret.".into());
    }
    for dir in root.ancestors() {
        if inspect(dir)?.is_some_and(|info| !info.is_dir()) {
            return Err("На месте папки обнаружен файл.".into());
        }
    }
    Ok(())
}

fn inspect(path: &Path) -> Outcome<Option<Metadata>> {
    let info = match fs::symlink_metadata(path) {
        Ok(info) => info,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(error(e)),
    };
    #[cfg(windows)]
    let linked = std::os::windows::fs::MetadataExt::file_attributes(&info) & 0x400 != 0;
    #[cfg(not(windows))]
    let linked = info.is_symlink();
    if linked {
        return Err("Установка через ссылки или точки повторной обработки запрещена.".into());
    }
    Ok(Some(info))
}

fn file_hash(path: &Path) -> Outcome<Option<String>> {
    let Some(info) = inspect(path)? else {
        return Ok(None);
    };
    if !info.is_file() || info.len() > 256 * 1024 * 1024 {
        return Err(format!("Неожиданный файл {}.", path.display()));
    }
    let mut sha = Sha256::new();
    io::copy(&mut File::open(path).map_err(error)?, &mut sha).map_err(error)?;
    Ok(Some(format!("{:x}", sha.finalize())))
}

fn receipt(root: &Path) -> Outcome<Option<(Receipt, String)>> {
    let marker = root.join(RECEIPT);
    let Some(info) = inspect(&marker)? else {
        return Ok(None);
    };
    let invalid = "Повреждён список файлов x2zapret. Выберите другую папку.";
    if !info.is_file() || info.len() > 1024 * 1024 {
        return Err(invalid.into());
    }
    let mut bytes = vec![];
    File::open(marker)
        .map_err(error)?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .map_err(error)?;
    let own: Receipt = serde_json::from_slice(&bytes).map_err(|_| invalid)?;
    if own.product != PRODUCT
        || !own.files.contains_key(CLIENT)
        || !own.files.contains_key(SETUP)
        || own.files.iter().any(|(name, hash)| {
            !name.split('/').all(valid_name)
                || hash.len() != 64
                || !hash.bytes().all(|c| c.is_ascii_hexdigit())
        })
    {
        return Err(invalid.into());
    }
    Ok(Some((own, format!("{:x}", Sha256::digest(bytes)))))
}

pub fn installed(root: &Path) -> bool {
    safe_root(root).is_ok() && matches!(receipt(root), Ok(Some(_)))
}

// Re-check the installed client at launch. A different program may have
// replaced the executable while the completion screen was visible.
#[cfg(any(test, windows))]
pub fn verified_client(root: &Path) -> Outcome<PathBuf> {
    safe_root(root)?;
    let exe = root.join(CLIENT);
    let expected = PAYLOAD.iter().find(|f| f.0 == CLIENT).map(|f| f.2);
    if expected.is_none() || file_hash(&exe)?.as_deref() != expected {
        return Err("Файл x2zapret изменён или отсутствует. Повторите установку.".into());
    }
    Ok(exe)
}

pub fn size() -> u64 {
    if PAYLOAD.is_empty() {
        return 0;
    }
    PAYLOAD.iter().map(|(_, b, _)| b.len() as u64).sum::<u64>()
        + std::env::current_exe()
            .and_then(fs::metadata)
            .map(|m| m.len())
            .unwrap_or_default()
}

// A move must never overwrite an unexpected file that appeared during the operation.
#[cfg(windows)]
fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    // SAFETY: both NUL-terminated buffers live for the duration of this call.
    if unsafe { MoveFileW(wide(from).as_ptr(), wide(to).as_ptr()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(not(windows))]
fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to)?;
    fs::remove_file(from)
}

struct Change {
    path: PathBuf,
    backup: Option<PathBuf>,
    written: Option<String>,
}

struct Transaction {
    dir: PathBuf,
    changes: Vec<Change>,
    created: Vec<PathBuf>,
    committed: bool,
    pending: bool,
}

impl Transaction {
    fn new(root: &Path) -> Outcome<Self> {
        // Exclusive, fixed name makes concurrent installers fail closed. An
        // interrupted transaction keeps its backups for manual recovery.
        let dir = root.join(".x2air-transaction");
        if inspect(&dir)?.is_some() {
            return Err("Обнаружена незавершённая установка. Сохраните резервные файлы из .x2air-transaction и выберите другую папку.".into());
        }
        fs::create_dir(&dir)
            .map_err(|_| "Папка занята. Завершите другую установку и проверьте права доступа.")?;
        Ok(Self {
            dir,
            changes: vec![],
            created: vec![],
            committed: false,
            pending: false,
        })
    }

    fn change(
        &mut self,
        path: PathBuf,
        owned: Option<&String>,
        new: Option<(&[u8], &str)>,
    ) -> Outcome<()> {
        let old = file_hash(&path)?;
        if old.as_ref().is_some_and(|v| Some(v) != owned) {
            // Keep modified files on uninstall, never overwrite them on repair.
            return if new.is_none() {
                Ok(())
            } else {
                Err(format!(
                    "Файл изменён или принадлежит другой программе. Сохраните его отдельно: {}",
                    path.display()
                ))
            };
        }
        if old.as_deref() == new.map(|(_, h)| h) {
            return Ok(());
        }
        let backup = if old.is_some() {
            // Windows can rename an image that is still in use, but removing
            // the backup would then fail. Check write/delete access first
            // without truncating the existing file or changing its attributes.
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                use windows_sys::Win32::Storage::FileSystem::{
                    DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_WRITE,
                };
                File::options()
                    .write(true)
                    .access_mode(FILE_GENERIC_WRITE | DELETE)
                    .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                    .open(&path)
                    .map_err(error)?;
            }
            let backup = self.dir.join(self.changes.len().to_string());
            move_new(&path, &backup).map_err(error)?;
            Some(backup)
        } else {
            None
        };
        self.changes.push(Change {
            path,
            backup,
            written: None,
        });
        let change = self.changes.last_mut().unwrap();
        if let Some((bytes, hash)) = new {
            let stage = self.dir.join("pending");
            let mut out = File::create_new(&stage).map_err(error)?;
            self.pending = true;
            out.write_all(bytes).map_err(error)?;
            out.sync_all().map_err(error)?;
            drop(out);
            if file_hash(&stage)?.as_deref() != Some(hash) {
                return Err(
                    "Контрольная сумма файла не совпала. Загрузите установщик заново.".into(),
                );
            }
            move_new(&stage, &change.path).map_err(error)?;
            self.pending = false;
            change.written = Some(hash.into());
        }
        Ok(())
    }
}

impl Drop for Transaction {
    fn drop(&mut self) {
        for c in self.changes.iter().rev() {
            if self.committed {
                if let Some(file) = &c.backup {
                    let _ = fs::remove_file(file);
                }
            } else {
                if let Some(hash) = &c.written
                    && file_hash(&c.path).ok().flatten().as_ref() == Some(hash)
                {
                    let _ = fs::remove_file(&c.path);
                }
                if let Some(file) = &c.backup {
                    let _ = move_new(file, &c.path);
                }
            }
        }
        if !self.committed {
            for dir in self.created.iter().rev() {
                let _ = fs::remove_dir(dir);
            }
        }
        if self.pending {
            let _ = fs::remove_file(self.dir.join("pending"));
        }
        let _ = fs::remove_dir(&self.dir);
    }
}

fn directories(root: &Path, name: &str) -> Outcome<Vec<PathBuf>> {
    if !name.split('/').all(valid_name) {
        return Err("Недопустимый путь в архиве.".into());
    }
    let mut dirs = vec![];
    for dir in root
        .join(name)
        .ancestors()
        .skip(1)
        .take_while(|p| *p != root)
    {
        if inspect(dir)?.is_some_and(|m| !m.is_dir()) {
            return Err("Не удалось создать папку программы.".into());
        }
        dirs.push(dir.to_path_buf());
    }
    dirs.reverse();
    Ok(dirs)
}

// An uninstall can leave user-owned files behind. This path-bound marker
// only permits a fresh install in a non-empty folder. It grants no ownership
// of any file in the folder, even when a file matches our payload byte-for-byte.
fn retained_tag(root: &Path) -> Vec<u8> {
    let path = root.to_string_lossy().to_lowercase();
    format!("{PRODUCT}\n{:x}\n", Sha256::digest(path.as_bytes())).into_bytes()
}

fn finish_removal(root: &Path) {
    if safe_root(root).is_err() {
        return;
    }
    if let Err(e) = fs::remove_dir(root)
        && e.kind() == io::ErrorKind::DirectoryNotEmpty
        && let Ok(mut marker) = File::create_new(root.join(RETAINED))
    {
        let _ = marker.write_all(&retained_tag(root));
    }
}

fn deploy(
    root: &Path,
    files: &[Entry<'_>],
    progress: impl Fn(u32),
    integrate: impl FnOnce() -> Outcome<()>,
) -> Outcome<()> {
    safe_root(root)?;
    let fresh = inspect(root)?.is_none();
    fs::create_dir_all(root).map_err(error)?;
    let result = (|| {
        safe_root(root)?;
        let prior = receipt(root)?;
        let reinstall = prior.is_none() && fs::read_dir(root).map_err(error)?.next().is_some();
        let tag = format!("{:x}", Sha256::digest(retained_tag(root)));
        if reinstall && file_hash(&root.join(RETAINED))?.as_ref() != Some(&tag) {
            return Err("Выберите пустую папку или папку, созданную установщиком x2zapret.".into());
        }
        let mut tx = Transaction::new(root)?;
        if reinstall {
            tx.change(root.join(RETAINED), Some(&tag), None)?;
        }
        let mut own = Receipt {
            product: PRODUCT.into(),
            version: env!("CARGO_PKG_VERSION").into(),
            files: BTreeMap::new(),
        };
        for (i, &(name, bytes, hash)) in files.iter().enumerate() {
            for dir in directories(root, name)? {
                if inspect(&dir)?.is_none() {
                    fs::create_dir(&dir).map_err(error)?;
                    tx.created.push(dir);
                }
            }
            let previous = prior.as_ref().and_then(|(old, _)| old.files.get(name));
            tx.change(root.join(name), previous, Some((bytes, hash)))?;
            own.files.insert(name.into(), hash.into());
            progress(((i + 1) * 94 / files.len()) as u32);
        }
        let bytes = serde_json::to_vec(&own).map_err(|e| e.to_string())?;
        let hash = format!("{:x}", Sha256::digest(&bytes));
        tx.change(
            root.join(RECEIPT),
            prior.as_ref().map(|(_, h)| h),
            Some((&bytes, &hash)),
        )?;
        progress(96);
        integrate()?;
        tx.committed = true;
        progress(100);
        Ok(())
    })();
    if fresh && result.is_err() {
        let _ = fs::remove_dir(root);
    }
    result
}

fn with_setup<T>(f: impl FnOnce(&[Entry<'_>]) -> Outcome<T>) -> Outcome<T> {
    if PAYLOAD.is_empty() {
        return Err("Соберите установщик с файлами приложения.".into());
    }
    let setup = fs::read(std::env::current_exe().map_err(error)?).map_err(error)?;
    let digest = format!("{:x}", Sha256::digest(&setup));
    let mut files = PAYLOAD.to_vec();
    files.push((SETUP, &setup, &digest));
    f(&files)
}

pub fn install(
    root: &Path,
    progress: impl Fn(u32),
    integrate: impl FnOnce() -> Outcome<()>,
) -> Outcome<()> {
    with_setup(|files| deploy(root, files, progress, integrate))
}

fn uninstall(
    root: &Path,
    files: &[Entry<'_>],
    unregister: impl FnOnce() -> Outcome<()>,
) -> Outcome<()> {
    safe_root(root)?;
    let (own, hash) = receipt(root)?.ok_or("В папке не найдена установка x2zapret.")?;
    // Only the matching installer may remove this version. Never trust a
    // mutable receipt to claim files outside the executable's embedded table.
    if files
        .iter()
        .any(|(name, _, expected)| own.files.get(*name).map(String::as_str) != Some(*expected))
    {
        return Err("Для удаления запустите X2Setup.exe из папки установленной версии.".into());
    }
    let mut tx = Transaction::new(root)?;
    let mut dirs = BTreeSet::new();
    for &(name, _, _) in files {
        dirs.extend(directories(root, name)?);
        tx.change(root.join(name), own.files.get(name), None)?;
    }
    tx.change(root.join(RECEIPT), Some(&hash), None)?;
    unregister()?;
    tx.committed = true;
    drop(tx);
    for dir in dirs.into_iter().rev() {
        let _ = fs::remove_dir(dir);
    }
    finish_removal(root);
    Ok(())
}

pub fn remove(root: &Path, unregister: impl FnOnce() -> Outcome<()>) -> Outcome<()> {
    with_setup(|files| uninstall(root, files, unregister))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "X2 проверка {}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn digest(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }
    fn package(hash: &str) -> [Entry<'_>; 3] {
        [
            (CLIENT, b"client", hash),
            ("resources/branding/image.png", b"client", hash),
            (SETUP, b"client", hash),
        ]
    }

    #[test]
    fn install_repair_preserve_and_uninstall() {
        let target = Fixture::new();
        let root = target.0.join("app");
        let sum = digest(b"client");
        let files = package(&sum);
        let last = Cell::new(0);
        deploy(
            &root,
            &files,
            |pct| assert!(last.replace(pct) <= pct),
            || Ok(()),
        )
        .unwrap();
        assert_eq!(last.get(), 100);
        assert!(installed(&root));
        fs::remove_file(root.join(CLIENT)).unwrap();
        let personal = root.join("resources/report.txt");
        fs::write(&personal, b"report").unwrap();
        deploy(&root, &files, |_| {}, || Ok(())).unwrap();
        assert_eq!(fs::read(root.join(CLIENT)).unwrap(), b"client");
        let edited = root.join(files[1].0);
        fs::write(&edited, b"custom").unwrap();
        assert!(deploy(&root, &files, |_| {}, || Ok(())).is_err());
        uninstall(&root, &files, || Ok(())).unwrap();
        assert_eq!(fs::read(personal).unwrap(), b"report");
        assert_eq!(fs::read(edited).unwrap(), b"custom");
        assert!(!root.join(CLIENT).exists() && !root.join(SETUP).exists());
        assert!(!installed(&root));
    }

    #[test]
    fn update_and_rollback_preserve_the_previous_version() {
        let target = Fixture::new();
        let root = target.0.join("app");
        let sum = digest(b"client");
        let files = package(&sum);
        let update_hash = digest(b"update");
        let mut next = files;
        next[0] = (CLIENT, b"update", &update_hash);
        assert!(deploy(&root, &files, |_| {}, || Err("integration".into())).is_err());
        assert!(!root.exists());
        deploy(&root, &files, |_| {}, || Ok(())).unwrap();
        let receipt = fs::read(root.join(RECEIPT)).unwrap();
        assert!(deploy(&root, &next, |_| {}, || Err("integration".into())).is_err());
        assert_eq!(fs::read(root.join(CLIENT)).unwrap(), b"client");
        assert_eq!(fs::read(root.join(RECEIPT)).unwrap(), receipt);
        deploy(&root, &next, |_| {}, || Ok(())).unwrap();
        assert_eq!(fs::read(root.join(CLIENT)).unwrap(), b"update");
        assert!(uninstall(&root, &files, || Ok(())).is_err());
        uninstall(&root, &next, || Ok(())).unwrap();
        assert!(!root.exists());
    }

    #[test]
    fn failing_unregister_rolls_back_removal_and_nested_install() {
        let target = Fixture::new();
        let root = target.0.join("Programs/x2zapret");
        let sum = digest(b"client");
        let files = package(&sum);
        deploy(&root, &files, |_| {}, || Ok(())).unwrap();
        let record = fs::read(root.join(RECEIPT)).unwrap();
        let err = uninstall(&root, &files, || {
            assert!(!root.join(CLIENT).exists());
            Err("unregister".into())
        });
        assert_eq!(err.unwrap_err(), "unregister");
        assert_eq!(fs::read(root.join(RECEIPT)).unwrap(), record);
        assert!(installed(&root));
        for (name, data, _) in files {
            assert_eq!(fs::read(root.join(name)).unwrap(), data);
        }
        uninstall(&root, &files, || Ok(())).unwrap();
        assert!(!root.exists());
    }

    #[test]
    fn unknown_targets_corrupt_payload_and_traversal_are_rejected() {
        let target = Fixture::new();
        let root = target.0.join("app");
        let sum = digest(b"client");
        let files = package(&sum);
        fs::write(target.0.join("owner"), b"keep").unwrap();
        assert!(deploy(&target.0, &files, |_| {}, || Ok(())).is_err());
        assert!(uninstall(&target.0, &files, || Ok(())).is_err());
        for path in [
            "../owner",
            "/root",
            "..\\owner",
            "vendor//bin",
            "bad:stream",
            "CON.txt",
            "x.",
        ] {
            let unsafe_payload = [files[0], (path, b"client", &sum)];
            assert!(deploy(&root, &unsafe_payload, |_| {}, || Ok(())).is_err());
            assert!(!root.exists());
        }
        let broken = [files[0], (SETUP, b"wrong", &sum)];
        assert!(deploy(&root, &broken, |_| {}, || Ok(())).is_err());
        assert!(!root.exists());
        assert_eq!(fs::read(target.0.join("owner")).unwrap(), b"keep");
        assert!(safe_root(Path::new("relative/app")).is_err());
        assert!(safe_root(target.0.ancestors().last().unwrap()).is_err());
        assert!(safe_root(&target.0.join("../other")).is_err());
        assert!(overlaps_data(
            &target.0.join("X2ZAPRET/Rust/reports"),
            &target.0
        ));
        assert!(!overlaps_data(&target.0.join("X2Zapret/Rust2"), &target.0));
    }

    #[test]
    fn uninstall_and_reinstall_preserve_reports_and_rollback_the_marker() {
        let target = Fixture::new();
        let root = target.0.join("app");
        let sum = digest(b"client");
        let files = package(&sum);
        deploy(&root, &files, |_| {}, || Ok(())).unwrap();
        let personal = root.join("resources/private.txt");
        fs::write(&personal, b"report").unwrap();
        uninstall(&root, &files, || Ok(())).unwrap();
        assert!(!installed(&root));
        assert_eq!(fs::read(root.join(RETAINED)).unwrap(), retained_tag(&root));
        assert_eq!(
            deploy(&root, &files, |_| {}, || Err("rollback".into())).unwrap_err(),
            "rollback"
        );
        assert_eq!(fs::read(root.join(RETAINED)).unwrap(), retained_tag(&root));
        assert_eq!(fs::read(&personal).unwrap(), b"report");
        assert!(!root.join(CLIENT).exists());
        deploy(&root, &files, |_| {}, || Ok(())).unwrap();
        assert!(!root.join(RETAINED).exists());
        assert_eq!(fs::read(&personal).unwrap(), b"report");
        fs::remove_file(personal).unwrap();
        uninstall(&root, &files, || Ok(())).unwrap();
        assert!(!root.exists());
    }

    #[test]
    fn reinstall_never_replaces_foreign_or_edited_files_in_retained_folder() {
        let target = Fixture::new();
        let root = target.0.join("app");
        let sum = digest(b"client");
        let files = package(&sum);
        deploy(&root, &files, |_| {}, || Ok(())).unwrap();
        let edited = root.join(files[1].0);
        fs::write(&edited, b"custom").unwrap();
        uninstall(&root, &files, || Ok(())).unwrap();
        for bytes in [b"custom" as &[u8], b"client"] {
            fs::write(&edited, bytes).unwrap();
            assert!(deploy(&root, &files, |_| {}, || panic!("collision")).is_err());
            assert_eq!(fs::read(&edited).unwrap(), bytes);
            assert!(!root.join(CLIENT).exists());
            assert_eq!(fs::read(root.join(RETAINED)).unwrap(), retained_tag(&root));
        }
        fs::remove_file(&edited).unwrap();
        fs::write(root.join(RETAINED), b"foreign").unwrap();
        assert!(deploy(&root, &files, |_| {}, || panic!("foreign tag")).is_err());
        assert_eq!(fs::read(root.join(RETAINED)).unwrap(), b"foreign");
    }

    #[test]
    fn interrupted_install_and_invalid_receipt_are_not_overwritten() {
        let target = Fixture::new();
        let root = target.0.join("app");
        let sum = digest(b"client");
        let files = package(&sum);
        deploy(&root, &files, |_| {}, || Ok(())).unwrap();
        let transaction = root.join(".x2air-transaction");
        fs::create_dir(&transaction).unwrap();
        fs::write(transaction.join("0"), b"previous").unwrap();
        assert!(deploy(&root, &files, |_| {}, || Ok(())).is_err());
        assert!(uninstall(&root, &files, || Ok(())).is_err());
        assert_eq!(fs::read(transaction.join("0")).unwrap(), b"previous");
        fs::remove_file(transaction.join("0")).unwrap();
        fs::remove_dir(transaction).unwrap();
        let (mut original, _) = receipt(&root).unwrap().unwrap();
        original.files.insert("../owner".to_string(), sum.clone());
        fs::write(root.join(RECEIPT), serde_json::to_vec(&original).unwrap()).unwrap();
        assert!(deploy(&root, &files, |_| {}, || Ok(())).is_err());
        assert!(uninstall(&root, &files, || Ok(())).is_err());
        assert_eq!(fs::read(root.join(CLIENT)).unwrap(), b"client");
    }

    #[cfg(windows)]
    #[test]
    fn locked_files_prevent_unregistering_the_client() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
        let target = Fixture::new();
        let root = target.0.join("app");
        let sum = digest(b"client");
        let files = package(&sum);
        deploy(&root, &files, |_| {}, || Ok(())).unwrap();
        let lock = File::options()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(root.join(SETUP))
            .unwrap();
        assert!(
            uninstall(&root, &files, || panic!(
                "locked file must prevent unregister"
            ))
            .is_err()
        );
        assert!(installed(&root));
        assert_eq!(fs::read(root.join(CLIENT)).unwrap(), b"client");
        drop(lock);
        uninstall(&root, &files, || Ok(())).unwrap();
        assert!(!root.exists());
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_redirect_updates_or_deletion() {
        let target = Fixture::new();
        let root = target.0.join("app");
        let sum = digest(b"client");
        let files = package(&sum);
        deploy(&root, &files, |_| {}, || Ok(())).unwrap();
        let outside = target.0.join("outside");
        fs::rename(root.join("resources"), &outside).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("resources")).unwrap();
        assert!(deploy(&root, &files, |_| {}, || Ok(())).is_err());
        assert!(uninstall(&root, &files, || Ok(())).is_err());
        assert_eq!(
            fs::read(outside.join("branding/image.png")).unwrap(),
            b"client"
        );
        assert!(root.join(CLIENT).exists());
    }

    #[test]
    fn package_entry_points_fail_closed_without_embedded_data() {
        let target = Fixture::new();
        let root = target.0.join("app");
        assert!(verified_client(&root).is_err());
        if size() == 0 {
            assert!(install(&root, |_| {}, || Ok(())).is_err());
            assert!(remove(&root, || Ok(())).is_err());
            assert!(!root.exists());
        } else {
            install(&root, |_| {}, || Ok(())).unwrap();
            assert!(installed(&root));
            let exe = verified_client(&root).unwrap();
            fs::write(&exe, b"changed").unwrap();
            assert!(verified_client(&root).is_err());
            fs::remove_file(&exe).unwrap();
            remove(&root, || Ok(())).unwrap();
            assert!(!root.exists());
        }
    }
}
