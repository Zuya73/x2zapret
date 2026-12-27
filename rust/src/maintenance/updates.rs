use super::{Context, Report, ResultOf, VERSION, backup, cancelled, clock, files, transport};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

const FEED: &str = "/repos/Zuya73/x2zapret/releases?per_page=100";
const MAX_ZIP: u64 = 512 * 1024 * 1024;
const MAX_FEED: u64 = 16 * 1024 * 1024;

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Preferences {
    channel: u8,
    deferred_until: Option<String>,
}

impl Preferences {
    fn load(path: &Path) -> ResultOf<Self> {
        let Some(bytes) = files::read(path)? else {
            return Ok(Self::default());
        };
        let prefs: Self = serde_json::from_str(files::text(&bytes)?)
            .map_err(|_| "Параметры обновлений повреждены.")?;
        if prefs.channel > 1
            || prefs
                .deferred_until
                .as_deref()
                .is_some_and(|x| clock::parse(x).is_none())
        {
            return Err("Неизвестный канал или срок отсрочки.".into());
        }
        Ok(prefs)
    }
    fn deferred(&self) -> bool {
        self.deferred_until
            .as_deref()
            .and_then(clock::parse)
            .is_some_and(|s| s > clock::now())
    }
    fn status(&self, auto: bool) -> String {
        let pause = if self.deferred() {
            format!(
                "До {} (UTC)",
                self.deferred_until.as_deref().unwrap_or_default()
            )
        } else {
            "Нет".into()
        };
        format!(
            "x2zapret Rust {VERSION}\nКанал: {}\nАвтопроверка: {}\nОтсрочка: {pause}\n\nЗагружаются только переносимые ZIP Rust. Обновление не заменяет работающую программу.",
            if self.channel == 0 {
                "стабильный"
            } else {
                "бета и стабильный"
            },
            if auto {
                "включена"
            } else {
                "выключена"
            }
        )
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Debug, Clone, Copy)]
struct Version([u32; 3], u8, u32);
fn number(text: &str) -> Option<u32> {
    if text.is_empty()
        || (text.len() > 1 && text.starts_with('0'))
        || !text.bytes().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    text.parse().ok()
}
fn version(text: &str) -> Option<Version> {
    let (main, suffix) = text.split_once('-').unwrap_or((text, ""));
    let mut parts = main.split('.');
    let digits = [
        number(parts.next()?)?,
        number(parts.next()?)?,
        number(parts.next()?)?,
    ];
    if parts.next().is_some() || text.ends_with('-') {
        return None;
    }
    let (kind, seq) = suffix.split_once('.').unwrap_or((suffix, "0"));
    let rank = match kind {
        "" if suffix.is_empty() => 3,
        "rc" => 2,
        "beta" => 1,
        "preview" => 0,
        _ => return None,
    };
    Some(Version(digits, rank, number(seq)?))
}

#[derive(Debug)]
struct Package {
    version: String,
    name: String,
    path: String,
    size: u64,
    digest: String,
    notes: String,
    preview: bool,
}

fn select(
    feed: &[u8],
    current: &str,
    action: &str,
    requested: &str,
    beta: bool,
) -> ResultOf<Option<Package>> {
    let releases: Vec<Value> =
        serde_json::from_slice(feed).map_err(|_| "Некорректный список выпусков GitHub.")?;
    let installed = version(current).ok_or("Не распознана текущая версия Rust.")?;
    let mut choices = vec![];
    for release in &releases {
        if release["draft"] != false {
            continue;
        }
        let Some(is_preview) = release["prerelease"].as_bool() else {
            continue;
        };
        let Some(text) = release["tag_name"]
            .as_str()
            .and_then(|s| s.strip_prefix("rust-v"))
        else {
            continue;
        };
        let Some(candidate) = version(text) else {
            continue;
        };
        let preview = is_preview || candidate.1 < 3;
        if preview && !beta {
            continue;
        }
        if !requested.is_empty() && requested != text {
            continue;
        }
        let eligible = match action {
            "rollback" => candidate < installed && !preview,
            "repair" => candidate == installed,
            "check" | "scheduled" | "download" => candidate > installed,
            _ => false,
        };
        if eligible {
            choices.push((candidate, release, text, preview));
        }
    }
    let Some((_, release, text, preview)) = choices.into_iter().max_by_key(|x| x.0) else {
        return Ok(None);
    };
    let name = format!("x2zapret-rust-{text}-win-x64.zip");
    let path = format!("/Zuya73/x2zapret/releases/download/rust-v{text}/{name}");
    let assets = release["assets"]
        .as_array()
        .ok_or("Нет списка файлов выпуска.")?;
    let mut matching = assets.iter().filter(|a| a["name"] == name);
    let asset = matching
        .next()
        .ok_or_else(|| format!("В выпуске отсутствует {name}."))?;
    if matching.next().is_some()
        || asset["browser_download_url"] != format!("https://github.com{path}")
    {
        return Err("Адрес или имя ZIP не соответствует выпуску Rust.".into());
    }
    let size = asset["size"]
        .as_u64()
        .filter(|n| (4096..=MAX_ZIP).contains(n))
        .ok_or("Размер ZIP не прошёл проверку.")?;
    let digest = asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("GitHub не предоставил SHA-256 архива.")?;
    let notes = release["body"]
        .as_str()
        .unwrap_or("")
        .trim()
        .chars()
        .filter(|&c| {
            matches!(c, '\n' | '\r' | '\t')
                || (!c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        })
        .take(4000)
        .collect();
    Ok(Some(Package {
        version: text.into(),
        name,
        path,
        size,
        digest: digest.to_ascii_uppercase(),
        notes,
        preview,
    }))
}

fn verify(ctx: &Context, file: &Path, pkg: &Package) -> ResultOf<bool> {
    files::check(file)?;
    if !file.try_exists().map_err(files::error)? {
        return Ok(false);
    }
    let mut stream = fs::File::open(file).map_err(files::error)?;
    if stream.metadata().map_err(files::error)?.len() != pkg.size {
        return Ok(false);
    }
    let mut header = [0; 4];
    stream.read_exact(&mut header).map_err(files::error)?;
    if &header != b"PK\x03\x04" {
        return Ok(false);
    }
    let mut digest = Sha256::new();
    digest.update(header);
    let mut buf = vec![0; 65536];
    loop {
        cancelled(ctx)?;
        let n = stream.read(&mut buf).map_err(files::error)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    Ok(format!("{:X}", digest.finalize()) == pkg.digest)
}

fn download(ctx: &Context, pkg: &Package) -> Report {
    let dir = ctx.data.join("updates/rust").join(&pkg.digest);
    let archive = dir.join(&pkg.name);
    if !verify(ctx, &archive, pkg)? {
        let (mut output, tmp) = files::temporary(&dir)?;
        let mut received = 0u64;
        let began = std::time::Instant::now();
        let mut last = 0;
        super::stage("Подключаемся к GitHub…");
        transport::get(ctx, false, &pkg.path, pkg.size, |bytes| {
            output.write_all(bytes).map_err(files::error)?;
            received += bytes.len() as u64;
            let ms = began.elapsed().as_millis();
            if ms - last >= 150 || received == pkg.size {
                last = ms;
                let mib = received as f64 / 1048576.0;
                super::stage(format!(
                    "Загрузка ZIP · {}% · {mib:.1} из {:.1} МиБ · {:.1} МиБ/с",
                    received * 100 / pkg.size,
                    pkg.size as f64 / 1048576.0,
                    mib * 1000.0 / ms.max(1) as f64
                ));
            }
            Ok(())
        })?;
        output.sync_all().map_err(files::error)?;
        drop(output);
        super::stage("Проверяем SHA-256 архива…");
        if !verify(ctx, &tmp.0, pkg)? {
            return Err("Проверка ZIP не пройдена. Повторите загрузку.".into());
        }
        files::check(&archive)?;
        fs::rename(&tmp.0, &archive).map_err(files::error)?;
    }
    cancelled(ctx)?;
    super::stage("Сохраняем резервную копию…");
    let copy = backup::before_update(ctx)?;
    let mut result = format!(
        "Rust {} · ZIP и SHA-256 проверены\n{}\nРезервная копия: {copy}",
        pkg.version,
        archive.display()
    );
    #[cfg(windows)]
    {
        super::stage("Распаковываем в отдельную папку…");
        let temp = dir.join(format!(".stage-{}", files::nonce()));
        fs::create_dir(&temp).map_err(files::error)?;
        let prepared = dir.join(format!("portable-{}", files::nonce()));
        let extracted = super::unpack::extract(ctx, &archive, &pkg.digest, &temp)
            .and_then(|_| cancelled(ctx))
            .and_then(|_| fs::rename(&temp, &prepared).map_err(files::error));
        if let Err(error) = extracted {
            let _ = fs::remove_dir_all(&temp);
            return Err(format!("{error}\nТекущая версия не изменена.\n{result}"));
        }
        result.push_str(&format!(
            "\n\nЗакройте текущую программу и запустите новую копию:\n{}",
            prepared.join("x2zapret-rust.exe").display()
        ));
    }
    #[cfg(not(windows))]
    result.push_str("\nРаспаковка доступна только в Windows.");
    Ok(result)
}

pub fn run(action: &str, input: &str, ctx: &Context) -> Report {
    let path = ctx.data.join("update-preferences.json");
    let mut prefs = Preferences::load(&path)?;
    let mut settings = backup::settings(ctx)?;
    let auto = settings["autoUpdate"].as_bool().unwrap_or(false);
    match action {
        "status" => return Ok(prefs.status(auto)),
        "stable" | "beta" | "pause" | "resume" => {
            match action {
                "pause" => prefs.deferred_until = Some(clock::format(clock::now() + 86400)),
                "resume" => prefs.deferred_until = None,
                "beta" => prefs.channel = 1,
                _ => prefs.channel = 0,
            }
            files::write(&path, files::json(&prefs)?.as_bytes(), true)?;
            return Ok(prefs.status(auto));
        }
        "toggle" => {
            settings["autoUpdate"] = Value::Bool(!auto);
            files::write(
                &ctx.data.join("settings.json"),
                files::json(&settings)?.as_bytes(),
                true,
            )?;
            return Ok(prefs.status(!auto));
        }
        "scheduled" if !auto || prefs.deferred() => return Ok(String::new()),
        _ => (),
    }
    let requested = input.strip_prefix("rust-v").unwrap_or(input);
    if !requested.is_empty() && version(requested).is_none() {
        return Err("Введите версию Rust, например 0.4.1, или очистите поле.".into());
    }
    super::stage("Проверяем выпуски Rust…");
    let mut feed = vec![];
    transport::get(ctx, true, FEED, MAX_FEED, |part| {
        feed.extend_from_slice(part);
        Ok(())
    })?;
    let Some(pkg) = select(&feed, VERSION, action, requested, prefs.channel == 1)? else {
        return Ok(match action {
            "scheduled" => String::new(),
            "rollback" => "Нет подходящей предыдущей стабильной версии Rust.".into(),
            "repair" => "Выпуск установленной версии Rust не найден в выбранном канале.".into(),
            _ => "Среди последних 100 выпусков подходящего обновления Rust нет.".into(),
        });
    };
    if matches!(action, "check" | "scheduled") {
        return Ok(format!(
            "Доступна версия Rust {}{} · {:.1} МиБ\n\n{}\n\nSHA-256: {}",
            pkg.version,
            if pkg.preview {
                " (тестовая)"
            } else {
                ""
            },
            pkg.size as f64 / 1048576.0,
            if pkg.notes.is_empty() {
                "Описание отсутствует."
            } else {
                &pkg.notes
            },
            pkg.digest
        ));
    }
    download(ctx, &pkg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn release(ver: &str) -> Value {
        let tag = format!("rust-v{ver}");
        let name = format!("x2zapret-rust-{ver}-win-x64.zip");
        json!({"tag_name":tag,"prerelease":ver.contains('-'),"draft":false,"body":"Изменения","assets":[{"name":name,
            "browser_download_url":format!("https://github.com/Zuya73/x2zapret/releases/download/{tag}/{name}"),
            "digest":format!("sha256:{}","a".repeat(64)),"size":8192}]})
    }
    #[test]
    fn release_channels() {
        let mut old = release("99.0.0");
        old["tag_name"] = json!("desktop-v99.0.0");
        let mut draft = release("6.0.0");
        draft["draft"] = json!(true);
        let feed = serde_json::to_vec(&vec![
            old,
            draft,
            release("1.2.3"),
            release("1.2.2"),
            release("1.2.1"),
            release("1.2.9"),
            release("1.2.10"),
            release("2.0.0-beta.3"),
        ])
        .unwrap();
        for (action, beta, want) in [
            ("check", false, "1.2.10"),
            ("check", true, "2.0.0-beta.3"),
            ("repair", false, "1.2.3"),
            ("rollback", true, "1.2.2"),
        ] {
            assert_eq!(
                select(&feed, "1.2.3", action, "", beta)
                    .unwrap()
                    .unwrap()
                    .version,
                want
            );
        }
        assert!(
            select(&feed, "1.2.3", "rollback", "1.2.9", false)
                .unwrap()
                .is_none()
        );
        assert!(
            select(&feed, "1.2.3", "download", "1.2.2", false)
                .unwrap()
                .is_none()
        );
    }
    #[test]
    fn require_exact_asset_and_digest() {
        for (key, value) in [
            ("name", json!("x2zapret-Setup-2.0.0-x64.exe")),
            ("digest", json!("sha256:123")),
            ("size", json!(0)),
            (
                "browser_download_url",
                json!(
                    "https://github.com/other/fork/releases/download/rust-v2.0.0/x2zapret-rust-2.0.0-win-x64.zip"
                ),
            ),
        ] {
            let mut r = release("2.0.0");
            r["assets"][0][key] = value;
            assert!(
                select(
                    &serde_json::to_vec(&[r]).unwrap(),
                    "1.0.0",
                    "download",
                    "",
                    false
                )
                .is_err()
            );
        }
    }
}

#[cfg(test)]
#[test]
fn cache_is_checked_before_use() {
    let ctx = super::tests::temp();
    let file = ctx.data.join("cache.zip");
    let mut data = vec![0u8; 8192];
    data[..4].copy_from_slice(b"PK\x03\x04");
    fs::write(&file, &data).unwrap();
    let pkg = Package {
        name: "test.zip".into(),
        path: String::new(),
        version: "2.0.0".into(),
        notes: String::new(),
        preview: false,
        size: 8192,
        digest: format!("{:X}", Sha256::digest(&data)),
    };
    assert!(verify(&ctx, &file, &pkg).unwrap());
    data[4000] = 1;
    fs::write(&file, &data).unwrap();
    assert!(!verify(&ctx, &file, &pkg).unwrap());
    fs::write(&file, &data[..4096]).unwrap();
    assert!(!verify(&ctx, &file, &pkg).unwrap());
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}
