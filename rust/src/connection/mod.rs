use crate::{
    api::{Context, Report},
    settings::{self, Fallible, err, save},
};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fs, path::Path, sync::OnceLock};
#[cfg(windows)]
mod service;
#[cfg(windows)]
pub use service::background_running;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Engine, check_running, dry_run, progress, run};

#[derive(Deserialize, Debug)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub description: String,
    pub arguments: Vec<String>,
}
pub fn profiles() -> &'static [Profile] {
    static PROFILES: OnceLock<Vec<Profile>> = OnceLock::new();
    PROFILES.get_or_init(|| {
        serde_json::from_str(include_str!("../../../resources/catalogs/strategies.json"))
            .expect("bundled catalog")
    })
}
pub fn selected(opts: &Value) -> &'static Profile {
    profiles()
        .iter()
        .find(|p| opts["strategyId"] == p.id)
        .unwrap_or(&profiles()[0])
}

pub fn arguments(p: &Profile, bin: &Path, lists: &Path, opts: &Value) -> Fallible<Vec<String>> {
    let ports = |name: &str, mode: &str| -> Report {
        if opts["gameFilter"] != mode && opts["gameFilter"] != "TcpAndUdp" {
            return Ok("12".into());
        }
        let v = opts[name]
            .as_str()
            .ok_or("Не заданы порты")?
            .trim()
            .to_string();
        if !settings::valid_ports(&v) {
            return Err("Проверьте диапазоны портов".into());
        }
        Ok(v)
    };
    let tcp = ports("tcpPorts", "Tcp")?;
    let udp = ports("udpPorts", "Udp")?;
    let dir = |p: &Path| format!("{}{}", p.display(), std::path::MAIN_SEPARATOR);
    Ok(p.arguments
        .iter()
        .map(|a| {
            a.replace("{GAME_TCP}", &tcp)
                .replace("{GAME_UDP}", &udp)
                .replace("{BIN}", &dir(bin))
                .replace("{LISTS}", &dir(lists))
        })
        .collect())
}

pub fn hashes() -> BTreeMap<String, String> {
    serde_json::from_str(include_str!("../../../vendor/zapret/engine-manifest.json"))
        .expect("bundled manifest")
}
pub fn verify(bundle: &Path) -> Fallible<usize> {
    let files = hashes();
    for (name, expected) in &files {
        let p = bundle.join("vendor/zapret/bin").join(name);
        if !p.symlink_metadata().map_err(err)?.is_file()
            || format!("{:X}", Sha256::digest(fs::read(&p).map_err(err)?)) != *expected
        {
            return Err(format!("Повреждён файл {name}. Распакуйте клиент заново."));
        }
    }
    Ok(files.len())
}

pub fn prepare(ctx: &Context, opts: &Value) -> Fallible<()> {
    prepare_into(ctx, opts, &ctx.data)
}
fn prepare_into(ctx: &Context, opts: &Value, root: &Path) -> Fallible<()> {
    verify(&ctx.bundle)?;
    let bin = root.join("engine");
    let lists = root.join("runtime-lists");
    let manifest = hashes();
    for (name, expected) in &manifest {
        let src = match name.as_str() {
            "ACTIVE_DISCORD_UDP.bin" => opts["discordFake"]
                .as_str()
                .ok_or("Не задан пакет Discord")?,
            "ACTIVE_GAME_UDP.bin" => opts["gameFake"].as_str().ok_or("Не задан пакет игр")?,
            _ => name,
        };
        let digest = if name == src {
            expected
        } else {
            manifest
                .get(src)
                .filter(|_| src.ends_with(".bin") && !src.starts_with("ACTIVE_"))
                .ok_or("Неизвестный служебный пакет")?
        };
        let bytes = fs::read(ctx.bundle.join("vendor/zapret/bin").join(src)).map_err(err)?;
        if format!("{:X}", Sha256::digest(&bytes)) != *digest {
            return Err(format!("Изменён файл {src}"));
        }
        save(&bin.join(name), &bytes)?;
    }
    let read = |name: &str| fs::read_to_string(ctx.data.join("lists").join(name)).map_err(err);
    for name in settings::LISTS.into_iter().chain([
        "list-general.txt",
        "list-google.txt",
        "list-exclude.txt",
        "ipset-exclude.txt",
    ]) {
        let mut text = read(name)?;
        if name.contains("-user.")
            && !text
                .lines()
                .any(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        {
            text = if name.starts_with("ipset") {
                "203.0.113.113/32\n"
            } else {
                "domain.example.abc\n"
            }
            .into()
        }
        save(&lists.join(name), text.as_bytes())?;
    }
    let text = match opts["ipSet"].as_str() {
        Some("Any") => String::new(),
        Some("Loaded") => format!(
            "{}\n{}",
            read("ipset-all.txt.backup")?,
            read("ipset-include-user.txt")?
        ),
        _ => "203.0.113.113/32\n".to_string(),
    };
    save(&lists.join("ipset-all.txt"), text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_profiles() {
        assert_eq!(profiles().len(), 24);
        let mut ids = std::collections::BTreeSet::new();
        for p in profiles() {
            assert!(ids.insert(p.id.clone()));
            let args=arguments(p,Path::new("x 2"),Path::new("тест"),&serde_json::json!({"gameFilter":"TcpAndUdp","tcpPorts":"1024-65535","udpPorts":"80,443"})).unwrap();
            assert!(
                args.iter()
                    .all(|a| a.starts_with("--") && !a.contains(['{', '}', '\n', '\r', '\0'])),
                "{}",
                p.id
            );
        }
    }
    #[test]
    fn bundled_payload() {
        let bundle = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_owned();
        assert_eq!(verify(&bundle).unwrap(), 37);
        let data = std::env::temp_dir().join(format!("rust-x2-payload-{}", std::process::id()));
        let ctx = Context {
            data: data.clone(),
            bundle,
            cancel: Default::default(),
            confirmed: false,
        };
        settings::initialize(&data, &data.join("old"), &ctx.bundle).unwrap();
        let mut opts = settings::load(&data).unwrap();
        prepare(&ctx, &opts).unwrap();
        assert_eq!(
            fs::read_to_string(data.join("runtime-lists/ipset-all.txt")).unwrap(),
            "203.0.113.113/32\n"
        );
        opts["discordFake"] = "../untrusted.bin".into();
        assert!(prepare(&ctx, &opts).is_err());
        fs::remove_dir_all(data).unwrap();
    }
}
#[cfg(any(test, windows))]
mod ranking;
#[cfg(any(test, windows))]
mod transfer;
#[cfg(any(test, windows))]
mod watch;
