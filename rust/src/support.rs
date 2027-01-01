//! Validation and non-destructive editing of the legacy client's managed network data.
use crate::api::{Action, Context, Report};
#[cfg(any(windows, test))]
use crate::settings;
#[cfg(any(windows, test))]
const BEGIN: &str = "# BEGIN Z-ZAPRET";
#[cfg(any(windows, test))]
const END: &str = "# END Z-ZAPRET";
#[cfg(any(windows, test))]
const HOSTS_LIMIT: usize = 4 * 1024 * 1024;
pub fn actions(_: &str) -> Vec<Action> {
    vec![
        ("ipset", "Обновить IPSet", true),
        ("preview", "Посмотреть hosts", false),
        ("merge", "Применить hosts", true),
        ("remove", "Убрать записи hosts", true),
        ("timestamps", "Включить метки TCP", true),
        ("cache", "Очистить кэш Discord", true),
    ]
}
pub fn hint(_: &str) -> &'static str {
    "Сначала просмотрите адреса Flowseal. Изменяется только блок программы в hosts. Исходный файл сохраняется в hosts-backups. Для очистки временных файлов закройте Discord."
}
#[cfg(any(windows, test))]
fn ipset(input: &str) -> Report {
    let mut unique = std::collections::BTreeSet::new();
    for line in input.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if line.starts_with('#') || unique.len() >= 200_000 {
            return Err("Некорректный IPSet".into());
        }
        settings::validate_list_content(2, line)?;
        unique.insert(line);
    }
    if unique.len() < 100 {
        return Err("Слишком короткий IPSet".into());
    }
    Ok(unique.into_iter().collect::<Vec<_>>().join("\n") + "\n")
}
#[cfg(any(windows, test))]
fn records(text: &str) -> Report {
    if !(10..=256000).contains(&text.len()) || !text.is_ascii() {
        return Err("Проверьте размер и кодировку hosts".into());
    }
    let mut valid = vec![];
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut cols = line.split_ascii_whitespace();
        let address = cols
            .next()
            .unwrap()
            .parse::<std::net::IpAddr>()
            .map_err(|_| "Неверный IP в hosts")?;
        if address.is_loopback() || address.is_unspecified() || address.is_multicast() {
            return Err("Недопустимый IP в hosts".into());
        }
        let domains: Vec<_> = cols.collect();
        if domains.is_empty() {
            return Err("Нет домена".into());
        }
        for d in domains {
            if d.starts_with('^')
                || d.contains(['#', '\0'])
                || d.parse::<std::net::IpAddr>().is_ok()
            {
                return Err("Неверное имя сайта".into());
            }
            settings::validate_list_content(0, d)?;
        }
        valid.push(line)
    }
    if valid.is_empty() {
        return Err("Пустой список hosts".into());
    }
    // The preview is validated again on apply. Expand LF only for the file.
    Ok(valid.join("\n"))
}
#[cfg(any(windows, test))]
fn merge(old: &[u8], replacement: Option<&str>) -> Result<Vec<u8>, String> {
    if old.len() > HOSTS_LIMIT || old.contains(&0) {
        return Err(
            "Неподдерживаемая кодировка или размер hosts. Файл сохранён без изменений.".into(),
        );
    }
    let mut out = Vec::new();
    let mut inside = false;
    let bytes = if let Some(rest) = old.strip_prefix(b"\xef\xbb\xbf") {
        out.extend_from_slice(b"\xef\xbb\xbf");
        rest
    } else {
        old
    };
    let preamble_len = out.len();
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        let trimmed = line.trim_ascii();
        if trimmed == BEGIN.as_bytes() && !inside {
            inside = true
        } else if trimmed == END.as_bytes() && inside {
            inside = false
        } else if matches!(trimmed,t if t==BEGIN.as_bytes()||t==END.as_bytes()) {
            return Err("Повреждён блок hosts".into());
        } else if !inside {
            out.extend_from_slice(line)
        }
    }
    if inside {
        return Err("Не найдена граница блока hosts".into());
    }
    if let Some(record) = replacement {
        let text = records(record)?.replace('\n', "\r\n");
        if out.len() > preamble_len && !out.ends_with(b"\n") {
            out.extend_from_slice(b"\r\n")
        }
        out.extend_from_slice(format!("{BEGIN}\r\n{text}\r\n{END}\r\n").as_bytes());
        // The remove operation must still be able to read the entire file.
        if out.len() > HOSTS_LIMIT {
            return Err("После добавления записей hosts превысит 4 МиБ. Файл не изменён.".into());
        }
    }
    Ok(out)
}
pub fn run(_: &str, key: &str, _input: &str, ctx: &Context) -> Report {
    let (_, _, write) = actions("")
        .into_iter()
        .find(|r| r.0 == key)
        .ok_or("Недоступная операция")?;
    if write && !ctx.confirmed {
        return Err("Нужно подтверждение".into());
    }
    if ctx.cancelled() {
        return Err("Отменено".into());
    }
    #[cfg(windows)]
    {
        platform::execute(key, ctx)
    }
    #[cfg(not(windows))]
    {
        Err("Требуется Windows".into())
    }
}
#[cfg(windows)]
mod platform {
    use super::*;
    use crate::{maintenance::files, settings::err};
    use std::{
        fs,
        io::{Read, Seek, Write},
        os::windows::{fs::OpenOptionsExt, process::CommandExt},
        path::PathBuf,
        process::Command,
        sync::Mutex,
    };
    static PREVIEW: Mutex<Option<String>> = Mutex::new(None);
    fn system() -> Result<PathBuf, String> {
        Ok(
            PathBuf::from(std::env::var_os("SystemRoot").ok_or("Нет папки Windows")?)
                .join("System32"),
        )
    }
    fn tool(name: &str) -> Result<Command, String> {
        let mut cmd = Command::new(system()?.join(name));
        cmd.creation_flags(0x08000000);
        Ok(cmd)
    }
    fn fetch(ctx: &Context, file: &str) -> Report {
        let url = format!(
            "https://raw.githubusercontent.com/Flowseal/zapret-discord-youtube/main/.service/{file}"
        );
        let out = tool("curl.exe")?
            .args([
                "-q",
                "--silent",
                "--fail",
                "--proto",
                "=https",
                "--max-filesize",
                "8388608",
                "--max-time",
                "20",
                &url,
            ])
            .output()
            .map_err(err)?;
        if ctx.cancelled() || !out.status.success() || out.stdout.len() > 8 * 1024 * 1024 {
            return Err("Не удалось получить данные Flowseal. Изменения не применены.".into());
        }
        String::from_utf8(out.stdout).map_err(err)
    }
    fn hosts(ctx: &Context, block: Option<&str>) -> Report {
        let path = system()?.join("drivers/etc/hosts");
        files::check(&path)?;
        let mut file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(1)
            .open(&path)
            .map_err(err)?;
        let mut old = vec![];
        (&mut file)
            .take(HOSTS_LIMIT as u64 + 1)
            .read_to_end(&mut old)
            .map_err(err)?;
        let next = merge(&old, block)?;
        if old == next {
            return Ok("Записи hosts уже актуальны.".into());
        }
        let copy = ctx
            .data
            .join("hosts-backups")
            .join(format!("{}.hosts", files::nonce()));
        files::write(&copy, &old, false)?;
        if ctx.cancelled() {
            return Err("Отменено".into());
        }
        let mut commit = |data: &[u8]| -> std::io::Result<()> {
            file.rewind()?;
            file.write_all(data)?;
            file.set_len(data.len() as u64)?;
            file.sync_all()
        };
        if let Err(e) = commit(&next) {
            let result = if commit(&old).is_ok() {
                "Исходный файл восстановлен"
            } else {
                "Не удалось восстановить исходный файл"
            };
            return Err(format!("{e} · {result}. Копия {}", copy.display()));
        }
        Ok(format!("Готово. Исходный файл · {}", copy.display()))
    }
    pub(super) fn execute(key: &str, ctx: &Context) -> Report {
        match key {
            "preview" => {
                let mut slot = PREVIEW.lock().map_err(|_| "Ошибка чтения")?;
                *slot = None;
                let list = records(&fetch(ctx, "hosts")?)?;
                *slot = Some(list.clone());
                Ok(list)
            }
            "merge" => {
                let data = PREVIEW
                    .lock()
                    .map_err(|_| "Ошибка чтения")?
                    .take()
                    .ok_or("Сначала просмотрите адреса hosts")?;
                hosts(ctx, Some(&data))
            }
            "remove" => hosts(ctx, None),
            "ipset" => {
                let text = ipset(&fetch(ctx, "ipset-service.txt")?)?;
                let path = ctx.data.join("lists/ipset-all.txt.backup");
                if let Some(prev) = files::read(&path)? {
                    files::write(&ctx.data.join("lists/ipset.previous.txt"), &prev, true)?
                }
                if ctx.cancelled() {
                    return Err("Отменено".into());
                }
                files::write(&path, text.as_bytes(), true)?;
                Ok(format!(
                    "IPSet обновлён · {} записей. Переподключитесь для применения.",
                    text.lines().count()
                ))
            }
            "timestamps" => {
                let out = tool("netsh.exe")?
                    .args(["interface", "tcp", "set", "global", "timestamps=enabled"])
                    .output()
                    .map_err(err)?;
                if out.status.success() {
                    Ok("Метки TCP включены. Перезапустите подключение.".into())
                } else {
                    Err("Настройка TCP не применена. Проверьте права администратора.".into())
                }
            }
            "cache" => {
                let out = tool("tasklist.exe")?
                    .args(["/FO", "CSV", "/NH"])
                    .output()
                    .map_err(err)?;
                if !out.status.success() || out.stdout.is_empty() {
                    return Err("Не удалось проверить процессы Discord.".into());
                }
                let tasks = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                if tasks.lines().any(|s| s.starts_with("\"discord")) {
                    return Err("Сначала закройте Discord, включая значок в трее.".into());
                }
                let appdata = PathBuf::from(
                    std::env::var_os("APPDATA").ok_or("Папка приложения недоступна")?,
                );
                let mut n = 0;
                for edition in [
                    "discord",
                    "discordptb",
                    "discordcanary",
                    "discorddevelopment",
                ] {
                    for name in ["Cache", "Code Cache", "GPUCache"] {
                        let dir = appdata.join(edition).join(name);
                        if !dir.exists() {
                            continue;
                        }
                        files::check(&dir)?;
                        if ctx.cancelled() {
                            return Err(format!("Остановлено. Очищено папок · {n}"));
                        }
                        fs::remove_dir_all(dir).map_err(err)?;
                        n += 1
                    }
                }
                Ok(format!("Очищено папок кэша Discord · {n}"))
            }
            _ => Err("Неизвестная операция".into()),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hosts_roundtrip() {
        let input = b"\xef\xbb\xbf# \x88\r\n127.0.0.1 localhost\r\n";
        let v = merge(input, Some("192.0.2.1 example.org")).unwrap();
        assert_eq!(merge(&v, None).unwrap(), input);
        assert_eq!(merge(&v, Some("192.0.2.1 example.org")).unwrap(), v);
        for m in [BEGIN, END, &format!("{BEGIN}\n{BEGIN}\n{END}")] {
            assert!(merge(m.as_bytes(), None).is_err())
        }
        for bad in [
            "127.0.0.1 example.org",
            "1.2.3.4 localhost",
            "bad-ip example.com",
            "1.2.3.4 a.com\ninvalid",
        ] {
            assert!(merge(input, Some(bad)).is_err())
        }
    }
    #[test]
    fn hosts_never_creates_a_file_too_large_to_remove_its_block() {
        let record = Some("192.0.2.1 example.org");
        let block_len = merge(b"", record).unwrap().len();
        let mut old = vec![b'#'; HOSTS_LIMIT - block_len - 2];
        old.extend_from_slice(b"\r\n");
        let at_limit = merge(&old, record).unwrap();
        assert!(merge(&at_limit, None).unwrap() == old);
        assert!(merge(&at_limit, record).unwrap() == at_limit);
        old.push(b'#');
        assert!(merge(&old, record).is_err());
    }

    #[test]
    fn hosts_preview_still_fits_validation_after_normalizing_line_endings() {
        let line = "192.0.2.1 example.org\n";
        let input = line.repeat(256_000 / line.len());
        let preview = records(&input).unwrap();
        let applied = merge(b"", Some(&preview)).unwrap();
        let expected = input.replace('\n', "\r\n");
        assert!(expected.len() > 256_000);
        assert!(applied == format!("{BEGIN}\r\n{expected}{END}\r\n").as_bytes());
    }

    #[test]
    fn hosts_roundtrip_preserves_a_bom_only_file() {
        let bom = b"\xef\xbb\xbf";
        let with_block = merge(bom, Some("192.0.2.1 example.org")).unwrap();
        assert_eq!(merge(&with_block, None).unwrap(), bom);
    }

    #[test]
    fn ipset_rejects_empty_or_invalid_and_deduplicates() {
        let text = (1..=100)
            .map(|i| format!("192.0.2.{i}/32\n"))
            .collect::<String>();
        assert_eq!(
            ipset(&format!("{text}{text}")).unwrap().lines().count(),
            100
        );
        assert!(ipset(&format!("{text}192.0.2.1/33")).is_err());
        assert!(ipset("192.0.2.1").is_err());
    }
}
