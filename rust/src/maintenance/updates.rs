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
const MAX_PACKAGE: u64 = 512 * 1024 * 1024;
const MAX_FEED: u64 = 16 * 1024 * 1024;

#[derive(Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Preferences {
    #[serde(alias = "Channel", deserialize_with = "channel")]
    channel: u8,
    #[serde(alias = "DeferredUntil")]
    deferred_until: Option<String>,
    #[serde(flatten)]
    extra: serde_json::Map<String, Value>,
}

fn channel<'de, D: serde::Deserializer<'de>>(input: D) -> Result<u8, D::Error> {
    match Value::deserialize(input)? {
        Value::Number(v) if matches!(v.as_u64(), Some(0 | 1)) => Ok(v.as_u64().unwrap() as u8),
        Value::String(v) if v == "0" || v.eq_ignore_ascii_case("stable") => Ok(0),
        Value::String(v) if v == "1" || v.eq_ignore_ascii_case("beta") => Ok(1),
        _ => Err(serde::de::Error::custom("Неизвестный канал.")),
    }
}

impl Preferences {
    fn load(path: &Path) -> ResultOf<Self> {
        let Some(bytes) = files::read(path)? else {
            return Ok(Self::default());
        };
        let prefs =
            serde_json::from_slice::<Self>(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                .ok();
        if let Some(prefs) = prefs.filter(|v| {
            v.deferred_until
                .as_deref()
                .is_none_or(|x| clock::parse(x).is_some())
        }) {
            return Ok(prefs);
        }
        Err("Параметры обновлений повреждены. Выберите канал заново, чтобы сохранить прежний файл и сбросить параметры.".into())
    }
    fn active_pause(&self) -> Option<u64> {
        self.deferred_until
            .as_deref()
            .and_then(clock::parse)
            .filter(|&s| s > clock::now())
    }
    fn status(&self, auto: bool) -> String {
        let pause = if let Some(until) = self.active_pause() {
            format!("До {} (UTC)", clock::format(until))
        } else {
            "Нет".into()
        };
        format!(
            "x2zapret Rust {VERSION}\nКанал: {}\nАвтопроверка: {}\nОтсрочка: {pause}\n\nУстановщик скачивается без запуска. ZIP распаковывается в отдельную папку. Для предварительных выпусков выберите бета-канал.",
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
struct Version([u32; 3], u8, Option<u32>);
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
    // A bare prerelease sorts before its first numbered build, even .0.
    let (kind, seq) = match suffix.split_once('.') {
        Some((kind, seq)) => (kind, Some(number(seq)?)),
        None => (suffix, None),
    };
    let rank = match kind {
        "" if suffix.is_empty() => 3,
        "rc" => 2,
        "beta" => 1,
        "preview" => 0,
        _ => return None,
    };
    Some(Version(digits, rank, seq))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Format {
    Zip,
    Setup,
}

impl Format {
    fn name(self, version: &str) -> String {
        match self {
            Self::Zip => format!("x2zapret-rust-{version}-win-x64.zip"),
            Self::Setup => format!("x2zapret-Setup-{version}-x64.exe"),
        }
    }

    fn header(self, bytes: &[u8; 4]) -> bool {
        match self {
            Self::Zip => bytes == b"PK\x03\x04",
            Self::Setup => bytes.starts_with(b"MZ"),
        }
    }
}

#[derive(Debug)]
struct Package {
    format: Format,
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
            "repair" => text == current,
            "installer" => candidate > installed || text == current,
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
    let format = if action == "installer" {
        Format::Setup
    } else {
        Format::Zip
    };
    let name = format.name(text);
    let path = format!("/Zuya73/x2zapret/releases/download/rust-v{text}/{name}");
    let assets = release["assets"]
        .as_array()
        .ok_or("Нет списка файлов выпуска.")?;
    let mut matching = assets.iter().filter(|a| a["name"] == name);
    let Some(asset) = matching.next() else {
        if format == Format::Setup && assets.iter().any(|a| a["name"] == Format::Zip.name(text)) {
            return Err(format!(
                "Для версии {text} доступен только переносимый ZIP. Для новой версии нажмите «Скачать ZIP», для текущей — «Восстановить версию»."
            ));
        }
        return Err(format!("В выпуске отсутствует {name}."));
    };
    if matching.next().is_some()
        || asset["browser_download_url"] != format!("https://github.com{path}")
    {
        return Err("Адрес или имя файла не соответствует выпуску Rust.".into());
    }
    let size = asset["size"]
        .as_u64()
        .filter(|n| (4096..=MAX_PACKAGE).contains(n))
        .ok_or("Размер файла не прошёл проверку.")?;
    let digest = asset["digest"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .filter(|s| s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()))
        .ok_or("GitHub не предоставил SHA-256 файла.")?;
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
        format,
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
    if !pkg.format.header(&header) {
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

// Do not publish a staging directory with an empty executable or a foreign layout.
// SHA-256 is checked separately against the published asset before extraction.
#[cfg(any(test, windows))]
pub(super) fn validate_extracted(target: &Path) -> ResultOf<()> {
    for name in ["x2zapret-rust.exe", "vendor/zapret/bin/winws2.exe"] {
        let path = target.join(name);
        files::check(&path)?;
        let mut file = fs::File::open(&path).map_err(files::error)?;
        let metadata = file.metadata().map_err(files::error)?;
        let mut signature = [0u8; 2];
        if !metadata.is_file()
            || metadata.len() < 4096
            || file.read_exact(&mut signature).is_err()
            || &signature != b"MZ"
        {
            return Err(format!("Отсутствует или повреждён файл {name}."));
        }
    }
    let bytes = files::read(&target.join("resources/catalogs/strategies.json"))?
        .ok_or("В архиве отсутствует каталог профилей.")?;
    let profiles: Vec<Value> =
        serde_json::from_str(files::text(&bytes)?).map_err(|_| "Повреждён каталог профилей.")?;
    if !profiles.iter().any(|entry| entry["id"] == "general") {
        return Err("В архиве отсутствует основной профиль.".into());
    }
    crate::settings::check_seed_lists(target)
}

fn download(ctx: &Context, pkg: &Package) -> Report {
    let dir = match pkg.format {
        Format::Zip => ctx.data.join("updates/rust").join(&pkg.digest),
        Format::Setup => super::setup_downloads(&ctx.data),
    };
    let path = dir.join(&pkg.name);
    if !verify(ctx, &path, pkg)? {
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
                    "Загрузка · {}% · {mib:.1} из {:.1} МиБ · {:.1} МиБ/с",
                    received * 100 / pkg.size,
                    pkg.size as f64 / 1048576.0,
                    mib * 1000.0 / ms.max(1) as f64
                ));
            }
            Ok(())
        })?;
        output.sync_all().map_err(files::error)?;
        drop(output);
        super::stage("Проверяем SHA-256 файла…");
        if !verify(ctx, &tmp.0, pkg)? {
            return Err("Проверка файла не пройдена. Повторите загрузку.".into());
        }
        files::check(&path)?;
        fs::rename(&tmp.0, &path).map_err(files::error)?;
    }
    cancelled(ctx)?;
    super::stage("Сохраняем резервную копию…");
    let copy = backup::before_update(ctx)?;
    if pkg.format == Format::Setup {
        return Ok(format!(
            "Установщик x2zapret {} · SHA-256 проверен\n{}\nРезервная копия: {copy}\n\nЗавершите работу x2zapret через меню значка рядом с часами и откройте скачанный EXE вручную.",
            pkg.version,
            path.display()
        ));
    }
    let mut result = format!(
        "Rust {} · ZIP и SHA-256 проверены\n{}\nРезервная копия: {copy}",
        pkg.version,
        path.display()
    );
    #[cfg(windows)]
    {
        super::stage("Распаковываем в отдельную папку…");
        let temp = dir.join(format!(".stage-{}", files::nonce()));
        fs::create_dir(&temp).map_err(files::error)?;
        let prepared = dir.join(format!("portable-{}", files::nonce()));
        let extracted = super::unpack::extract(ctx, &path, &pkg.digest, &temp)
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
    let mut prefs = match Preferences::load(&path) {
        Ok(prefs) => prefs,
        Err(_) if matches!(action, "stable" | "beta") && ctx.confirmed => {
            let bytes = files::read(&path)?.ok_or("Нет файла параметров обновлений.")?;
            let saved = ctx.data.join(format!(
                "update-preferences.json.damaged-{}",
                files::nonce()
            ));
            files::write(&saved, &bytes, false)?;
            Preferences::default()
        }
        Err(reason) => return Err(reason),
    };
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
        "scheduled" if !auto || prefs.active_pause().is_some() => return Ok(String::new()),
        _ => (),
    }
    let requested = input.strip_prefix("rust-v").unwrap_or(input);
    if !input.is_empty() && version(requested).is_none() {
        return Err("Введите версию Rust в формате X.Y.Z или очистите поле.".into());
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
            "installer" => return Err("Установщик текущей или более новой версии не найден. Для предварительных выпусков выберите бета-канал.".into()),
            "repair" => "Выпуск установленной версии Rust не найден в выбранном канале.".into(),
            _ if prefs.channel == 0 => "Подходящего стабильного обновления нет. Для предварительных выпусков выберите бета-канал.".into(),
            _ => "Среди последних 100 выпусков подходящего обновления Rust нет.".into(),
        });
    };
    if matches!(action, "check" | "scheduled") {
        return Ok(format!(
            "Доступна версия Rust {}{} · ZIP {:.1} МиБ\n\n{}\n\nSHA-256 ZIP: {}",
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
    fn with_setup(ver: &str) -> Value {
        let mut r = release(ver);
        let name = format!("x2zapret-Setup-{ver}-x64.exe");
        r["assets"].as_array_mut().unwrap().push(json!({
            "name": name,
            "browser_download_url": format!("https://github.com/Zuya73/x2zapret/releases/download/rust-v{ver}/{name}"),
            "digest":format!("sha256:{}", "b".repeat(64)),
            "size": 8192
        }));
        r
    }

    #[test]
    fn installer_requires_exact_rust_asset_and_respects_channel_and_requested_version() {
        let mut old = with_setup("99.0.0");
        old["tag_name"] = json!("desktop-v99.0.0");
        let mut preview = with_setup("1.2.4");
        preview["prerelease"] = json!(true);
        let feed =
            serde_json::to_vec(&[old, with_setup("1.2.2"), with_setup("1.2.3"), preview]).unwrap();
        let package =
            |beta, requested| select(&feed, "1.2.3", "installer", requested, beta).unwrap();
        assert_eq!(package(false, "").unwrap().version, "1.2.3");
        assert_eq!(package(true, "").unwrap().version, "1.2.4");
        assert_eq!(
            package(true, "1.2.3").unwrap().name,
            "x2zapret-Setup-1.2.3-x64.exe"
        );
        assert!(package(true, "1.2.2").is_none());
        assert_eq!(
            select(&feed, "1.2.3", "download", "", true)
                .unwrap()
                .unwrap()
                .format,
            Format::Zip
        );

        let zip_only = serde_json::to_vec(&[release("2.0.0")]).unwrap();
        assert!(
            select(&zip_only, "1.2.3", "installer", "", true)
                .unwrap_err()
                .contains("ZIP")
        );
        for (key, value) in [
            ("name", json!("x2zapret-Setup-2.0.1-x64.exe")),
            ("size", json!(4095)),
            ("digest", json!("sha256:broken")),
            (
                "browser_download_url",
                json!(
                    "https://github.com/Zuya73/x2zapret/releases/download/desktop-v2.0.0/x2zapret-Setup-2.0.0-x64.exe"
                ),
            ),
        ] {
            let mut r = with_setup("2.0.0");
            r["assets"][1][key] = value;
            let bad = serde_json::to_vec(&[r]).unwrap();
            assert!(select(&bad, "1.2.3", "installer", "", true).is_err());
        }
    }

    #[test]
    fn cached_setup_is_verified_and_backed_up_without_execution_or_extraction() {
        let ctx = super::super::tests::temp();
        let feed = serde_json::to_vec(&[with_setup("2.0.0")]).unwrap();
        let mut pkg = select(&feed, "1.2.3", "installer", "", true)
            .unwrap()
            .unwrap();
        let dir = super::super::setup_downloads(&ctx.data);
        let file = dir.join(&pkg.name);
        let mut bytes = vec![0; 8192];
        bytes[..4].copy_from_slice(b"PK\x03\x04");
        files::write(&file, &bytes, false).unwrap();
        pkg.digest = format!("{:X}", Sha256::digest(&bytes));
        assert!(!verify(&ctx, &file, &pkg).unwrap());
        bytes[..2].copy_from_slice(b"MZ");
        files::write(&file, &bytes, true).unwrap();
        assert!(!verify(&ctx, &file, &pkg).unwrap());
        pkg.digest = format!("{:X}", Sha256::digest(&bytes));
        let report = download(&ctx, &pkg).unwrap();
        assert!(report.contains(&pkg.name));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        assert_eq!(fs::read_dir(ctx.data.join("backups")).unwrap().count(), 1);
        fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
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
    fn first_numbered_prerelease_updates_a_bare_prerelease() {
        let feed = serde_json::to_vec(&[release("1.2.3-beta.0"), release("1.2.3-beta")]).unwrap();
        let check = |current| select(&feed, current, "check", "", true).unwrap();
        assert_eq!(check("1.2.3-beta").unwrap().version, "1.2.3-beta.0");
        assert!(check("1.2.3-beta.0").is_none());
    }

    #[test]
    fn only_exactly_matching_versions_are_eligible_for_repair() {
        for invalid in [
            "1.0",
            "1.0.0.0",
            "1.2.3-beta.",
            "1.2.3-",
            "1.02.3",
            "1.2.3-alpha.1",
            "1.2.3-beta.1.1",
            "1.2.3-rc.01",
        ] {
            assert!(version(invalid).is_none(), "{invalid}");
        }
        let feed = serde_json::to_vec(&[release("1.2.3-beta.0")]).unwrap();
        assert!(
            select(&feed, "1.2.3-beta", "repair", "", true)
                .unwrap()
                .is_none()
        );
        let mut wrong = release("1.2.3");
        wrong["tag_name"] = json!("rust-v1.2.4");
        let mut duplicate = release("1.2.3");
        let asset = duplicate["assets"][0].clone();
        duplicate["assets"] = json!([asset, asset]);
        for r in [wrong, duplicate] {
            let feed = serde_json::to_vec(&[r]).unwrap();
            assert!(select(&feed, "1.2.1", "download", "", false).is_err());
        }
    }
    #[test]
    fn reject_empty_version_prefix_before_contacting_the_feed() {
        let ctx = super::super::tests::temp();
        assert!(
            run("download", "rust-v", &ctx)
                .unwrap_err()
                .contains("Введите версию")
        );
        fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
    }
    #[test]
    fn incomplete_or_wrong_format_extraction_cannot_be_published() {
        let ctx = super::super::tests::temp();
        let package = &ctx.bundle;
        let exe = package.join("x2zapret-rust.exe");
        let engine = package.join("vendor/zapret/bin/winws2.exe");
        fs::create_dir_all(engine.parent().unwrap()).unwrap();
        let mut bytes = [0u8; 4096];
        bytes[..2].copy_from_slice(b"MZ");
        fs::write(&exe, bytes).unwrap();
        assert!(validate_extracted(package).is_err());
        fs::write(engine, bytes).unwrap();
        let lists = package.join("resources/lists");
        fs::create_dir_all(&lists).unwrap();
        for name in crate::settings::SEED_LISTS {
            assert!(validate_extracted(package).unwrap_err().contains(name));
            fs::write(lists.join(name), "# seed").unwrap();
        }
        validate_extracted(package).unwrap();
        let last = lists.join("list-google.txt");
        fs::File::create(&last)
            .unwrap()
            .set_len(files::LIMIT + 1)
            .unwrap();
        assert!(
            validate_extracted(package)
                .unwrap_err()
                .contains("list-google.txt")
        );
        fs::write(&last, "# seed").unwrap();
        for bad in [b"MZ".as_slice(), &[0; 4096]] {
            fs::write(&exe, bad).unwrap();
            assert!(validate_extracted(package).is_err());
        }
        fs::write(&exe, bytes).unwrap();
        for bad in ["{", "[]", r#"[{"id":"other"}]"#] {
            fs::write(package.join("resources/catalogs/strategies.json"), bad).unwrap();
            assert!(validate_extracted(package).is_err());
        }
        fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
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
    let mut pkg = Package {
        format: Format::Zip,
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
    data[..2].copy_from_slice(b"MZ");
    fs::write(&file, &data).unwrap();
    pkg.digest = format!("{:X}", Sha256::digest(&data));
    assert!(!verify(&ctx, &file, &pkg).unwrap());
    data[..2].copy_from_slice(b"PK");
    fs::write(&file, &data).unwrap();
    ctx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(verify(&ctx, &file, &pkg).is_err());
    ctx.cancel
        .store(false, std::sync::atomic::Ordering::Relaxed);
    fs::write(&file, &data[..4096]).unwrap();
    assert!(!verify(&ctx, &file, &pkg).unwrap());
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}
