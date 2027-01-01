use super::{
    Context, Report, ResultOf, VERSION,
    archive::{self, Snapshot},
    cancelled, clock, files,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

const NAMES: [&str; 5] = [
    "lists/list-general-user.txt",
    "lists/list-exclude-user.txt",
    "lists/ipset-exclude-user.txt",
    "lists/ipset-include-user.txt",
    "settings.json",
];
const LABELS: [&str; 4] = [
    "Сайты для обхода",
    "Сайты без обхода",
    "IP без обхода",
    "Дополнительные IP",
];
type Original = Vec<Option<Vec<u8>>>;

pub fn settings(ctx: &Context) -> ResultOf<Value> {
    let bytes = files::read(&ctx.data.join("settings.json"))?;
    parse_settings(bytes.as_deref())
}
fn parse_settings(raw: Option<&[u8]>) -> ResultOf<Value> {
    let Some(bytes) = raw else {
        return Ok(json!({}));
    };
    let mut value = serde_json::from_str::<Value>(files::text(bytes)?)
        .ok()
        .filter(Value::is_object)
        .ok_or("Файл настроек повреждён. Его содержимое не изменено.")?;
    crate::settings::canonical_fields(&mut value);
    Ok(value)
}

fn capture(ctx: &Context) -> ResultOf<(Snapshot, Original)> {
    let mut original = vec![];
    let mut total = 0;
    for name in NAMES {
        cancelled(ctx)?;
        let bytes = files::read(&ctx.data.join(name))?;
        total += bytes.as_ref().map_or(0, Vec::len);
        if total as u64 > files::LIMIT {
            return Err("Объём данных превышает 16 МиБ.".into());
        }
        original.push(bytes);
    }
    let mut lists = std::array::from_fn(|_| String::new());
    for (i, item) in lists.iter_mut().enumerate() {
        if let Some(bytes) = original[i].as_ref() {
            *item = files::text(bytes)?.to_owned();
        }
    }
    Ok((
        Snapshot {
            created: clock::format(clock::now()),
            version: VERSION.split('-').next().unwrap_or(VERSION).into(),
            lists,
            settings: parse_settings(original[4].as_deref())?,
        },
        original,
    ))
}

fn encode_portable(mut portable: Snapshot) -> Report {
    if let Some(fields) = portable.settings.as_object_mut() {
        fields.retain(|name, _| archive::shared_key(name));
    }
    archive::encode(&portable)
}

fn save(ctx: &Context, data: &Snapshot, reason: &str) -> Report {
    let stamp = clock::format(clock::now())
        .replace([':', '-', 'Z'], "")
        .replace('T', "-");
    let name = format!("x2-{stamp}-0000000-{reason}-{}.json", files::nonce());
    let path = ctx.data.join("backups").join(&name);
    files::write(&path, encode_portable(data.clone())?.as_bytes(), false)?;
    Ok(name)
}
pub fn before_update(ctx: &Context) -> Report {
    save(ctx, &capture(ctx)?.0, "BeforeUpdate")
}

fn local_name(name: &str) -> bool {
    name.starts_with("x2-")
        && name.ends_with(".json")
        && name.len() <= 255
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'.' | b'_'))
}

// Files from the same second share a timestamp prefix. Order them by the
// nanoseconds and counter in files::nonce(), before comparing the reason.
fn history_key(name: &str) -> (&str, u128, u64, &str) {
    fn parse(name: &str) -> Option<(&str, u128, u64)> {
        let (prefix, counter) = name.strip_suffix(".json")?.rsplit_once('-')?;
        let (prefix, _pid) = prefix.rsplit_once('-')?;
        let (prefix, nanos) = prefix.rsplit_once('-')?;
        let (stamp, _reason) = prefix.rsplit_once('-')?;
        let ns = u128::from_str_radix(nanos, 16).ok()?;
        let n = u64::from_str_radix(counter, 16).ok()?;
        Some((stamp, ns, n))
    }
    let (stamp, ns, n) = parse(name).unwrap_or((name, 0, 0));
    (stamp, ns, n, name)
}

fn history(ctx: &Context) -> ResultOf<Vec<String>> {
    let dir = ctx.data.join("backups");
    files::check(&dir)?;
    if !dir.try_exists().map_err(files::error)? {
        return Ok(vec![]);
    }
    let mut entries = vec![];
    for file in fs::read_dir(dir).map_err(files::error)? {
        cancelled(ctx)?;
        let file = file.map_err(files::error)?;
        let name = file.file_name().to_string_lossy().to_string();
        if local_name(&name) && file.file_type().map_err(files::error)?.is_file() {
            entries.push(name);
        }
    }
    entries.sort_unstable_by(|a, b| history_key(b).cmp(&history_key(a)));
    entries.truncate(100);
    Ok(entries)
}
fn load(path: &Path) -> ResultOf<Snapshot> {
    archive::decode(&files::read(path)?.ok_or("Копия не найдена.")?)
}

fn choose(ctx: &Context, input: &str) -> ResultOf<Snapshot> {
    let name = if input.is_empty() {
        history(ctx)?
            .into_iter()
            .next()
            .ok_or("Сначала создайте или импортируйте копию.")?
    } else {
        input.to_owned()
    };
    if !local_name(&name) {
        return Err("Укажите имя копии из истории без пути.".into());
    }
    load(&ctx.data.join("backups").join(name))
}

fn prepare(ctx: &Context, mut next: Snapshot, current: &Snapshot) -> ResultOf<(Snapshot, String)> {
    let mut info = String::new();
    // Legacy archives can embed a file's UTF-8 BOM in the list string.
    // Match capture(), which reads local lists without that marker.
    for list in &mut next.lists {
        if list.starts_with('\u{feff}') {
            list.remove(0);
        }
    }
    if let Some(id) = next.settings["strategyId"].as_str() {
        let catalog = files::read(&ctx.bundle.join("resources/catalogs/strategies.json"))?
            .ok_or("Не найден каталог профилей.")?;
        let profiles: Vec<Value> = serde_json::from_str(files::text(&catalog)?)
            .map_err(|_| "Не удалось прочитать профили.")?;
        if !profiles.iter().any(|v| v["id"] == id) {
            if !profiles.iter().any(|v| v["id"] == "general") {
                return Err("Нет совместимого профиля.".into());
            }
            next.settings["strategyId"] = json!("general");
            info.push_str("Недоступный профиль заменён основным.\n");
        }
    }
    for (key, fallback) in [
        ("discordFake", "quic_initial_steamcommunity_com.bin"),
        ("gameFake", "quic_initial_4pda_to.bin"),
    ] {
        if let Some(name) = next.settings[key].as_str() {
            let dir = ctx.bundle.join("vendor/zapret/bin");
            files::check(&dir.join(name))?;
            if !dir.join(name).is_file() {
                if !dir.join(fallback).is_file() {
                    return Err("Не найден штатный служебный пакет.".into());
                }
                next.settings[key] = json!(fallback);
                info.push_str("Недоступный служебный пакет заменён стандартным.\n");
            }
        }
    }
    // A user backup must never silently register or remove a task on another PC.
    if current.settings["startup"] != next.settings["startup"] {
        if let Some(value) = current.settings.get("startup") {
            next.settings["startup"] = value.clone();
        } else {
            next.settings.as_object_mut().unwrap().remove("startup");
        }
        info.push_str("Режим автозапуска этого компьютера сохранён.\n");
    }
    for (name, value) in current.settings.as_object().unwrap() {
        if next.settings.get(name).is_none() {
            next.settings[name] = value.clone();
        }
    }
    Ok((next, info))
}

fn describe(current: &Snapshot, next: &Snapshot) -> String {
    let mut lines = vec![];
    let keys = |s: &Snapshot| {
        s.settings
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>()
    };
    for key in keys(current).union(&keys(next)) {
        let old = &current.settings[key];
        let new = &next.settings[key];
        if old != new {
            let display = |v: &Value| {
                if v.is_null() {
                    "по умолчанию".into()
                } else {
                    v.to_string()
                }
            };
            let (old, new) = (display(old), display(new));
            // Long port lists or sensor rules can share the entire first preview.
            let common = old
                .chars()
                .zip(new.chars())
                .take_while(|(a, b)| a == b)
                .count();
            let start = if common >= 100 { common - 40 } else { 0 };
            let preview = |value: &str| {
                let mut chars = value.chars().skip(start);
                let mut text = String::new();
                if start > 0 {
                    text.push('…');
                }
                text.extend(chars.by_ref().take(100));
                if chars.next().is_some() {
                    text.push('…');
                }
                text
            };
            lines.push(format!("{}: {} → {}", key, preview(&old), preview(&new)));
        }
    }
    for (i, label) in LABELS.iter().enumerate() {
        if current.lists[i] == next.lists[i] {
            continue;
        }
        fn values(s: &str) -> BTreeSet<&str> {
            s.lines()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.starts_with('#'))
                .collect()
        }
        let old = values(&current.lists[i]);
        let new = values(&next.lists[i]);
        let add = new.difference(&old).count();
        let del = old.difference(&new).count();
        lines.push(if add + del == 0 {
            format!("{label}: комментарии или порядок строк")
        } else {
            format!("{label}: +{add}, −{del} (первые 8 каждого вида)")
        });
        for line in new.difference(&old).take(8) {
            lines.push(format!(" + {line}"));
        }
        for line in old.difference(&new).take(8) {
            lines.push(format!(" − {line}"));
        }
    }
    if lines.is_empty() {
        "Копия совпадает с текущими данными.".into()
    } else {
        lines.join("\n")
    }
}

fn commit(ctx: &Context, old: &Original, new: &Snapshot) -> ResultOf<()> {
    let settings = files::json(&new.settings)?;
    let data: Vec<_> = new
        .lists
        .iter()
        .map(String::as_bytes)
        .chain([settings.as_bytes()])
        .collect();
    // Local settings kept by prepare() and pretty printing can make the
    // restored files too large for capture(), preventing a subsequent undo.
    if data.iter().map(|bytes| bytes.len() as u64).sum::<u64>() > files::LIMIT {
        return Err("После восстановления объём данных превысит 16 МиБ.".into());
    }
    // Undo also needs a safety archive. Escaping text and adding settings
    // absent from the incoming backup can push that archive over the limit.
    let mut safety = new.clone();
    safety.created = clock::format(clock::now());
    safety.version = VERSION.split('-').next().unwrap_or(VERSION).into();
    encode_portable(safety)?;
    let mut completed: Vec<(PathBuf, usize)> = vec![];
    let result = (|| -> ResultOf<()> {
        for (i, name) in NAMES.iter().enumerate() {
            cancelled(ctx)?;
            let path = ctx.data.join(name);
            if files::read(&path)? != old[i] {
                return Err(format!("Файл {name} изменился во время восстановления."));
            }
            if old[i].as_deref() == Some(data[i]) {
                continue;
            }
            files::write(&path, data[i], true)?;
            completed.push((path, i));
        }
        Ok(())
    })();
    if let Err(failure) = result {
        let mut failed = false;
        for (path, i) in completed.into_iter().rev() {
            if !matches!(files::read(&path),Ok(Some(ref raw)) if raw==data[i]) {
                failed = true;
                continue;
            }
            let result = if let Some(bytes) = old[i].as_ref() {
                files::write(&path, bytes, true)
            } else {
                fs::remove_file(path).map_err(files::error)
            };
            failed |= result.is_err();
        }
        if failed {
            return Err(format!(
                "{failure} Не удалось отменить все изменения. Используйте копию перед восстановлением."
            ));
        }
        return Err(failure);
    }
    Ok(())
}

pub fn run(action: &str, input: &str, ctx: &Context) -> Report {
    match action {
        "history" => {
            let names = history(ctx)?;
            if names.is_empty() {
                return Ok("Копий пока нет.".into());
            }
            Ok(format!(
                "Последние копии (до 100) · дата и время UTC\n{}\n\n{}",
                ctx.data.join("backups").display(),
                names.join("\n")
            ))
        }
        "create" => Ok(format!(
            "Создана резервная копия настроек и четырёх списков.\n{}",
            save(ctx, &capture(ctx)?.0, "Manual")?
        )),
        "import" => {
            let data = load(&files::external(input, &ctx.data, &ctx.bundle)?)?;
            let name = save(ctx, &data, "Imported")?;
            Ok(format!(
                "SHA-256 проверена. Копия импортирована без замены данных.\n{name}"
            ))
        }
        "export" => {
            let (name, path) = input.split_once('|').unwrap_or(("", input));
            let path = files::external(path, &ctx.data, &ctx.bundle)?;
            let data = choose(ctx, name.trim())?;
            files::write(&path, archive::encode(&data)?.as_bytes(), false)?;
            Ok(format!(
                "Копия экспортирована. Храните её в защищённом месте.\n{}",
                path.display()
            ))
        }
        "compare" | "restore" => {
            if action == "restore" && input.is_empty() {
                return Err("Для восстановления введите имя копии из истории.".into());
            }
            let incoming = choose(ctx, input)?;
            let (current, old) = capture(ctx)?;
            let (next, notice) = prepare(ctx, incoming, &current)?;
            if action == "compare" {
                return Ok(format!(
                    "Версия {} · {} · SHA-256 проверена\n{notice}{}",
                    next.version,
                    next.created,
                    describe(&current, &next)
                ));
            }
            if ctx
                .data
                .join("test-recovery.json")
                .try_exists()
                .map_err(files::error)?
            {
                return Err("Сначала завершите прерванную проверку подключения.".into());
            }
            let safety = save(ctx, &current, "BeforeRestore")?;
            commit(ctx, &old, &next).map_err(|e| format!("{e}\nРезервная копия: {safety}"))?;
            Ok(format!(
                "Данные восстановлены. Перезапустите клиент для применения настроек.\n{notice}Копия прежнего состояния: {safety}"
            ))
        }
        _ => Err("Неизвестное действие.".into()),
    }
}

#[cfg(test)]
#[test]
fn latest_backup_in_the_same_second_uses_save_order_across_reasons() {
    let ctx = super::tests::temp();
    let dir = ctx.data.join("backups");
    fs::create_dir(&dir).unwrap();
    let (mut snapshot, _) = capture(&ctx).unwrap();
    for (suffix, theme) in [
        ("Manual-100-1-1", "Dark"),
        ("Imported-101-1-f", "Light"),
        ("BeforeRestore-101-1-10", "System"),
    ] {
        let name = format!("x2-20261231-235959-0000000-{suffix}.json");
        snapshot.settings = json!({"theme": theme});
        fs::write(dir.join(name), archive::encode(&snapshot).unwrap()).unwrap();
    }
    assert_eq!(choose(&ctx, "").unwrap().settings["theme"], "System");
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[cfg(test)]
#[test]
fn restore_rejects_oversized_merged_data_before_writing_lists() {
    let ctx = super::tests::temp();
    let local = json!({"future": "x".repeat(1024)});
    fs::write(ctx.data.join("settings.json"), local.to_string()).unwrap();
    let (current, old) = capture(&ctx).unwrap();
    let mut incoming = current.clone();
    incoming.settings = json!({"theme": "Light"});
    incoming.lists[0] = "#".repeat(files::LIMIT as usize - 1024);
    let (next, _) = prepare(&ctx, incoming, &current).unwrap();
    assert!(commit(&ctx, &old, &next).unwrap_err().contains("16 МиБ"));
    assert_eq!(capture(&ctx).unwrap().1, old);
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[cfg(test)]
#[test]
fn restore_keeps_room_for_an_encoded_undo_snapshot() {
    let ctx = super::tests::temp();
    let alerts = json!({"sensorAlerts": [{"sensorId": "a".repeat(2048), "above": 90}]});
    fs::write(ctx.data.join("settings.json"), alerts.to_string()).unwrap();
    let (current, old) = capture(&ctx).unwrap();
    let mut incoming = current.clone();
    incoming.settings = json!({});
    // A plus sign is encoded as six ASCII bytes in portable v1 archives.
    incoming.lists[0] = format!("#{}", "+".repeat((files::LIMIT as usize - 1024) / 6));
    assert!(archive::encode(&incoming).is_ok());
    let (next, _) = prepare(&ctx, incoming, &current).unwrap();
    assert!(commit(&ctx, &old, &next).unwrap_err().contains("16 МиБ"));
    assert_eq!(capture(&ctx).unwrap().1, old);
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[cfg(test)]
#[test]
fn mid_restore_conflict_rolls_back_completed_writes() {
    let ctx = super::tests::temp();
    let (mut next, old) = capture(&ctx).unwrap();
    next.lists[0] = "changed.org".into();
    next.lists[1] = "changed.com".into();
    fs::write(ctx.data.join(NAMES[2]), "192.0.2.1").unwrap();
    assert!(commit(&ctx, &old, &next).is_err());
    assert_eq!(
        fs::read_to_string(ctx.data.join(NAMES[0])).unwrap(),
        "example.org\n"
    );
    assert!(!ctx.data.join(NAMES[1]).exists());
    assert_eq!(
        fs::read_to_string(ctx.data.join(NAMES[2])).unwrap(),
        "192.0.2.1"
    );
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}
