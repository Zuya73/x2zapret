use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
pub(crate) const SEED_LISTS: [&str; 5] = [
    "ipset-all.txt.backup",
    "ipset-exclude.txt",
    "list-general.txt",
    "list-exclude.txt",
    "list-google.txt",
];
pub const LISTS: [&str; 4] = [
    "list-general-user.txt",
    "list-exclude-user.txt",
    "ipset-exclude-user.txt",
    "ipset-include-user.txt",
];
pub type Fallible<T> = Result<T, String>;
pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

use crate::maintenance::files;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub fn save(path: &Path, bytes: &[u8]) -> Fallible<()> {
    files::check(path)?;
    let (mut output, temp) = files::temporary(path.parent().ok_or("Не задана папка")?)?;
    output
        .write_all(bytes)
        .and_then(|_| output.sync_all())
        .map_err(err)?;
    drop(output);
    files::check(path)?;
    fs::rename(&temp.0, path).map_err(err)
}

fn read(path: &Path) -> Fallible<Vec<u8>> {
    files::read(path)?.ok_or_else(|| format!("Файл не найден: {}", path.display()))
}

fn save_json(path: &Path, value: &Value) -> Fallible<()> {
    save(path, files::json(value)?.as_bytes())
}

fn defaults() -> Value {
    json!({"strategyId":"general","ipSet":"None","gameFilter":"Disabled","tcpPorts":"1024-65535","udpPorts":"1024-65535",
 "discordFake":"quic_initial_steamcommunity_com.bin","gameFake":"quic_initial_4pda_to.bin",
 "minimizeToTray":true,"startup":"Disabled","autoUpdate":false,"monitorConnection":true,"autoReconnect":false,
 "sensorAlerts":[],"advancedTools":false,"overheatAlert":false,"theme":"Dark"})
}

fn enum_text<'a>(v: &Value, names: &'a [&'a str]) -> Option<&'a str> {
    let numeric = v
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .or_else(|| v.as_str()?.trim().parse::<usize>().ok());
    if let Some(i) = numeric {
        return names.get(i).copied();
    }
    let text = v.as_str()?.trim();
    names.iter().copied().find(|s| s.eq_ignore_ascii_case(text))
}

// Legacy settings and workspace JSON both allowed case-insensitive keys.
// Prefer the canonical spelling if a newer client has already saved it.
fn canonical_names(fields: &mut serde_json::Map<String, Value>, schema: &Value) {
    let Some(schema) = schema.as_object() else {
        return;
    };
    for standard in schema.keys() {
        let aliases: Vec<_> = fields
            .keys()
            .filter(|s| *s != standard && s.eq_ignore_ascii_case(standard))
            .cloned()
            .collect();
        for alias in aliases {
            if let Some(previous) = fields.remove(&alias) {
                fields.entry(standard.clone()).or_insert(previous);
            }
        }
    }
}

// Preserve the original numeric GameFilterMode values independently of UI button order.
pub(crate) fn canonical_fields(value: &mut Value) {
    let Some(fields) = value.as_object_mut() else {
        return;
    };
    canonical_names(fields, &defaults());
    for (key, names) in [
        ("ipSet", &["None", "Loaded", "Any"][..]),
        ("gameFilter", &["Disabled", "TcpAndUdp", "Tcp", "Udp"][..]),
        ("startup", &["Disabled", "Tray", "TrayAndConnect"][..]),
    ] {
        if let Some(raw) = fields.get_mut(key)
            && let Some(name) = enum_text(raw, names)
        {
            *raw = json!(name);
        }
    }
    if let Some(items) = fields.get_mut("sensorAlerts").and_then(Value::as_array_mut) {
        for alert in items.iter_mut().filter_map(Value::as_object_mut) {
            for key in ["sensorId", "above"] {
                if let Some(alias) = alert
                    .keys()
                    .find(|k| *k != key && k.eq_ignore_ascii_case(key))
                    .cloned()
                {
                    let old = alert.remove(&alias).unwrap();
                    alert.entry(key).or_insert(old);
                }
            }
        }
    }
    for key in ["tcpPorts", "udpPorts"] {
        if let Some(raw) = fields.get_mut(key)
            && let Some(s) = raw.as_str().filter(|s| valid_ports(s))
        {
            *raw = json!(s.split(',').map(str::trim).collect::<Vec<_>>().join(","));
        }
    }
}

fn migrate(mut value: Value, bundle: &Path) -> Fallible<Value> {
    canonical_fields(&mut value);
    let mut result = defaults();
    if let Some(saved) = value.as_object() {
        for (key, v) in saved {
            let valid = match key.as_str() {
                "ipSet" => matches!(v.as_str(), Some("None" | "Loaded" | "Any")),
                "gameFilter" => {
                    matches!(v.as_str(), Some("Disabled" | "TcpAndUdp" | "Tcp" | "Udp"))
                }
                "startup" => matches!(v.as_str(), Some("Disabled" | "Tray" | "TrayAndConnect")),
                "theme" => matches!(v.as_str(), Some("Light" | "Dark" | "System")),
                "tcpPorts" | "udpPorts" => v.as_str().is_some_and(valid_ports),
                "sensorAlerts" => {
                    if let Some(items) = v.as_array() {
                        result[key] = Value::Array(
                            items
                                .iter()
                                .filter(|item| {
                                    item["sensorId"]
                                        .as_str()
                                        .is_some_and(|s| !s.trim().is_empty())
                                        && item["above"]
                                            .as_f64()
                                            .is_some_and(|n| n.abs() <= 1_000_000_000.)
                                })
                                .cloned()
                                .collect(),
                        );
                    }
                    continue;
                }
                "discordFake" | "gameFake" => v.as_str().is_some_and(|s| {
                    s.ends_with(".bin")
                        && !s.to_ascii_uppercase().starts_with("ACTIVE_")
                        && s.bytes()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
                        && bundle.join("vendor/zapret/bin").join(s).is_file()
                }),
                "strategyId" => v
                    .as_str()
                    .is_some_and(|id| crate::connection::profiles().iter().any(|p| p.id == id)),
                _ => !result[key].is_boolean() || v.is_boolean(),
            };
            if valid {
                result[key] = v.clone();
            }
        }
    }
    Ok(result)
}

fn content_hash(bytes: &[u8]) -> String {
    let data = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let normalized = String::from_utf8_lossy(data).replace("\r\n", "\n");
    format!("{:X}", Sha256::digest(normalized.as_bytes()))
}

fn seed_hashes(path: &Path) -> Fallible<BTreeMap<String, String>> {
    let mut hashes: BTreeMap<String, String> = files::read(path)?
        .and_then(|bytes| serde_json::from_str(files::text(&bytes).ok()?).ok())
        .unwrap_or_default();
    // Older receipts can use lowercase hex. Match content_hash for every
    // comparison, including refresh and cleanup of .upstream files.
    for hash in hashes.values_mut() {
        hash.make_ascii_uppercase();
    }
    Ok(hashes)
}

// The legacy client accepted BOM-marked UTF-16 lists. Decode only complete,
// valid text so a malformed legacy file is never rewritten with replacement characters.
fn legacy_utf16_list(bytes: &[u8]) -> Option<String> {
    let decode = match bytes {
        [0xff, 0xfe, ..] => u16::from_le_bytes,
        [0xfe, 0xff, ..] => u16::from_be_bytes,
        _ => return None,
    };
    let (pairs, tail) = bytes[2..].as_chunks::<2>();
    if !tail.is_empty() {
        return None;
    }
    let text = char::decode_utf16(pairs.iter().copied().map(decode))
        .collect::<Result<String, _>>()
        .ok()?;
    (text.len() as u64 <= files::LIMIT && !text.contains('\0')).then_some(text)
}

fn sync_lists(data: &Path, old: &Path, bundle: &Path, first: bool) -> Fallible<()> {
    let dir = data.join("lists");
    files::create_dir(&dir)?;
    for name in LISTS {
        let path = dir.join(name);
        files::check(&path)?;
        if path.try_exists().map_err(err)? {
            continue;
        }
        let previous = if first {
            files::read(&old.join("lists").join(name))?
        } else {
            None
        };
        let bytes = previous.as_deref().unwrap_or(b"# x2zapret\n");
        let converted = legacy_utf16_list(bytes);
        let bytes = converted.as_ref().map_or(bytes, String::as_bytes);
        save(&path, bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))?;
    }
    let receipt = data.join("seed-list-receipt.json");
    let known = seed_hashes(&receipt)?;
    let prior = if first {
        seed_hashes(&old.join("seed-list-receipt.json"))?
    } else {
        BTreeMap::new()
    };
    let legacy = seed_hashes(&bundle.join("resources/catalogs/legacy-seed-hashes.json"))?;
    let mut next = BTreeMap::new();
    for name in SEED_LISTS {
        let path = dir.join(name);
        let incoming = read(&bundle.join("resources/lists").join(name))?;
        let latest = content_hash(&incoming);
        let local = files::read(&path)?;
        let from_old = local.is_none() && first;
        let existing = if from_old {
            files::read(&old.join("lists").join(name))?
        } else {
            local
        };
        let old_hash = if from_old {
            prior.get(name)
        } else {
            known.get(name)
        }
        .or_else(|| legacy.get(name));
        let current = existing.as_deref().map(content_hash);
        let candidate = dir.join(format!("{name}.upstream"));
        let custom = current
            .as_ref()
            .is_some_and(|hash| hash != &latest && old_hash != Some(hash));
        if custom {
            if from_old {
                save(&path, existing.as_deref().unwrap())?;
            }
            let previous = known.get(name);
            if !candidate.try_exists().map_err(err)? {
                save(&candidate, &incoming)?;
            } else if previous != Some(&latest) {
                let bytes = read(&candidate)?;
                let hash = content_hash(&bytes);
                if hash != latest {
                    // A .upstream file can contain edits too. Keep them before
                    // publishing a newer seed, even if the receipt was lost.
                    if previous != Some(&hash) {
                        let backup = dir.join(format!("{name}.upstream.before-{}", files::nonce()));
                        files::write(&backup, &bytes, false)?;
                    }
                    save(&candidate, &incoming)?;
                }
            }
        } else {
            if from_old || current.as_ref() != Some(&latest) {
                save(&path, &incoming)?;
            }
            if let Some(bytes) = files::read(&candidate)?
                && known.get(name) == Some(&content_hash(&bytes))
            {
                fs::remove_file(candidate).map_err(err)?;
            }
        }
        next.insert(name.to_string(), latest);
    }
    if known != next {
        save(&receipt, &serde_json::to_vec_pretty(&next).map_err(err)?)?;
    }
    Ok(())
}

pub fn initialize(data: &Path, old: &Path, bundle: &Path) -> Fallible<()> {
    files::create_dir(data)?;
    let path = data.join("settings.json");
    let local = files::read(&path)?;
    let first = local.is_none();
    let input = if first {
        files::read(&old.join("settings.json"))?
    } else {
        local
    };
    let previous = input
        .as_ref()
        .and_then(|raw| {
            serde_json::from_slice::<Value>(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw)).ok()
        })
        .filter(Value::is_object);
    let normalized = migrate(previous.clone().unwrap_or_else(defaults), bundle)?;
    let changed = previous.as_ref() != Some(&normalized);
    if changed && let Some(raw) = &input {
        let marker = if previous.is_some() {
            "before-migration"
        } else {
            "damaged"
        };
        let backup = data.join(format!("settings.json.{marker}-{}", files::nonce()));
        save(&backup, raw)?;
    }
    sync_lists(data, old, bundle, first)?;
    // The Rust preview did not migrate the workspace or update channel.
    // Backfill each missing file independently of the initial settings import.
    {
        for (from, name) in [
            (old, "update-preferences.json"),
            (data.parent().unwrap_or(data), "workspace.json"),
        ] {
            let target = data.join(name);
            if !target.try_exists().map_err(err)?
                && let Some(bytes) = files::read(&from.join(name))?
            {
                save(
                    &target,
                    bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes),
                )?;
            }
        }
    }
    if changed || first {
        save_json(&path, &normalized)?;
    }
    Ok(())
}

pub fn load(data: &Path) -> Fallible<Value> {
    let bytes = read(&data.join("settings.json"))?;
    let mut val: Value =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
            .map_err(err)?;
    if !val.is_object() {
        return Err("Формат настроек не поддерживается".into());
    }
    canonical_fields(&mut val);
    Ok(val)
}
pub fn change(data: &Path, key: &str, v: Value) -> Fallible<()> {
    let mut opts = load(data)?;
    opts[key] = v;
    canonical_fields(&mut opts);
    save_json(&data.join("settings.json"), &opts)
}

pub fn valid_ports(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 1024
        && s.split(',').map(str::trim).all(|part| {
            let mut nums = part.split('-');
            let parse = |s: &str| {
                s.bytes()
                    .all(|c| c.is_ascii_digit())
                    .then(|| s.parse::<u16>().ok())
                    .flatten()
                    .filter(|v| *v > 0)
            };
            let Some(a) = parse(nums.next().unwrap_or("")) else {
                return false;
            };
            nums.next().is_none_or(|b| parse(b).is_some_and(|b| b >= a)) && nums.next().is_none()
        })
}
pub fn validate_list(list: usize, text: &str) -> Fallible<()> {
    if text.len() > 1_000_000 {
        return Err("Список слишком большой для редактора.".into());
    }
    validate_list_content(list, text)
}

pub(crate) fn validate_list_content(list: usize, text: &str) -> Fallible<()> {
    if list >= LISTS.len() || text.len() as u64 > files::LIMIT || text.contains('\0') {
        return Err("Список слишком большой или неизвестен".into());
    }
    for (i, s) in text.lines().enumerate() {
        let s = s.trim_start_matches('\u{feff}').trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let valid = if list < 2 {
            let s = s
                .trim_start_matches('^')
                .strip_suffix('.')
                .unwrap_or(s.trim_start_matches('^'));
            s.len() <= 253
                && s.contains('.')
                && s.split('.').all(|p| {
                    !p.is_empty()
                        && p.len() <= 63
                        && !p.starts_with('-')
                        && !p.ends_with('-')
                        && p.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                })
        } else {
            let mut parts = s.split('/');
            let addr = parts.next().unwrap_or("").parse::<std::net::IpAddr>();
            addr.is_ok_and(|a| {
                parts.next().is_none_or(|p| {
                    p.parse::<u8>()
                        .is_ok_and(|p| p <= if a.is_ipv4() { 32 } else { 128 })
                })
            }) && parts.next().is_none()
        };
        if !valid {
            return Err(format!("Проверьте строку {}", i + 1));
        }
    }
    Ok(())
}

#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default, rename_all = "camelCase")]
pub struct Layout {
    pub favorites: Vec<String>,
    pub narrow: bool,
    pub dense: bool,
    pub muted: Vec<String>,
    pub welcomed: bool,
    pub pinned: bool,
    pub visible_cards: Vec<String>,
    pub opacity: Option<f64>,
}
impl Layout {
    fn document(bytes: &[u8]) -> Option<Value> {
        let mut raw = serde_json::from_str::<Value>(files::text(bytes).ok()?).ok()?;
        canonical_names(
            raw.as_object_mut()?,
            &serde_json::to_value(Self::default()).ok()?,
        );
        Some(raw)
    }

    // A malformed preference should not reset unrelated workspace choices.
    // Leave the original bytes intact for save() to back up before repair.
    fn recover(mut raw: Value) -> Option<Self> {
        let known = serde_json::to_value(Self::default()).ok()?;
        raw.as_object_mut()?.retain(|key, value| {
            let Some(default) = known.get(key) else {
                return false;
            };
            if default.is_array()
                && let Some(items) = value.as_array_mut()
            {
                items.retain(Value::is_string);
            }
            serde_json::from_value::<Self>(json!({(key): value})).is_ok()
        });
        serde_json::from_value(raw).ok()
    }

    pub fn load(data: &Path) -> Self {
        let mut obj: Self = read(&data.join("workspace.json"))
            .ok()
            .and_then(|bytes| Self::document(&bytes))
            .and_then(|raw| Self::deserialize(&raw).ok().or_else(|| Self::recover(raw)))
            .unwrap_or_default();
        let mut seen = std::collections::BTreeSet::new();
        obj.favorites
            .retain(|id| crate::catalog::find(id).is_some() && seen.insert(id.clone()));
        obj
    }
    pub fn save(&self, data: &Path) -> Fallible<()> {
        let path = data.join("workspace.json");
        let mut next = serde_json::to_value(self).map_err(err)?;
        if let Some(raw) = files::read(&path)? {
            if let Some(Value::Object(previous)) = Self::document(&raw) {
                if serde_json::from_value::<Self>(Value::Object(previous.clone())).is_err() {
                    save(
                        &data.join(format!("workspace.json.damaged-{}", files::nonce())),
                        &raw,
                    )?;
                }
                for (key, value) in previous {
                    if next.get(&key).is_none() {
                        next[key] = value;
                    }
                }
            } else {
                save(
                    &data.join(format!("workspace.json.damaged-{}", files::nonce())),
                    &raw,
                )?;
            }
        }
        save_json(&path, &next)
    }
}

// An unpacked update must pass the same checks as a fresh launch, before
// either operation starts writing lists into the user's profile.
pub(crate) fn check_seed_lists(root: &Path) -> Fallible<()> {
    for name in SEED_LISTS {
        let path = root.join("resources/lists").join(name);
        files::check(&path)?;
        let meta = fs::metadata(&path).map_err(|e| {
            format!("Не удалось открыть resources/lists/{name}. Повторите установку x2zapret или распакуйте весь ZIP в отдельную папку. {e}")
        })?;
        if !meta.is_file() || meta.len() > files::LIMIT {
            return Err(format!(
                "Для resources/lists/{name} нужен файл размером до 16 МиБ."
            ));
        }
    }
    Ok(())
}

pub fn bundle_root(exe: &Path) -> Fallible<PathBuf> {
    let root = exe.parent().ok_or("Не определена папка программы")?;
    let resources = root.join("resources");
    if resources.join("catalogs/strategies.json").is_file() {
        check_seed_lists(root)?;
        return Ok(root.to_owned());
    }
    #[cfg(debug_assertions)]
    if !resources.exists()
        && let Some(repo) = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .filter(|r| r.join("resources").is_dir())
    {
        return Ok(repo.into());
    }
    Err("Не найден каталог профилей. Повторите установку x2zapret или распакуйте весь ZIP. Рядом с программой нужны папки resources и vendor.".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_validation() {
        assert!(valid_ports("80,100-65535"));
        for p in ["0", "-2", "3-2", "33--35", "65536", "1,", "1 --foo"] {
            assert!(!valid_ports(p));
        }
        assert!(validate_list(1, "example.org\n# привет").is_ok());
        assert!(validate_list(0, "../../file").is_err());
        assert!(validate_list(3, "192.0.2.1/24\n2001:db8::1/128").is_ok());
        assert!(validate_list(2, "1.2.3.4/33").is_err());
    }
    #[test]
    fn locate_installed_resources_from_executable_before_migration() {
        let root = std::env::temp_dir().join(format!("X2 [ПК] & Тест {}", files::nonce()));
        let exe = root.join("x2zapret-rust.exe");
        let assets = root.join("resources");
        fs::create_dir_all(assets.join("catalogs")).unwrap();
        fs::create_dir_all(assets.join("lists")).unwrap();
        assert!(bundle_root(&exe).is_err());
        fs::write(assets.join("catalogs/strategies.json"), "[]").unwrap();
        for name in SEED_LISTS {
            assert!(bundle_root(&exe).unwrap_err().contains(name));
            fs::write(assets.join("lists").join(name), "").unwrap();
        }
        assert_eq!(bundle_root(&exe).unwrap(), root);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn import_once() {
        let tmp = std::env::temp_dir().join(format!("x2-{}-import", std::process::id()));
        let old = tmp.join("old");
        let data = tmp.join("new");
        let path = old.join("settings.json");
        save(&path, br#"{"theme":"Light","future":42}"#).unwrap();
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        initialize(&data, &old, repo).unwrap();
        let orig = fs::read(&path).unwrap();
        change(&data, "theme", json!("Dark")).unwrap();
        initialize(&data, &old, repo).unwrap();
        let v = load(&data).unwrap();
        assert_eq!(v["theme"], "Dark");
        assert_eq!(v["future"], 42);
        assert_eq!(fs::read(path).unwrap(), orig);
        fs::remove_dir_all(tmp).unwrap();
    }
}

#[cfg(test)]
mod migration_tests {
    use super::*;
    fn repo() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap()
    }
    fn tmp() -> PathBuf {
        std::env::temp_dir().join(format!("x2-settings-{}", files::nonce()))
    }
    #[test]
    fn migrates_numeric_and_case_insensitive_legacy_names_without_dropping_unknown_fields() {
        let value=migrate(json!({"IpSet":1,"GameFilter":"1","STARTUP":"trayandconnect","TcpPorts":"80, 443","future":{"k":2},
            "SensorAlerts":[null,{"sensorId":"gpu","above":91}],"discordFake":"../foreign.bin","theme":"System"}),repo()).unwrap();
        assert_eq!(value["ipSet"], "Loaded");
        assert_eq!(value["gameFilter"], "TcpAndUdp");
        assert_eq!(value["startup"], "TrayAndConnect");
        assert_eq!(value["tcpPorts"], "80,443");
        assert_eq!(value["future"]["k"], 2);
        assert_eq!(value["theme"], "System");
        assert_eq!(value["sensorAlerts"].as_array().unwrap().len(), 1);
        assert_eq!(value["discordFake"], defaults()["discordFake"]);
        assert_eq!(migrate(value.clone(), repo()).unwrap(), value);
        assert_eq!(
            migrate(json!({"gameFilter":2}), repo()).unwrap()["gameFilter"],
            "Tcp"
        );
        assert_eq!(
            migrate(json!({"gameFilter":3}), repo()).unwrap()["gameFilter"],
            "Udp"
        );
    }
    #[test]
    fn settings_write_never_replaces_a_readable_file_with_an_oversized_one() {
        let data = tmp();
        let path = data.join("settings.json");
        let mut opts = json!({"theme":"Dark", "future":""});
        let padding = files::LIMIT as usize - serde_json::to_vec(&opts).unwrap().len();
        opts["future"] = json!("x".repeat(padding));
        save(&path, &serde_json::to_vec(&opts).unwrap()).unwrap();
        drop(opts);
        // The compact form fits exactly. Pretty printing alone would exceed the read limit.
        change(&data, "theme", json!("Dark")).unwrap();
        assert_eq!(load(&data).unwrap()["theme"], "Dark");
        assert!(change(&data, "theme", json!("Light")).is_err());
        assert_eq!(load(&data).unwrap()["theme"], "Dark");
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn backfill_workspace_preferences_and_preserve_local_changes() {
        let root = tmp();
        let old = root.join("legacy");
        let data = root.join("rust");
        save(&root.join("workspace.json"),json!({"narrow":true,"visibleCards":["profile","telegram"],"muted":["Обновления"],"future":42}).to_string().as_bytes()).unwrap();
        save(&old.join("update-preferences.json"), br#"{"channel":1}"#).unwrap();
        save(&data.join("settings.json"), br#"{"theme":"Light"}"#).unwrap();
        initialize(&data, &old, repo()).unwrap();
        let mut layout = Layout::load(&data);
        assert!(layout.narrow);
        assert_eq!(layout.visible_cards, ["profile", "telegram"]);
        assert_eq!(layout.muted, ["Обновления"]);
        assert!(!layout.dense);
        layout.dense = true;
        layout.narrow = false;
        layout.save(&data).unwrap();
        initialize(&data, &old, repo()).unwrap();
        assert!(!Layout::load(&data).narrow);
        assert!(Layout::load(&data).dense);
        let value: Value =
            serde_json::from_slice(&read(&data.join("workspace.json")).unwrap()).unwrap();
        assert_eq!(value["future"], 42);
        assert_eq!(
            read(&data.join("update-preferences.json")).unwrap(),
            br#"{"channel":1}"#
        );
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn legacy_workspace_names_round_trip_without_duplicate_keys() {
        let root = tmp();
        let data = root.join("rust");
        let legacy = root.join("workspace.json");
        let raw = br#"{"Favorites":["bench","health"],"NARROW":true,
            "VisibleCards":["live","favorites"],"Pinned":true,"pinned":false,"Future":42}"#;
        save(&legacy, raw).unwrap();
        initialize(&data, &root.join("old"), repo()).unwrap();
        let mut layout = Layout::load(&data);
        assert_eq!(layout.favorites, ["bench", "health"]);
        assert_eq!(layout.visible_cards, ["live", "favorites"]);
        assert!(layout.narrow && !layout.pinned);
        layout.narrow = false;
        layout.save(&data).unwrap();
        let saved: Value =
            serde_json::from_slice(&read(&data.join("workspace.json")).unwrap()).unwrap();
        assert_eq!(saved["favorites"], json!(["bench", "health"]));
        assert_eq!(saved["visibleCards"], json!(["live", "favorites"]));
        assert_eq!(saved["Future"], 42);
        for alias in ["Favorites", "VisibleCards", "NARROW", "Pinned"] {
            assert!(saved.get(alias).is_none());
        }
        assert!(!Layout::load(&data).narrow);
        assert_eq!(read(&legacy).unwrap(), raw);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn damaged_workspace_fields_do_not_reset_other_preferences() {
        let data = tmp();
        let path = data.join("workspace.json");
        let raw = br#"{"favorites":["bench",null,"health","bench"],"narrow":true,
            "visibleCards":["profile","live"],"welcomed":true,"opacity":"bad","future":42}"#;
        save(&path, raw).unwrap();
        let mut layout = Layout::load(&data);
        assert_eq!(layout.favorites, ["bench", "health"]);
        assert!(layout.narrow && layout.welcomed);
        assert_eq!(layout.visible_cards, ["profile", "live"]);
        assert_eq!(layout.opacity, None);
        assert_eq!(read(&path).unwrap(), raw);
        layout.dense = true;
        layout.save(&data).unwrap();
        let after = Layout::load(&data);
        assert!(after.dense && after.narrow && after.welcomed);
        assert_eq!(after.favorites, layout.favorites);
        let saved: Value = serde_json::from_slice(&read(&path).unwrap()).unwrap();
        assert_eq!(saved["future"], 42);
        assert!(fs::read_dir(&data).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("workspace.json.damaged-")
                && read(&entry.path()).unwrap() == raw
        }));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn preserves_corrupt_settings_before_default_recovery() {
        let root = tmp();
        let data = root.join("rust");
        let raw = br#"{"startup":"#;
        save(&data.join("settings.json"), raw).unwrap();
        initialize(&data, &root.join("old"), repo()).unwrap();
        assert_eq!(load(&data).unwrap()["startup"], "Disabled");
        let copy = fs::read_dir(&data)
            .unwrap()
            .flatten()
            .find(|f| {
                f.file_name()
                    .to_string_lossy()
                    .starts_with("settings.json.damaged-")
            })
            .unwrap();
        assert_eq!(read(&copy.path()).unwrap(), raw);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn refreshes_untouched_seeds_and_retains_modified_and_personal_lists() {
        let root = tmp();
        let old = root.join("old");
        let data = root.join("new");
        let lists = data.join("lists");
        let source = root.join("resources/lists");
        let personal = lists.join(LISTS[0]);
        for name in [
            "ipset-all.txt.backup",
            "ipset-exclude.txt",
            "list-general.txt",
            "list-exclude.txt",
            "list-google.txt",
        ] {
            save(&source.join(name), b"first\n").unwrap();
        }
        let seeds = lists.join("list-general.txt");
        save(
            &old.join("lists").join(LISTS[0]),
            b"\xef\xbb\xbfexample.org\n",
        )
        .unwrap();
        sync_lists(&data, &old, &root, true).unwrap();
        assert_eq!(read(&personal).unwrap(), b"example.org\n");
        save(&personal, b"foo.example.org").unwrap();
        save(&seeds, b"first\r\n").unwrap();
        save(&source.join("list-general.txt"), b"second").unwrap();
        sync_lists(&data, &old, &root, false).unwrap();
        assert_eq!(read(&seeds).unwrap(), b"second");
        save(&seeds, b"custom").unwrap();
        save(&source.join("list-general.txt"), b"third").unwrap();
        sync_lists(&data, &old, &root, false).unwrap();
        assert_eq!(read(&seeds).unwrap(), b"custom");
        assert_eq!(
            read(&lists.join("list-general.txt.upstream")).unwrap(),
            b"third"
        );
        assert_eq!(read(&personal).unwrap(), b"foo.example.org");
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn legacy_utf16_user_lists_are_imported_as_utf8_without_touching_originals() {
        let root = tmp();
        let old = root.join("old");
        let data = root.join("new");
        for name in SEED_LISTS {
            save(&root.join("resources/lists").join(name), b"seed").unwrap();
        }
        let text = "# Пример 📌\r\nexample.org\r\n";
        let sources = [u16::to_le_bytes, u16::to_be_bytes].map(|encode| {
            "\u{feff}"
                .encode_utf16()
                .chain(text.encode_utf16())
                .flat_map(encode)
                .collect::<Vec<_>>()
        });
        for (name, raw) in LISTS.iter().zip(&sources) {
            save(&old.join("lists").join(name), raw).unwrap();
        }
        save(&old.join("lists").join(LISTS[2]), b"\xff\xfe\x00\xd8").unwrap();
        sync_lists(&data, &old, &root, true).unwrap();
        for (name, raw) in LISTS.iter().zip(&sources) {
            assert_eq!(
                fs::read_to_string(data.join("lists").join(name)).unwrap(),
                text
            );
            assert_eq!(read(&old.join("lists").join(name)).unwrap(), *raw);
        }
        assert_eq!(
            read(&data.join("lists").join(LISTS[2])).unwrap(),
            b"\xff\xfe\x00\xd8"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn bom_receipt_refreshes_only_unedited_lists_during_migration() {
        let root = tmp();
        let old = root.join("legacy");
        let data = root.join("new");
        let lists = data.join("lists");
        let mut hashes = BTreeMap::new();
        for name in SEED_LISTS {
            save(&root.join("resources/lists").join(name), b"new\n").unwrap();
            save(&old.join("lists").join(name), b"old\r\n").unwrap();
            hashes.insert(name, content_hash(b"old\n").to_ascii_lowercase());
        }
        save(&old.join("lists/list-google.txt"), b"custom").unwrap();
        let mut receipt = b"\xef\xbb\xbf".to_vec();
        receipt.extend(serde_json::to_vec(&hashes).unwrap());
        save(&old.join("seed-list-receipt.json"), &receipt).unwrap();
        sync_lists(&data, &old, &root, true).unwrap();
        assert_eq!(read(&lists.join("list-general.txt")).unwrap(), b"new\n");
        assert!(!lists.join("list-general.txt.upstream").exists());
        assert_eq!(read(&lists.join("list-google.txt")).unwrap(), b"custom");
        assert_eq!(
            read(&lists.join("list-google.txt.upstream")).unwrap(),
            b"new\n"
        );
        fs::remove_dir_all(root).unwrap();
    }

    fn seed_lowercase_receipt(root: &Path) {
        let data = root.join("new");
        let mut hashes = BTreeMap::new();
        for name in SEED_LISTS {
            save(&root.join("resources/lists").join(name), b"first").unwrap();
            hashes.insert(name, content_hash(b"first").to_ascii_lowercase());
        }
        save(
            &data.join("seed-list-receipt.json"),
            &serde_json::to_vec(&hashes).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn lowercase_receipt_preserves_upstream_edits_and_cleans_up_unmodified_copies() {
        let root = tmp();
        seed_lowercase_receipt(&root);
        let data = root.join("new");
        let lists = data.join("lists");
        let edited = lists.join("list-general.txt.upstream");
        let obsolete = lists.join("list-google.txt.upstream");
        save(&lists.join("list-general.txt"), b"custom").unwrap();
        save(&edited, b"local edits").unwrap();
        save(&lists.join("list-google.txt"), b"first").unwrap();
        save(&obsolete, b"first").unwrap();

        sync_lists(&data, &root.join("old"), &root, false).unwrap();
        assert_eq!(read(&edited).unwrap(), b"local edits");
        assert!(!obsolete.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn lowercase_receipt_refreshes_pristine_upstream_without_backup() {
        let root = tmp();
        seed_lowercase_receipt(&root);
        let data = root.join("new");
        let lists = data.join("lists");
        let candidate = lists.join("list-general.txt.upstream");
        save(&lists.join("list-general.txt"), b"custom").unwrap();
        save(&candidate, b"first").unwrap();
        save(&root.join("resources/lists/list-general.txt"), b"second").unwrap();

        sync_lists(&data, &root.join("old"), &root, false).unwrap();
        assert_eq!(read(&candidate).unwrap(), b"second");
        assert!(!fs::read_dir(&lists).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("list-general.txt.upstream.before-")
        }));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn preserves_every_edited_upstream_on_refresh() {
        let root = tmp();
        let data = root.join("new");
        let old = root.join("old");
        let lists = data.join("lists");
        let source = root.join("resources/lists");
        for name in SEED_LISTS {
            save(&source.join(name), b"first").unwrap();
        }
        let seed = lists.join("list-general.txt");
        let candidate = lists.join("list-general.txt.upstream");
        let incoming = source.join("list-general.txt");
        let sync = || sync_lists(&data, &old, &root, false).unwrap();
        save(&seed, b"custom").unwrap();
        sync();
        save(&incoming, b"second").unwrap();
        sync();
        assert_eq!(read(&candidate).unwrap(), b"second");

        let cases = [("edit A\r\n", "third", false), ("edit B", "fourth", true)];
        for (edit, next, lose_receipt) in cases {
            save(&candidate, edit.as_bytes()).unwrap();
            sync();
            assert_eq!(read(&candidate).unwrap(), edit.as_bytes());
            if lose_receipt {
                fs::remove_file(data.join("seed-list-receipt.json")).unwrap();
            }
            save(&incoming, next.as_bytes()).unwrap();
            sync();
            sync();
            assert_eq!(read(&candidate).unwrap(), next.as_bytes());
            assert_eq!(read(&seed).unwrap(), b"custom");
        }
        let mut copies: Vec<_> = fs::read_dir(&lists)
            .unwrap()
            .map(Result::unwrap)
            .filter(|f| {
                f.file_name()
                    .to_string_lossy()
                    .starts_with("list-general.txt.upstream.before-")
            })
            .map(|f| read(&f.path()).unwrap())
            .collect();
        copies.sort();
        assert_eq!(copies, [b"edit A\r\n".to_vec(), b"edit B".to_vec()]);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn legacy_addresses() {
        assert!(validate_list(0, "# example\n^foo.example.org\n_srv.example.org\n").is_ok());
        assert!(validate_list(1, "a..example.org").is_err());
        assert!(validate_list(2, "# bad\0").is_err());
    }
}
