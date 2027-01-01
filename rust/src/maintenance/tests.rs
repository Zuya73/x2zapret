use super::*;
use serde_json::json;
use std::fs;

pub(super) fn temp() -> Context {
    let dir = std::env::temp_dir().join(format!("x2-maint-{}", files::nonce()));
    let data = dir.join("data");
    let bundle = dir.join("bundle");
    fs::create_dir_all(bundle.join("resources/catalogs")).unwrap();
    fs::write(
        bundle.join("resources/catalogs/strategies.json"),
        br#"[{"id":"general"}]"#,
    )
    .unwrap();
    fs::create_dir_all(data.join("lists")).unwrap();
    fs::write(
        data.join("settings.json"),
        br#"{"strategyId":"general","theme":"Dark","startup":"Disabled","future":42}"#,
    )
    .unwrap();
    fs::write(data.join("lists/list-general-user.txt"), "example.org\n").unwrap();
    Context {
        data,
        bundle,
        confirmed: true,
        cancel: Default::default(),
    }
}

#[test]
fn routes_confirm_cancel_and_defer() {
    let mut ctx = temp();
    ctx.confirmed = false;
    for id in ["updates", "backups"] {
        for (command, _, writes) in actions(id) {
            if writes {
                assert!(
                    run(id, command, "", &ctx)
                        .unwrap_err()
                        .contains("Подтвердите")
                );
            }
        }
    }
    ctx.confirmed = true;
    assert!(run("updates", "scheduled", "", &ctx).unwrap().is_empty());
    assert!(run("updates", "beta", "", &ctx).unwrap().contains("бета"));
    run("updates", "toggle", "", &ctx).unwrap();
    run("updates", "pause", "", &ctx).unwrap();
    assert!(run("updates", "scheduled", "", &ctx).unwrap().is_empty());
    assert!(
        run("updates", "resume", "", &ctx)
            .unwrap()
            .contains("Отсрочка: Нет")
    );
    assert!(
        run("updates", "stable", "", &ctx)
            .unwrap()
            .contains("стабильный")
    );
    ctx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(run("backups", "create", "", &ctx).is_err());
    assert!(!ctx.data.join("backups").exists());
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[test]
fn toggle_and_restore_compact_settings_that_just_fit_alongside_lists() {
    let ctx = temp();
    let path = ctx.data.join("settings.json");
    let domain = "a.b";
    fs::write(ctx.data.join("lists/list-general-user.txt"), domain).unwrap();
    let mut raw = br#"{"autoUpdate":false,"future":""#.to_vec();
    let padding = files::LIMIT as usize - domain.len() - raw.len() - 2;
    raw.resize(raw.len() + padding, b'x');
    raw.extend_from_slice(br#""}"#);
    fs::write(&path, raw).unwrap();
    let name = backup::before_update(&ctx).unwrap();
    updates::run("toggle", "", &ctx).unwrap();
    assert_eq!(backup::settings(&ctx).unwrap()["autoUpdate"], true);
    backup::run("restore", &name, &ctx).unwrap();
    let restored = backup::settings(&ctx).unwrap();
    assert_eq!(restored["autoUpdate"], false);
    assert_eq!(restored["future"].as_str().unwrap().len(), padding);
    assert_eq!(
        fs::metadata(path).unwrap().len() + domain.len() as u64,
        files::LIMIT
    );
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[test]
fn creation_import_compare_restore_and_undo() {
    let ctx = temp();
    let dir = ctx.data.parent().unwrap();
    let out = dir.join("Копия.json");
    backup::run("create", "", &ctx).unwrap();
    backup::run("export", out.to_str().unwrap(), &ctx).unwrap();
    assert!(backup::run("export", out.to_str().unwrap(), &ctx).is_err());
    assert!(
        backup::run(
            "export",
            ctx.data.join("settings.json").to_str().unwrap(),
            &ctx
        )
        .is_err()
    );
    let saved = archive::decode(&fs::read(&out).unwrap()).unwrap();
    assert!(saved.settings.get("future").is_none());
    fs::write(
        ctx.data.join("settings.json"),
        br#"{"theme":"Light","startup":"Tray","future":99}"#,
    )
    .unwrap();
    let list = ctx.data.join("lists/list-general-user.txt");
    fs::write(&list, "example.net").unwrap();
    let imported = backup::run("import", out.to_str().unwrap(), &ctx).unwrap();
    let name = imported.lines().last().unwrap();
    let diff = backup::run("compare", name, &ctx).unwrap();
    assert!(diff.contains("example.net") && diff.contains("example.org") && diff.contains("Light"));
    assert!(backup::run("restore", "", &ctx).is_err());
    assert!(backup::run("restore", "../x2-test.json", &ctx).is_err());
    let report = backup::run("restore", name, &ctx).unwrap();
    assert_eq!(fs::read_to_string(&list).unwrap(), "example.org\n");
    let data = backup::settings(&ctx).unwrap();
    assert_eq!(data["theme"], "Dark");
    assert_eq!(data["startup"], "Tray");
    assert_eq!(data["future"], 99);
    let undo = report.split("Копия прежнего состояния: ").last().unwrap();
    backup::run("restore", undo, &ctx).unwrap();
    assert_eq!(fs::read_to_string(list).unwrap(), "example.net");
    assert_eq!(backup::settings(&ctx).unwrap()["theme"], "Light");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn v1_archive_with_unicode_and_mixed_field_order() {
    // Original format-1 checksum, including field order and Unicode escapes.
    let original = r##"{
  "format": 1,
  "data": {
    "created": "2026-12-27T14:55:17.119631\u002B00:00",
    "version": "1.2.3",
    "settings": {
      "strategyId": "general",
      "theme": "Dark",
      "startup": "Disabled"
    },
    "lists": [
      "# \u041F\u0440\u0438\u043C\u0435\u0440 \u2248\u002B\u003C\u003E;\\r\\n\n\t# \u0022hello\u0022/ \u0026 \u0060\u0027\u007F",
      "",
      "",
      ""
    ]
  },
  "sha256": "0E560C2D4CCF816E8B0E97103DABCCEF79CBA73F14607DF4B48E78405A205419"
}"##;
    let mut snapshot = archive::decode(original.as_bytes()).unwrap();
    assert!(snapshot.lists[0].contains("Пример"));
    let encoded = archive::encode(&snapshot).unwrap();
    assert_eq!(
        archive::decode(encoded.as_bytes()).unwrap().lists,
        snapshot.lists
    );
    assert!(archive::decode(encoded.replace("Dark", "Light").as_bytes()).is_err());
    snapshot.settings["discordFake"] = json!("../other.bin");
    assert!(archive::encode(&snapshot).is_err());
    snapshot.settings = json!({"tcpPorts":"99999"});
    assert!(archive::encode(&snapshot).is_err());
    snapshot.settings = json!({"theme":"Dark"});
    snapshot.lists[3] = "10.0.0.1/100".into();
    assert!(archive::encode(&snapshot).is_err());
}

#[test]
fn clock_recognizes_utc_offsets_and_boundaries() {
    for t in [0, 86400, 951782400, 1709164800, 4107542400, clock::now()] {
        assert_eq!(clock::parse(&clock::format(t)), Some(t));
    }
    assert_eq!(
        clock::parse("2024-02-29T04:00:00.7777777+04:00"),
        Some(1709164800)
    );
    assert_eq!(clock::parse("2023-02-29T00:00:00Z"), None);
}

#[cfg(unix)]
#[test]
fn backups_reject_a_linked_destination() {
    let ctx = temp();
    std::os::unix::fs::symlink(&ctx.bundle, ctx.data.join("backups")).unwrap();
    assert!(backup::run("create", "", &ctx).is_err());
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[test]
fn legacy_backup_numeric_values_are_normalized_only_after_integrity_check() {
    use sha2::{Digest, Sha256};
    let data = r#"{"created":"2026-12-27T14:00:00Z","version":"0.2.30","settings":{"IpSet":1,"GAMEFILTER":3,"Startup":0},"lists":["^foo.example.org","","",""]}"#;
    let json = format!(
        r#"{{"format":1,"data":{data},"sha256":"{:X}"}}"#,
        Sha256::digest(data)
    );
    let normalized = archive::decode(json.as_bytes()).unwrap();
    assert_eq!(normalized.settings["ipSet"], "Loaded");
    assert_eq!(normalized.settings["gameFilter"], "Udp");
    assert_eq!(normalized.settings["startup"], "Disabled");
    assert!(archive::decode(json.replace("IpSet", "ipSet").as_bytes()).is_err());
}

#[test]
fn imported_update_pause_is_reported_in_utc_across_midnight() {
    let ctx = temp();
    let path = ctx.data.join("update-preferences.json");
    let raw = br#"{"DeferredUntil":"2099-01-01T01:15:00+04:00"}"#;
    fs::write(&path, raw).unwrap();
    let status = updates::run("status", "", &ctx).unwrap();
    assert!(status.contains("2098-12-31T21:15:00Z (UTC)"), "{status}");
    assert_eq!(fs::read(path).unwrap(), raw);
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[test]
fn corrupt_update_preferences_can_be_reset_without_losing_source() {
    let ctx = temp();
    let path = ctx.data.join("update-preferences.json");
    fs::write(&path, br#"{"Channel":"Beta","future":42}"#).unwrap();
    assert!(updates::run("status", "", &ctx).unwrap().contains("бета"));
    updates::run("stable", "", &ctx).unwrap();
    let value: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(value["future"], 42);
    fs::write(&path, b"{").unwrap();
    assert!(updates::run("status", "", &ctx).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"{");
    updates::run("stable", "", &ctx).unwrap();
    assert!(
        updates::run("status", "", &ctx)
            .unwrap()
            .contains("стабильный")
    );
    assert!(fs::read_dir(&ctx.data).unwrap().flatten().any(|e| {
        e.file_name()
            .to_string_lossy()
            .starts_with("update-preferences.json.damaged-")
            && fs::read(e.path()).unwrap() == b"{"
    }));
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[test]
fn rejected_imports_and_recovery_marker_leave_settings_lists_and_history_intact() {
    let ctx = temp();
    let dir = ctx.data.parent().unwrap();
    let exported = dir.join("export.json");
    backup::run("create", "", &ctx).unwrap();
    backup::run("export", exported.to_str().unwrap(), &ctx).unwrap();
    let imported = backup::run("import", exported.to_str().unwrap(), &ctx).unwrap();
    let name = imported.lines().last().unwrap();
    let list = ctx.data.join("lists/list-general-user.txt");
    fs::write(&list, "current.example.org").unwrap();
    fs::write(ctx.data.join("settings.json"), br#"{"theme":"Light"}"#).unwrap();
    smoke_checks::backups(&ctx, &exported, name).unwrap();
    assert_eq!(fs::read_to_string(&list).unwrap(), "current.example.org");
    assert_eq!(backup::settings(&ctx).unwrap()["theme"], "Light");
    backup::run("restore", name, &ctx).unwrap();
    assert_eq!(backup::settings(&ctx).unwrap()["theme"], "Dark");
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_safety_snapshot_blocks_restore_instead_of_discarding_current_files() {
    let ctx = temp();
    let original = backup::before_update(&ctx).unwrap();
    let list = ctx.data.join("lists/list-general-user.txt");
    let settings = ctx.data.join("settings.json");
    let history = backup::run("history", "", &ctx).unwrap();
    assert!(history.contains("BeforeUpdate"));
    for (raw, domains) in [
        (r#"{"theme":"Light"}"#, "invalid domain"),
        ("{", "local.example.org"),
        (r#"{"gameFilter":999}"#, "local.example.org"),
    ] {
        fs::write(&settings, raw).unwrap();
        fs::write(&list, domains).unwrap();
        assert!(backup::run("restore", &original, &ctx).is_err());
        assert_eq!(fs::read_to_string(&list).unwrap(), domains);
        assert_eq!(fs::read_to_string(&settings).unwrap(), raw);
        assert_eq!(backup::run("history", "", &ctx).unwrap(), history);
    }
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[test]
fn compare_and_restore_accept_utf8_bom_in_the_profile_catalog() {
    let ctx = temp();
    let name = backup::before_update(&ctx).unwrap();
    fs::write(
        ctx.bundle.join("resources/catalogs/strategies.json"),
        "\u{feff}[{\"id\":\"general\"}]",
    )
    .unwrap();
    fs::write(ctx.data.join("settings.json"), br#"{"theme":"Light"}"#).unwrap();
    let diff = backup::run("compare", &name, &ctx).unwrap();
    assert!(diff.contains("Light") && diff.contains("Dark"));
    backup::run("restore", &name, &ctx).unwrap();
    assert_eq!(backup::settings(&ctx).unwrap()["strategyId"], "general");
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[test]
fn compare_shows_changes_after_a_long_shared_sensor_prefix() {
    let ctx = temp();
    let set_threshold = |value| {
        let settings = json!({"sensorAlerts": [
            {"sensorId": "Датчик".repeat(20), "above": 40},
            {"sensorId": "CPU", "above": value}
        ]});
        fs::write(ctx.data.join("settings.json"), settings.to_string()).unwrap();
    };
    set_threshold(85);
    let name = backup::before_update(&ctx).unwrap();
    set_threshold(92);
    let diff = backup::run("compare", &name, &ctx).unwrap();
    let (old, new) = diff.split_once(" → ").unwrap();
    assert!(old.contains(r#""above":92"#) && new.contains(r#""above":85"#));
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

#[test]
fn incompatible_profile_or_missing_bin_prevents_partial_restore() {
    let ctx = temp();
    let settings = ctx.data.join("settings.json");
    fs::write(
        &settings,
        br#"{"strategyId":"removed","discordFake":"removed.bin","theme":"Dark"}"#,
    )
    .unwrap();
    let name = backup::before_update(&ctx).unwrap();
    fs::write(&settings, br#"{"theme":"Light"}"#).unwrap();
    let catalog = ctx.bundle.join("resources/catalogs/strategies.json");
    for entries in [r#"[]"#, r#"[{"id":"general"}]"#] {
        fs::write(&catalog, entries).unwrap();
        for action in ["compare", "restore"] {
            assert!(backup::run(action, &name, &ctx).is_err());
            assert_eq!(backup::settings(&ctx).unwrap()["theme"], "Light");
        }
    }
    let bin = ctx.bundle.join("vendor/zapret/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("quic_initial_steamcommunity_com.bin"), b"fixture").unwrap();
    backup::run("restore", &name, &ctx).unwrap();
    let opts = backup::settings(&ctx).unwrap();
    assert_eq!(opts["strategyId"], "general");
    assert_eq!(opts["discordFake"], "quic_initial_steamcommunity_com.bin");
    fs::remove_dir_all(ctx.data.parent().unwrap()).unwrap();
}

fn checked_fixture(version: &str, settings: &str, lists: &str) -> String {
    use sha2::{Digest, Sha256};
    let data = format!(
        r#"{{"created":"2026-12-27T14:00:00Z","version":"{version}","settings":{settings},"lists":{lists}}}"#
    );
    format!(
        r#"{{"data":{data},"sha256":"{:X}","format":1}}"#,
        Sha256::digest(&data)
    )
}

#[test]
fn legacy_list_boms_do_not_reappear_as_changes_after_restore() {
    let ctx = temp();
    let dir = ctx.data.parent().unwrap();
    let path = dir.join("legacy.json");
    let archive = checked_fixture(
        "0.2.24.0",
        r#"{"startup":"Disabled"}"#,
        r#"["\uFEFFexample.org\n","\uFEFF# note\n","\uFEFF192.0.2.1","\uFEFF"]"#,
    );
    fs::write(&path, archive).unwrap();
    let imported = backup::run("import", path.to_str().unwrap(), &ctx).unwrap();
    let name = imported.lines().last().unwrap();
    let diff = backup::run("compare", name, &ctx).unwrap();
    assert!(!diff.contains("example.org") && diff.contains("192.0.2.1"));
    backup::run("restore", name, &ctx).unwrap();
    for (file, expected) in
        crate::settings::LISTS
            .into_iter()
            .zip(["example.org\n", "# note\n", "192.0.2.1", ""])
    {
        assert_eq!(
            fs::read_to_string(ctx.data.join("lists").join(file)).unwrap(),
            expected
        );
    }
    assert!(
        backup::run("compare", name, &ctx)
            .unwrap()
            .contains("совпадает")
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn valid_checksum_does_not_override_invalid_version_or_schema() {
    let empty = r#"["","","",""]"#;
    let valid = r#"{"theme":"Dark"}"#;
    for version in [
        "",
        "1",
        "1..2",
        "0.4.0-beta.1",
        "1.2.3.4.5",
        "2147483648.0",
        "rust-v1.2.3",
    ] {
        assert!(
            archive::decode(checked_fixture(version, valid, empty).as_bytes()).is_err(),
            "{version}"
        );
    }
    for settings in [
        r#"{"theme":"Dark","theme":"Light"}"#,
        r#"{"Theme":"Dark","theme":"Light"}"#,
        r#"{"gameFilter":99}"#,
        r#"{"theme":"unknown"}"#,
        r#"{"sensorAlerts":[{"sensorId":"cpu","above":8,"Above":12}]}"#,
        r#"{"sensorAlerts":[{"sensorId":"cpu","above":8,"command":"bad"}]}"#,
        r#"{"discordFake":"../test.bin"}"#,
        r#"{"futureKey":true}"#,
    ] {
        assert!(
            archive::decode(checked_fixture("1.2", settings, empty).as_bytes()).is_err(),
            "{settings}"
        );
    }
    for lists in [
        r#"["","",""]"#,
        r#"["","","","",""]"#,
        r#"["","","","192.0.2.0/33"]"#,
        r#"["bad domain","","",""]"#,
    ] {
        assert!(archive::decode(checked_fixture("1.2", valid, lists).as_bytes()).is_err());
    }
}

#[test]
fn legacy_bom_numeric_and_sensor_settings_survive_reexport() {
    let archive = checked_fixture(
        "0.2.24.0",
        r#"{"gameFilter":1,"SensorAlerts":[{"SensorId":"cpu","Above":92.5}]}"#,
        r#"["^example.org","","192.0.2.1","2001:db8::/32"]"#,
    );
    let mut bom = vec![0xef, 0xbb, 0xbf];
    bom.extend(archive.as_bytes());
    let original = archive::decode(&bom).unwrap();
    assert_eq!(original.settings["gameFilter"], "TcpAndUdp");
    assert_eq!(original.settings["sensorAlerts"][0]["sensorId"], "cpu");
    let encoded = archive::encode(&original).unwrap();
    let next = archive::decode(encoded.as_bytes()).unwrap();
    assert_eq!(original.settings, next.settings);
    assert_eq!(original.version, next.version);
    assert_eq!(original.lists, next.lists);
    for other in [
        b"PK\x03\x04".as_slice(),
        b"MZ",
        b"\xFF\xFE",
        b"{",
        b"null",
        b"[]",
    ] {
        assert!(archive::decode(other).is_err());
    }
}

#[test]
fn malformed_legacy_timestamps_are_rejected() {
    for s in [
        "2026-01-01T10:00:00.Z",
        "2026-01-01T10:00:00+14:01",
        "2026-01-01T10:00:00-14:05",
        "2026-01-01T10:00:00++2:00",
        "2026-+1-01T10:00:00Z",
    ] {
        assert!(clock::parse(s).is_none(), "{s}");
    }
    assert!(clock::parse("2026-01-01T10:00:00+14:00").is_some());
}
