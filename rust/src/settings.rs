use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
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

pub fn save(path: &Path, bytes: &[u8]) -> Fallible<()> {
    let parent = path.parent().ok_or("Не задана папка")?;
    fs::create_dir_all(parent).map_err(err)?;
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(err)?;
    let saved = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if saved.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    saved.map_err(err)
}
fn read(path: &Path) -> Fallible<Vec<u8>> {
    let meta = path.symlink_metadata().map_err(err)?;
    if !meta.is_file() || meta.len() > 16 * 1024 * 1024 {
        return Err("Некорректный файл данных".into());
    }
    fs::read(path).map_err(err)
}

pub fn initialize(data: &Path, old: &Path, bundle: &Path) -> Fallible<()> {
    fs::create_dir_all(data.join("lists")).map_err(err)?;
    let defaults = json!({"strategyId":"general","ipSet":"None","gameFilter":"Disabled","tcpPorts":"1024-65535","udpPorts":"1024-65535",
 "discordFake":"quic_initial_steamcommunity_com.bin","gameFake":"quic_initial_4pda_to.bin",
 "minimizeToTray":true,"startup":"Disabled","autoUpdate":false,"monitorConnection":true,"autoReconnect":false,
 "sensorAlerts":[],"advancedTools":false,"overheatAlert":false,"theme":"Dark"});
    let first = !data.join("settings.json").exists();
    for name in LISTS.into_iter().chain([
        "ipset-all.txt.backup",
        "ipset-exclude.txt",
        "list-general.txt",
        "list-exclude.txt",
        "list-google.txt",
    ]) {
        let dest = data.join("lists").join(name);
        if dest.exists() {
            continue;
        }
        let prior = old.join("lists").join(name);
        let bytes = if first && prior.is_file() {
            read(&prior)?
        } else if LISTS.contains(&name) {
            b"# x2zapret\n".to_vec()
        } else {
            read(&bundle.join("resources/lists").join(name))?
        };
        save(&dest, &bytes)?;
    }
    if first {
        let mut value = defaults;
        if old.join("settings.json").exists() {
            let bytes = read(&old.join("settings.json"))?;
            let obj: Value =
                serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
                    .map_err(err)?;
            value
                .as_object_mut()
                .unwrap()
                .extend(obj.as_object().ok_or("Некорректные настройки")?.clone());
        }
        save(
            &data.join("settings.json"),
            &serde_json::to_vec_pretty(&value).map_err(err)?,
        )?;
    }
    Ok(())
}

pub fn load(data: &Path) -> Fallible<Value> {
    let bytes = read(&data.join("settings.json"))?;
    let val: Value = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
        .map_err(err)?;
    if !val.is_object() {
        return Err("Формат настроек не поддерживается".into());
    }
    Ok(val)
}
pub fn change(data: &Path, key: &str, v: Value) -> Fallible<()> {
    let mut opts = load(data)?;
    opts[key] = v;
    save(
        &data.join("settings.json"),
        &serde_json::to_vec_pretty(&opts).map_err(err)?,
    )
}

pub fn valid_ports(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 1024
        && s.split(',').all(|part| {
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
    if list >= LISTS.len() || text.len() > 1_000_000 {
        return Err("Список слишком большой или неизвестен".into());
    }
    for (i, s) in text.lines().enumerate() {
        let s = s.trim();
        if s.is_empty() || s.starts_with('#') {
            continue;
        }
        let valid = if list < 2 {
            s.len() <= 253
                && s.split('.').all(|p| {
                    !p.is_empty()
                        && p.len() <= 63
                        && !p.starts_with('-')
                        && !p.ends_with('-')
                        && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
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
    pub muted: Vec<String>,
    pub welcomed: bool,
    pub pinned: bool,
    pub visible_cards: Vec<String>,
    pub opacity: Option<f64>,
}
impl Layout {
    pub fn load(data: &Path) -> Self {
        let mut obj: Self = read(&data.join("workspace.json"))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        obj.favorites
            .retain(|id| crate::catalog::find(id).is_some());
        obj
    }
    pub fn save(&self, data: &Path) -> Fallible<()> {
        save(
            &data.join("workspace.json"),
            &serde_json::to_vec_pretty(self).map_err(err)?,
        )
    }
}

pub fn bundle_root(exe: &Path) -> Fallible<PathBuf> {
    let root = exe.parent().ok_or("Не определена папка программы")?;
    if root.join("resources/catalogs/strategies.json").is_file() {
        return Ok(root.to_owned());
    }
    #[cfg(debug_assertions)]
    if let Some(repo) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .filter(|r| r.join("resources").is_dir())
    {
        return Ok(repo.into());
    }
    Err("Распакуйте архив целиком. Рядом с программой нужны папки resources и vendor.".into())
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
