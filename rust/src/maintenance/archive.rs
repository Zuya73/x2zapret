use super::{Report, ResultOf, clock, files};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fmt::Write;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Snapshot {
    pub created: String,
    pub version: String,
    #[serde(deserialize_with = "unique_settings")]
    pub settings: Value,
    pub lists: [String; 4],
}

// serde_json::Value normally keeps the last duplicate property. The WPF reader rejects
// duplicates. Check the original spelling and case variants before normalizing enum names.
fn unique_settings<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Value, D::Error> {
    use serde::de::{Error, MapAccess, Visitor};
    struct Fields;
    #[derive(Deserialize)]
    struct Alert(#[serde(deserialize_with = "unique_settings")] Value);
    impl<'de> Visitor<'de> for Fields {
        type Value = Value;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("settings object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut input: A) -> Result<Value, A::Error> {
            let mut fields = serde_json::Map::new();
            let mut seen = std::collections::BTreeSet::new();
            while let Some(key) = input.next_key::<String>()? {
                if !seen.insert(key.to_ascii_lowercase()) {
                    return Err(A::Error::custom("Duplicate setting"));
                }
                let value = if key.eq_ignore_ascii_case("sensorAlerts") {
                    let alerts = input.next_value::<Vec<Alert>>()?;
                    Value::Array(alerts.into_iter().map(|alert| alert.0).collect())
                } else {
                    input.next_value::<Value>()?
                };
                fields.insert(key, value);
            }
            Ok(Value::Object(fields))
        }
    }
    input.deserialize_map(Fields)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    format: u32,
    data: Snapshot,
    sha256: String,
}

// System.Text.Json re-serializes a JsonElement compactly and escapes non-ASCII and HTML-sensitive characters.
// Preserve the original property order when checking WPF archives, including keys inside settings.
fn compact(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let (mut quoted, mut escaped) = (false, false);
    for c in input.chars() {
        if !quoted && c.is_ascii_whitespace() {
            continue;
        }
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            quoted = !quoted;
        }
        out.push(c);
    }
    out
}

fn dotnet_encoding(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('"') => out.push_str("\\u0022"),
                Some('u') => {
                    out.push_str("\\u");
                    for digit in chars.by_ref().take(4) {
                        out.push(digit.to_ascii_uppercase());
                    }
                }
                Some(next) => {
                    out.push('\\');
                    out.push(next);
                }
                None => break,
            }
        } else if !c.is_ascii() || matches!(c, '+' | '<' | '>' | '&' | '\u{60}' | '\'' | '\u{7f}') {
            for unit in c.encode_utf16(&mut [0; 2]) {
                write!(&mut out, "\\u{unit:04X}").unwrap();
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn encode(snapshot: &Snapshot) -> Report {
    validate(snapshot)?;
    let data = dotnet_encoding(&serde_json::to_string(snapshot).map_err(|e| e.to_string())?);
    let digest = Sha256::digest(data.as_bytes());
    let text = format!(r#"{{"format":1,"data":{data},"sha256":"{digest:X}"}}"#);
    if text.len() as u64 > files::LIMIT {
        return Err("Размер копии больше 16 МиБ.".into());
    }
    Ok(text)
}

pub fn decode(bytes: &[u8]) -> ResultOf<Snapshot> {
    if bytes.len() as u64 > files::LIMIT {
        return Err("Размер копии больше 16 МиБ.".into());
    }
    let text = files::text(bytes)?;
    let mut archive: Envelope =
        serde_json::from_str(text).map_err(|_| "Неверная структура резервной копии.")?;
    if archive.format != 1 {
        return Err("Неизвестная версия резервной копии.".into());
    }
    let flat = compact(text);
    let (_, rest) = flat.split_once("\"data\":{").ok_or("В копии нет данных.")?;
    let data = &flat[flat.len() - rest.len() - 1..];
    let mut stream = serde_json::Deserializer::from_str(data).into_iter::<serde::de::IgnoredAny>();
    stream
        .next()
        .and_then(Result::ok)
        .ok_or("Ошибка чтения данных.")?;
    let digest = Sha256::digest(&data.as_bytes()[..stream.byte_offset()]);
    if !archive.sha256.eq_ignore_ascii_case(&format!("{digest:X}")) {
        return Err("SHA-256 не совпадает. Копия отклонена.".into());
    }
    crate::settings::canonical_fields(&mut archive.data.settings);
    validate(&archive.data)?;
    Ok(archive.data)
}

// V1 is shared with the WPF client. Machine-local extensions stay in settings.json.
pub fn shared_key(key: &str) -> bool {
    matches!(
        key,
        "strategyId"
            | "theme"
            | "startup"
            | "ipSet"
            | "gameFilter"
            | "tcpPorts"
            | "udpPorts"
            | "discordFake"
            | "gameFake"
            | "minimizeToTray"
            | "autoUpdate"
            | "monitorConnection"
            | "autoReconnect"
            | "advancedTools"
            | "overheatAlert"
            | "sensorAlerts"
    )
}

fn valid_setting(key: &str, value: &Value) -> bool {
    let text = value.as_str().unwrap_or("");
    match key {
        "strategyId" => {
            !text.is_empty()
                && text.len() <= 200
                && !text.contains(['/', '\\', ':', '\0', '\n', '\r'])
        }
        "theme" => matches!(text, "Dark" | "Light" | "System"),
        "startup" => matches!(text, "Disabled" | "Tray" | "TrayAndConnect"),
        "ipSet" => matches!(text, "None" | "Loaded" | "Any"),
        "gameFilter" => matches!(text, "Disabled" | "TcpAndUdp" | "Tcp" | "Udp"),
        "tcpPorts" | "udpPorts" => crate::settings::valid_ports(text),
        "discordFake" | "gameFake" => {
            text.ends_with(".bin")
                && text.len() <= 255
                && !text.to_ascii_uppercase().starts_with("ACTIVE_")
                && text
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        }
        "minimizeToTray" | "autoUpdate" | "monitorConnection" | "autoReconnect"
        | "advancedTools" | "overheatAlert" => value.is_boolean(),
        "sensorAlerts" => value.as_array().is_some_and(|alerts| {
            alerts.iter().all(|v| {
                v.as_object().is_some_and(|o| o.len() == 2)
                    && v["sensorId"].as_str().is_some_and(|s| !s.trim().is_empty())
                    && v["above"]
                        .as_f64()
                        .is_some_and(|n| n.abs() <= 1_000_000_000.0)
            })
        }),
        _ => false,
    }
}

pub fn validate(snapshot: &Snapshot) -> ResultOf<()> {
    if clock::parse(&snapshot.created).is_none()
        || !(2..=4).contains(&snapshot.version.split('.').count())
        || !snapshot
            .version
            .split('.')
            .all(|s| s.bytes().all(|c| c.is_ascii_digit()) && s.parse::<i32>().is_ok())
    {
        return Err("Неверная дата или версия резервной копии.".into());
    }
    let settings = snapshot.settings.as_object().ok_or("Нет настроек.")?;
    for (name, value) in settings {
        if !valid_setting(name, value) {
            return Err(format!(
                "Неизвестная или некорректная настройка «{}».",
                name.chars().take(80).collect::<String>()
            ));
        }
    }
    for (i, content) in snapshot.lists.iter().enumerate() {
        crate::settings::validate_list_content(i, content)?;
    }
    Ok(())
}
