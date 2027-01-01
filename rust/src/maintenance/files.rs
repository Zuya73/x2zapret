use super::{Report, ResultOf};
#[cfg(not(windows))]
use std::fs::hard_link as publish_new;
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

pub const LIMIT: u64 = 16 * 1024 * 1024;
static NEXT: AtomicU64 = AtomicU64::new(0);

pub fn nonce() -> String {
    format!(
        "{:x}-{:x}-{:x}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

pub fn error(e: std::io::Error) -> String {
    format!("Ошибка доступа к файлу: {e}")
}

pub fn check(path: &Path) -> ResultOf<()> {
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("Переход между каталогами запрещён.".into());
    }
    for p in path.ancestors() {
        match fs::symlink_metadata(p) {
            Ok(m) => {
                #[cfg(windows)]
                let linked = {
                    use std::os::windows::fs::MetadataExt;
                    m.file_attributes() & 0x400 != 0
                };
                #[cfg(not(windows))]
                let linked = m.is_symlink();
                if linked {
                    return Err("Нельзя использовать ссылки или точки повторной обработки.".into());
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(error(e)),
        }
    }
    Ok(())
}

pub fn read(path: &Path) -> ResultOf<Option<Vec<u8>>> {
    check(path)?;
    let mut bytes = Vec::new();
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(error(e)),
    };
    if !f.metadata().map_err(error)?.is_file() {
        return Err("Ожидался обычный файл.".into());
    }
    f.take(LIMIT + 1).read_to_end(&mut bytes).map_err(error)?;
    if bytes.len() as u64 > LIMIT {
        return Err("Файл больше 16 МиБ.".into());
    }
    Ok(Some(bytes))
}

pub fn text(bytes: &[u8]) -> ResultOf<&str> {
    std::str::from_utf8(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes))
        .map_err(|_| "Ожидался текст UTF-8.".to_string())
}

pub fn create_dir(path: &Path) -> ResultOf<()> {
    check(path)?;
    fs::create_dir_all(path).map_err(error)?;
    check(path)
}

pub struct Temporary(pub PathBuf);
impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

pub fn temporary(dir: &Path) -> ResultOf<(File, Temporary)> {
    create_dir(dir)?;
    let name = dir.join(format!(".x2-{}.tmp", nonce()));
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&name)
        .map_err(error)?;
    Ok((file, Temporary(name)))
}

// The staged export and destination share a directory. MoveFileW also
// works on FAT/exFAT and never replaces an existing destination.
#[cfg(windows)]
pub(crate) fn publish_new(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileW;
    if [source, destination]
        .iter()
        .any(|p| p.as_os_str().as_encoded_bytes().contains(&0))
    {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    let (from, to) = (wide(source), wide(destination));
    // SAFETY: both NUL-terminated buffers stay alive for the entire call.
    if unsafe { MoveFileW(from.as_ptr(), to.as_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub fn write(path: &Path, content: &[u8], replace: bool) -> ResultOf<()> {
    if content.len() as u64 > LIMIT {
        return Err("Копия больше 16 МиБ.".into());
    }
    check(path)?;
    let (mut output, tmp) = temporary(path.parent().ok_or("Не задана папка.")?)?;
    output
        .write_all(content)
        .and_then(|_| output.sync_all())
        .map_err(error)?;
    drop(output);
    check(path)?;
    if replace {
        fs::rename(&tmp.0, path).map_err(error)
    } else {
        // Atomic create without clobbering a file created after selection.
        publish_new(&tmp.0, path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "Файл уже есть. Выберите новое имя.".into()
            } else {
                error(e)
            }
        })
    }
}

#[cfg(all(test, windows))]
#[test]
fn publish_new_moves_the_staged_file_without_overwriting_another_export() {
    let dir = std::env::temp_dir().join(format!("x2-export-{}", nonce()));
    fs::create_dir(&dir).unwrap();
    let source = dir.join(".stage.tmp");
    let destination = dir.join("Копия настроек.json");
    fs::write(&source, b"first").unwrap();
    publish_new(&source, &destination).unwrap();
    assert!(!source.exists());
    fs::write(&source, b"second").unwrap();
    assert_eq!(
        publish_new(&source, &destination).unwrap_err().kind(),
        std::io::ErrorKind::AlreadyExists
    );
    assert_eq!(fs::read(&source).unwrap(), b"second");
    assert_eq!(fs::read(&destination).unwrap(), b"first");
    fs::remove_dir_all(dir).unwrap();
}

pub fn external(input: &str, data: &Path, bundle: &Path) -> ResultOf<PathBuf> {
    let p = PathBuf::from(input.trim().trim_matches('"'));
    if !p.is_absolute()
        || !p
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("json"))
        || !p.parent().is_some_and(Path::is_dir)
        || p.components()
            .any(|c| matches!(c,Component::Normal(n) if n.to_string_lossy().contains(':')))
    {
        return Err("Укажите полный путь к файлу .json в существующей папке.".into());
    }
    #[cfg(windows)]
    if !matches!(p.components().next(),Some(Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
    {
        return Err("Выберите локальный диск.".into());
    }
    check(&p)?;
    let parent = fs::canonicalize(p.parent().unwrap()).map_err(error)?;
    for managed in [data, bundle] {
        if managed.try_exists().map_err(error)? {
            let root = fs::canonicalize(managed).map_err(error)?;
            if parent.ancestors().any(|a| {
                a.to_string_lossy()
                    .eq_ignore_ascii_case(&root.to_string_lossy())
            }) {
                return Err("Выберите папку вне программы и её данных.".into());
            }
        }
    }
    Ok(p)
}

pub fn json<T: serde::Serialize>(data: &T) -> Report {
    json_with_limit(data, LIMIT)
}

// Imported files may fit the read limit only without indentation. During
// restore, the four user lists share the same 16 MiB budget with settings.
pub fn json_with_limit<T: serde::Serialize>(data: &T, available: u64) -> Report {
    let error = |e| format!("Ошибка записи JSON: {e}");
    let pretty = serde_json::to_string_pretty(data).map_err(error)?;
    if pretty.len() as u64 <= available {
        return Ok(pretty);
    }
    drop(pretty);
    let compact = serde_json::to_string(data).map_err(error)?;
    if compact.len() as u64 > available {
        return Err("Объём данных превышает 16 МиБ. Изменения не сохранены.".into());
    }
    Ok(compact)
}
