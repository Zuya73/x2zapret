use super::{Context, Report, check, io, stamp};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};

const LIMIT: usize = 100_000;
const DISPLAY: usize = 1000;
const PREFIX: &str = ".x2-quarantine-";

#[derive(Clone, Debug)]
struct Candidate {
    path: PathBuf,
    bytes: u64,
    modified: SystemTime,
    hash: Option<[u8; 32]>,
}
#[derive(Default)]
struct Review {
    root: PathBuf,
    listed: Vec<Candidate>,
    held: Vec<Option<(Candidate, PathBuf)>>,
}
static REVIEWS: LazyLock<Mutex<HashMap<(PathBuf, String), Review>>> =
    LazyLock::new(Default::default);

fn link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Reject reparse points, offline files and placeholders requiring recall.
        meta.file_attributes() & (0x400 | 0x1000 | 0x40000 | 0x400000) != 0
    }
    #[cfg(not(windows))]
    {
        meta.file_type().is_symlink()
    }
}
fn safe_file(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 6 != 0 {
            return false;
        }
    }
    meta.is_file() && !link(meta) && !meta.permissions().readonly()
}
pub(super) fn verified_path(path: &Path) -> Result<(), String> {
    if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("Укажите полный локальный путь без переходов в родительский каталог.".into());
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_))) ||
            path.components().any(|c| matches!(c,Component::Normal(p) if p.to_string_lossy().contains(':') || p.to_string_lossy().ends_with(['.',' ']))) {
                return Err("Допускается только обычный локальный путь.".into())
            }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetDriveTypeW(root: *const u16) -> u32;
        }
        use std::os::windows::ffi::OsStrExt;
        let drive: Vec<u16> = path
            .components()
            .take(2)
            .collect::<PathBuf>()
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        // SAFETY: drive points to a NUL-terminated wide local path.
        if !matches!(unsafe { GetDriveTypeW(drive.as_ptr()) }, 2 | 3) {
            return Err("Выберите локальный или съёмный диск.".into());
        }
    }
    for p in path.ancestors() {
        if link(&fs::symlink_metadata(p).map_err(io)?) {
            return Err("Ссылки, точки подключения и облачные файлы пропускаются.".into());
        }
    }
    Ok(())
}
pub(super) fn folder(path: &Path, modify: bool) -> Result<(), String> {
    verified_path(path)?;
    if !path.is_dir() {
        return Err("Нужна существующая папка.".into());
    }
    if modify {
        if path.components().any(|c| {
            c.as_os_str()
                .to_string_lossy()
                .to_ascii_lowercase()
                .starts_with(PREFIX)
        }) {
            return Err("Нельзя сканировать содержимое карантина повторно.".into());
        }
        if path.parent().is_none() {
            return Err("Выберите папку, а не корень диска.".into());
        }
        #[cfg(windows)]
        {
            let lower = |p: &Path| -> Result<PathBuf, String> {
                Ok(PathBuf::from(
                    fs::canonicalize(p)
                        .map_err(io)?
                        .to_string_lossy()
                        .to_lowercase(),
                ))
            };
            let root = lower(path)?;
            for name in [
                "SystemRoot",
                "ProgramFiles",
                "ProgramFiles(x86)",
                "ProgramData",
            ] {
                if let Some(value) = std::env::var_os(name) {
                    let reserved = lower(Path::new(&value))?;
                    if root.starts_with(&reserved) || reserved.starts_with(&root) {
                        return Err("Выберите папку вне системных каталогов.".into());
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) fn bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} Б"),
        1024..=1048575 => format!("{:.1} КиБ", n as f64 / 1024.0),
        1048576..=1073741823 => format!("{:.1} МиБ", n as f64 / 1048576.0),
        _ => format!("{:.2} ГиБ", n as f64 / 1073741824.0),
    }
}
fn validate(entry: &Candidate) -> Result<(), String> {
    verified_path(&entry.path)?;
    let m = fs::symlink_metadata(&entry.path).map_err(io)?;
    if !safe_file(&m) || m.len() != entry.bytes || m.modified().map_err(io)? != entry.modified {
        return Err("Состояние файла изменилось. Повторите проверку.".into());
    }
    Ok(())
}
fn fingerprint(entry: &Candidate, ctx: &Context) -> Result<([u8; 32], File), String> {
    validate(entry)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    let mut input = options.open(&entry.path).map_err(io)?;
    let mut sha = Sha256::new();
    let mut buffer = [0; 65536];
    loop {
        check(ctx)?;
        let n = input.read(&mut buffer).map_err(io)?;
        if n == 0 {
            break;
        }
        sha.update(&buffer[..n]);
    }
    validate(entry)?;
    let result = sha.finalize().into();
    if entry.hash.is_some_and(|known| known != result) {
        return Err("Содержимое файла изменилось после проверки.".into());
    }
    Ok((result, input))
}

fn scan(id: &str, action: &str, root: &Path, review: &mut Review, ctx: &Context) -> Report {
    review.listed.clear();
    let space = id == "space";
    folder(root, !space)?;
    let mut pending = vec![root.to_path_buf()];
    let mut largest = BinaryHeap::new();
    let mut sizes: BTreeMap<PathBuf, u64> = BTreeMap::new();
    let mut list = Vec::new();
    let mut visited = 0;
    let mut skipped = 0;
    let mut total = 0u64;
    let cutoff = SystemTime::now() - Duration::from_secs(7 * 86400);
    'scan: while let Some(dir) = pending.pop() {
        check(ctx)?;
        if verified_path(&dir).is_err() {
            skipped += 1;
            continue;
        }
        let entries = match fs::read_dir(&dir) {
            Ok(iter) => iter,
            Err(e) if dir == root => return Err(io(e)),
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        for item in entries {
            check(ctx)?;
            if visited >= LIMIT {
                break 'scan;
            }
            visited += 1;
            let Ok(item) = item else {
                skipped += 1;
                continue;
            };
            let path = item.path();
            let Ok(meta) = item.metadata() else {
                skipped += 1;
                continue;
            };
            if link(&meta)
                || item
                    .file_name()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .starts_with(PREFIX)
            {
                skipped += 1;
                continue;
            }
            if meta.is_dir() {
                pending.push(path);
                continue;
            }
            if !meta.is_file() || (!space && !safe_file(&meta)) {
                skipped += 1;
                continue;
            }
            let length = meta.len();
            if space {
                total = total.saturating_add(length);
                if action == "largest" {
                    // Reverse keeps the smallest retained file on top.
                    largest.push(std::cmp::Reverse((length, path)));
                    if largest.len() > 100 {
                        largest.pop();
                    }
                    continue;
                }
                let group = dir
                    .strip_prefix(root)
                    .ok()
                    .and_then(|d| d.components().next())
                    .map(|c| root.join(c))
                    .unwrap_or_else(|| root.to_path_buf());
                let size = sizes.entry(group).or_default();
                *size = size.saturating_add(length);
                continue;
            }
            let Ok(modified) = meta.modified() else {
                skipped += 1;
                continue;
            };
            if (id == "cleanup" && modified >= cutoff)
                || (id == "duplicates" && length < if action == "large" { 1 << 20 } else { 1 })
            {
                continue;
            }
            total = total.saturating_add(length);
            list.push(Candidate {
                path,
                bytes: length,
                modified,
                hash: None,
            });
        }
    }
    let mut output = format!(
        "{}\nОбъектов: {visited} · пропущено: {skipped}{}",
        root.display(),
        if visited >= LIMIT {
            " · достигнут предел, результат частичный"
        } else {
            ""
        }
    );
    if space {
        let mut rows: Vec<_> = if action == "largest" {
            largest
                .into_iter()
                .map(|std::cmp::Reverse((length, path))| (path, length))
                .collect()
        } else {
            sizes.into_iter().collect()
        };
        rows.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        output.push_str(&format!("\nОбщий размер файлов: {}\n", bytes(total)));
        for (path, n) in rows.iter().take(100) {
            output.push_str(&format!(
                "\n{}  ·  {}",
                bytes(*n),
                if path == root {
                    "Файлы в корне папки".to_owned()
                } else {
                    path.display().to_string()
                }
            ))
        }
        return Ok(output);
    }
    list.sort_by_key(|f| std::cmp::Reverse(f.bytes));
    if id == "duplicates" {
        let mut copies = Vec::new();
        let mut missed = 0;
        for group in list
            .chunk_by(|a, b| a.bytes == b.bytes)
            .filter(|g| g.len() > 1)
        {
            let mut hashes: BTreeMap<[u8; 32], Vec<Candidate>> = BTreeMap::new();
            for entry in group {
                check(ctx)?;
                if let Ok((digest, _)) = fingerprint(entry, ctx) {
                    hashes.entry(digest).or_default().push(Candidate {
                        hash: Some(digest),
                        ..entry.clone()
                    });
                } else {
                    missed += 1
                }
            }
            copies.extend(
                hashes
                    .into_values()
                    .filter(|items| items.len() > 1)
                    .flatten(),
            );
        }
        check(ctx)?;
        output.push_str(&format!("\nСравнение SHA-256 · не прочитано: {missed}"));
        list = copies;
    }
    output.push_str(&format!(
        "\nФайлов: {}. Указывайте номера строк, например 2,5.",
        list.len()
    ));
    if list.len() > DISPLAY {
        output.push_str(
            "\nПоказаны только первые 1000 файлов. Для полного результата выберите папку поменьше.",
        );
    }
    list.truncate(DISPLAY);
    if id == "duplicates"
        && list.len() > 1
        && list[list.len() - 1].hash != list[list.len() - 2].hash
    {
        list.pop();
    }
    let mut group = 0;
    let mut last = None;
    for (i, f) in list.iter().enumerate() {
        if last != f.hash {
            group += 1;
            last = f.hash;
            output.push_str(&format!("\n\nГруппа {group}"))
        }
        output.push_str(&format!(
            "\n{}  ·  {}  ·  {}",
            i + 1,
            bytes(f.bytes),
            f.path.display()
        ));
    }
    review.root = root.to_owned();
    review.listed = list;
    Ok(output)
}

fn numbers(text: &str) -> Result<BTreeSet<usize>, String> {
    let set = text
        .split(',')
        .map(|s| {
            s.trim()
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .ok_or_else(|| "Нужны номера строк через запятую.".to_string())
        })
        .collect::<Result<BTreeSet<_>, _>>()?;
    if set.len() > 100 {
        return Err("За один раз выберите не более 100 файлов.".into());
    }
    Ok(set)
}
pub(super) fn move_new(src: &Path, dest: &Path) -> Result<(), String> {
    if dest.try_exists().map_err(io)? {
        return Err("В папке назначения уже есть такой файл.".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn MoveFileW(a: *const u16, b: *const u16) -> i32;
        }
        let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        let (a, b) = (wide(src), wide(dest));
        // SAFETY: both paths are NUL-terminated and remain allocated. MoveFileW never replaces a destination.
        if unsafe { MoveFileW(a.as_ptr(), b.as_ptr()) } == 0 {
            return Err(io(std::io::Error::last_os_error()));
        }
    }
    #[cfg(not(windows))]
    {
        fs::hard_link(src, dest).map_err(io)?;
        fs::remove_file(src).map_err(io)?;
    }
    Ok(())
}

fn quarantine(review: &mut Review, input: &str, ctx: &Context) -> Report {
    let selected = numbers(input)?;
    if selected.iter().any(|n| *n >= review.listed.len()) {
        return Err("Номер отсутствует в последнем результате поиска.".into());
    }
    folder(&review.root, true)?;
    let mut keep = HashMap::new();
    for (i, file) in review.listed.iter().enumerate() {
        if let Some(hash) = file.hash
            && !selected.contains(&i)
        {
            keep.insert(hash, i);
        }
    }
    if selected.iter().any(|&i| {
        review.listed[i]
            .hash
            .is_some_and(|h| !keep.contains_key(&h))
    }) {
        return Err("Оставьте хотя бы один экземпляр каждой группы.".into());
    }
    let dest = review
        .root
        .join(format!("{PREFIX}{}-{}", std::process::id(), stamp()));
    fs::create_dir(&dest).map_err(io)?;
    let mut map = File::create_new(dest.join("restore.jsonl")).map_err(io)?;
    let mut output = format!(
        "Карантин: {}\nКарта возврата: restore.jsonl. Место на диске не освобождено.",
        dest.display()
    );
    let mut failed = false;
    for i in selected {
        if ctx.cancelled() {
            review.listed.clear();
            return Err(format!("{output}\nОстановлено. Проверьте карантин сеанса."));
        }
        let mut item = review.listed[i].clone();
        let result = (|| -> Result<(), String> {
            let _retained = if let Some(hash) = item.hash {
                Some(fingerprint(&review.listed[keep[&hash]], ctx)?.1)
            } else {
                None
            };
            item.hash = Some(fingerprint(&item, ctx)?.0);
            let name = format!("{i}.x2hold");
            let path = dest.join(&name);
            let line = serde_json::to_string(&(&name, &item.path)).map_err(|e| e.to_string())?;
            writeln!(map, "{line}").map_err(io)?;
            map.sync_data().map_err(io)?;
            verified_path(&dest)?;
            validate(&item)?;
            check(ctx)?;
            move_new(&item.path, &path)?;
            review.held.push(Some((item, path)));
            Ok(())
        })();
        let status = match result {
            Ok(()) => format!("перенесён · номер для возврата {}", review.held.len()),
            Err(error) => {
                failed = true;
                error
            }
        };
        output.push_str(&format!("\nСтрока {} · {status}", i + 1));
    }
    review.listed.clear();
    if failed { Err(output) } else { Ok(output) }
}

fn restore(review: &mut Review, input: &str, ctx: &Context) -> Report {
    let selected = numbers(input)?;
    // Catch known conflicts before moving any file. The actual move still
    // checks the destination again in case it changed during verification.
    let mut destinations = BTreeSet::new();
    let mut plan = Vec::new();
    for i in selected {
        check(ctx)?;
        let (original, stored) = review
            .held
            .get(i)
            .and_then(Option::as_ref)
            .ok_or("Выберите номер из карантина текущего сеанса.")?;
        folder(original.path.parent().ok_or("Нет исходной папки.")?, true)?;
        if !destinations.insert(&original.path) {
            return Err(format!(
                "Выбраны несколько версий файла {}. Выберите одну.",
                original.path.display()
            ));
        }
        if original.path.try_exists().map_err(io)? {
            return Err(format!(
                "Номер {} · путь уже занят · {}",
                i + 1,
                original.path.display()
            ));
        }
        let held = Candidate {
            path: stored.clone(),
            ..original.clone()
        };
        validate(&held)?;
        plan.push((i, held, original.path.clone()));
    }
    let mut output = String::new();
    for (i, held, target) in plan {
        let result = (|| -> Result<(), String> {
            check(ctx)?;
            fingerprint(&held, ctx)?;
            folder(target.parent().ok_or("Нет исходной папки.")?, true)?;
            check(ctx)?;
            move_new(&held.path, &target)
        })();
        if let Err(error) = result {
            if output.is_empty() && ctx.cancelled() {
                return Err(error);
            }
            return Err(format!(
                "{output}Не удалось вернуть №{} · {} · {error}",
                i + 1,
                target.display()
            ));
        }
        output.push_str(&format!("Возвращено: {}\n", target.display()));
        review.held[i] = None;
    }
    Ok(output)
}
pub(super) fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    let mut sessions = REVIEWS
        .lock()
        .map_err(|_| "Нужно заново запустить приложение.")?;
    let review = sessions.entry((ctx.data.clone(), id.into())).or_default();
    match action {
        "held" => {
            let mut rows = vec!["Карантин текущего сеанса".to_owned()];
            for (i, item) in review.held.iter().enumerate() {
                if let Some((f, path)) = item {
                    rows.push(format!(
                        "{} · {} → {}",
                        i + 1,
                        f.path.display(),
                        path.display()
                    ))
                }
            }
            if rows.len() == 1 {
                rows.push("Пусто.".to_owned())
            }
            Ok(rows.join("\n"))
        }
        "move" => quarantine(review, input, ctx),
        "restore" => restore(review, input, ctx),
        _ => {
            let root = if id == "cleanup" {
                PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("Нет папки LocalAppData.")?)
                    .join(if action == "shader" {
                        "D3DSCache"
                    } else {
                        "Temp"
                    })
            } else {
                PathBuf::from(input.trim_matches('"'))
            };
            scan(id, action, &root, review, ctx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static COUNTER: AtomicUsize = AtomicUsize::new(0);
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> (Temp, Context, Review) {
        let dir = std::env::temp_dir().join(format!(
            "x2-files-{}-{}-{}",
            std::process::id(),
            stamp(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let ctx = Context {
            data: dir.clone(),
            bundle: dir.clone(),
            cancel: Default::default(),
            confirmed: true,
        };
        for (name, data) in [("alpha", "abcd"), ("beta", "abcd"), ("gamma", "xyz0")] {
            fs::write(dir.join(name), data).unwrap();
        }
        let mut review = Review::default();
        scan("duplicates", "scan", &dir, &mut review, &ctx).unwrap();
        (Temp(dir), ctx, review)
    }
    #[test]
    fn matches_only_same_content_and_retains_a_copy() {
        let (_dir, ctx, mut review) = fixture();
        assert_eq!(review.listed.len(), 2);
        assert!(review.listed.iter().all(|x| !x.path.ends_with("gamma")));
        assert!(quarantine(&mut review, "1,2", &ctx).is_err());
        assert!(review.listed.iter().all(|item| item.path.exists()));
        let original = review.listed[0].path.clone();
        quarantine(&mut review, "1", &ctx).unwrap();
        assert!(!original.exists());
        fs::write(&original, "other").unwrap();
        assert!(restore(&mut review, "1", &ctx).is_err());
        assert_eq!(fs::read_to_string(&original).unwrap(), "other");
        fs::remove_file(&original).unwrap();
        restore(&mut review, "1", &ctx).unwrap();
        assert_eq!(fs::read_to_string(original).unwrap(), "abcd");
        assert!(restore(&mut review, "1", &ctx).is_err())
    }
    #[test]
    fn quarantine_reports_the_restore_number_instead_of_reusing_the_scan_index() {
        let (_dir, ctx, mut review) = fixture();
        let selected = review.listed[1].path.clone();
        let report = quarantine(&mut review, "2", &ctx).unwrap();
        assert!(
            report.contains("Строка 2 · перенесён · номер для возврата 1"),
            "{report}"
        );
        restore(&mut review, "1", &ctx).unwrap();
        assert_eq!(fs::read(selected).unwrap(), b"abcd");
    }

    fn held_pair() -> (Temp, Context, Review) {
        let (dir, ctx, mut review) = fixture();
        fs::write(dir.0.join("third"), b"abcd").unwrap();
        scan("duplicates", "scan", &dir.0, &mut review, &ctx).unwrap();
        quarantine(&mut review, "1,2", &ctx).unwrap();
        (dir, ctx, review)
    }

    #[test]
    fn occupied_second_destination_does_not_partially_restore_the_batch() {
        let (_dir, ctx, mut review) = held_pair();
        let first = review.held[0].as_ref().unwrap().0.path.clone();
        let second = review.held[1].as_ref().unwrap().0.path.clone();
        fs::write(&second, b"keep").unwrap();
        let error = restore(&mut review, "1,2", &ctx).unwrap_err();
        assert!(!first.exists(), "{error}");
        assert_eq!(fs::read(&second).unwrap(), b"keep");
        assert!(review.held.iter().all(Option::is_some));
        fs::remove_file(&second).unwrap();
        restore(&mut review, "1,2", &ctx).unwrap();
        assert_eq!(fs::read(first).unwrap(), b"abcd");
        assert_eq!(fs::read(second).unwrap(), b"abcd");
    }

    #[test]
    fn rechecks_the_retained_copy_even_when_timestamp_is_unchanged() {
        let (_dir, ctx, mut review) = fixture();
        let original = review.listed[0].path.clone();
        let retained = &review.listed[1];
        fs::write(&retained.path, "edit").unwrap();
        File::options()
            .write(true)
            .open(&retained.path)
            .unwrap()
            .set_modified(retained.modified)
            .unwrap();
        assert!(
            quarantine(&mut review, "1", &ctx)
                .unwrap_err()
                .contains("изменилось")
        );
        assert!(review.held.is_empty() && original.exists());
    }
    #[test]
    fn changed_quarantine_is_never_restored() {
        let (_dir, ctx, mut review) = fixture();
        quarantine(&mut review, "1", &ctx).unwrap();
        let (original, path) = review.held[0].clone().unwrap();
        fs::write(&path, "xxxx").unwrap();
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(original.modified)
            .unwrap();
        assert!(restore(&mut review, "1", &ctx).is_err());
        assert!(path.exists() && !original.path.exists());
    }

    #[test]
    fn late_fingerprint_failure_reports_the_file_already_restored() {
        let (_dir, ctx, mut review) = held_pair();
        let first = review.held[0].as_ref().unwrap().0.path.clone();
        let (second, stored) = review.held[1].clone().unwrap();
        fs::write(&stored, b"xxxx").unwrap();
        File::options()
            .write(true)
            .open(&stored)
            .unwrap()
            .set_modified(second.modified)
            .unwrap();
        let error = restore(&mut review, "1,2", &ctx).unwrap_err();
        assert!(error.contains(&format!("Возвращено: {}", first.display())));
        assert!(error.contains("Не удалось вернуть №2"));
        assert_eq!(fs::read(first).unwrap(), b"abcd");
        assert!(review.held[0].is_none() && review.held[1].is_some());
        assert!(stored.exists() && !second.path.exists());
    }
    #[test]
    fn old_temporary_files_only_and_cancel_before_scan() {
        let (dir, ctx, mut review) = fixture();
        let path = dir.0.join("old");
        let file = File::create_new(&path).unwrap();
        file.set_modified(SystemTime::now() - Duration::from_secs(8 * 86400))
            .unwrap();
        drop(file);
        scan("cleanup", "temp", &dir.0, &mut review, &ctx).unwrap();
        assert_eq!(review.listed.len(), 1);
        assert_eq!(review.listed[0].path, path);
        ctx.cancel.store(true, Ordering::Relaxed);
        assert!(scan("cleanup", "temp", &dir.0, &mut review, &ctx).is_err());
        assert!(review.listed.is_empty())
    }
    #[test]
    fn size_totals_do_not_follow_links_or_count_quarantine() {
        let (dir, ctx, mut review) = fixture();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir.0, dir.0.join("loop")).unwrap();
        quarantine(&mut review, "1", &ctx).unwrap();
        let summary = scan("space", "space", &dir.0, &mut review, &ctx).unwrap();
        assert!(summary.contains("размер файлов: 8 Б"));
        assert!(!summary.contains(PREFIX));
        assert!(verified_path(&dir.0.join("../outside")).is_err());
    }
    #[test]
    fn largest_keeps_only_top_100_and_protects_quarantine() {
        let (dir, ctx, mut review) = fixture();
        for n in 1..=125 {
            fs::write(dir.0.join(format!("file-{n}.dat")), vec![0; n]).unwrap();
        }
        let text = scan("space", "largest", &dir.0, &mut review, &ctx).unwrap();
        assert_eq!(text.matches(".dat").count(), 100);
        assert!(text.contains("file-125.dat") && !text.contains("file-25.dat"));
        let held = dir.0.join(format!("{PREFIX}tmp"));
        fs::create_dir(&held).unwrap();
        assert!(scan("duplicates", "scan", &held, &mut review, &ctx).is_err());
    }
    #[test]
    fn invalid_indices_fail_before_move() {
        for value in ["", "0", "1,-2", "1,,2", "1.5"] {
            assert!(numbers(value).is_err())
        }
        assert_eq!(
            numbers("3,1,1").unwrap().into_iter().collect::<Vec<_>>(),
            [0, 2]
        );
    }
}
