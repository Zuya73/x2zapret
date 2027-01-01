use super::*;
use std::sync::atomic::Ordering;

const START: u64 = 1_700_000_000_000;
fn context() -> Context {
    Context {
        data: std::env::temp_dir().join(format!("timeline-{}", files::nonce())),
        bundle: Default::default(),
        cancel: Default::default(),
        confirmed: false,
    }
}
fn sample(at: u64, cpu: f64) -> Sample {
    Sample {
        at,
        values: [
            Some(cpu),
            Some(97.),
            None,
            Some(91.),
            None,
            Some(3200.),
            None,
            Some(13.),
            Some(2.),
            None,
        ],
        timeout: false,
        elapsed: 100,
    }
}
fn series() -> Archive {
    let mut a = Archive::default();
    a.push(START, sample(START + 2000, 94.)).unwrap();
    let mut next = sample(START + 4000, 20.);
    next.timeout = true;
    next.values[3] = None;
    a.push(START, next).unwrap();
    a
}
#[test]
#[cfg(windows)]
fn recorder_retries_a_sensor_provider_after_a_temporary_failure() {
    let mock = r#"
$env:X2_ECHO=''
$env:X2_TICKS='16'
function Get-CimInstance($ClassName,$Namespace) {
    if ($ClassName -eq 'Sensor' -and $Namespace -eq 'root/LibreHardwareMonitor') {
        if ($i -eq 1) {throw 'Temporary failure'}
        [pscustomobject]@{Identifier='/intelcpu/0';Name='Package';SensorType='Temperature';Value=50+$i}
    }
}
"#;
    let script = include_str!("record.ps1").replace("[Threading.Thread]::Sleep([int]$wait)", "");
    let raw =
        crate::system::command::ps(&format!("{mock}\n{script}"), "test", "", false, &context())
            .unwrap();
    let samples: Vec<Sample> = raw
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(samples.len(), 16);
    assert_eq!(samples[0].values[3], Some(50.));
    assert_eq!(samples[1].values[3], None);
    assert_eq!(samples[15].values[3], Some(65.));
}

#[test]
fn action_guards_precede_io() {
    let ctx = context();
    assert!(actions("other").is_empty());
    assert!(
        run("timeline", "record", "", &ctx)
            .unwrap_err()
            .contains("Подтвердите")
    );
    assert!(run("timeline", "last", "", &ctx).is_err());
    assert!(
        run("timeline", "guide", "", &ctx)
            .unwrap()
            .contains("PresentMon")
    );
    ctx.cancel.store(true, Ordering::Relaxed);
    for (id, _, _) in actions("timeline") {
        assert!(run("timeline", id, "", &ctx).is_err());
    }
    assert!(!ctx.data.exists());
}

#[test]
fn retains_latest_five_minutes_and_one_summary_across_checkpoints() {
    let mut a = series();
    assert_eq!(a.runs.len(), 1);
    let r = &a.runs[0];
    assert_eq!(r.mean[0], Some(57.));
    assert_eq!(r.peak[0], Some(94.));
    assert_eq!(r.mean[3], Some(91.));
    assert_eq!(r.mean[2], None);
    assert_eq!(r.missed, 1);
    assert!(a.push(START, sample(START + 3000, 70.)).is_err());
    for i in 3..=900 {
        a.push(START, sample(START + 2000 * i, 50.)).unwrap();
    }
    assert_eq!(a.samples.len(), 151);
    assert_eq!(a.runs.len(), 1);
    assert_eq!(a.runs[0].mean[0], Some(50.));
    assert_eq!(a.runs[0].missed, 0);
    assert!(a.latest().unwrap().contains("+1500.0"));
}

#[test]
fn compressed_graphs_distinguish_partial_gaps_from_missing_and_zero_readings() {
    let mut latest = Archive::default();
    let mut history = Archive::default();
    for i in 0..49 {
        let at = START + 2000 * i;
        let mut row = sample(at, 50.);
        row.values[9] = match i {
            1..=3 => None,
            4 | 5 => Some(0.),
            _ => Some(10.),
        };
        row.timeout = row.values[9].is_none();
        latest.push(START, row.clone()).unwrap();
        history.push(at, row).unwrap();
    }
    // At 49 points each symbol represents two readings, except the last one.
    for report in [
        latest.latest().unwrap(),
        history.history(START + 100_000, 7).unwrap(),
    ] {
        assert!(report.contains("\n×·▁█"));
    }
}

#[test]
fn reports_distinguish_disabled_ping_from_timeouts_and_instant_replies() {
    let mut a = Archive::default();
    a.push(START, sample(START, 10.)).unwrap();
    assert!(
        a.latest()
            .unwrap()
            .contains("Запросов без ответа · нет замеров пинга")
    );

    let mut timeout = sample(START + 2000, 10.);
    timeout.timeout = true;
    a.push(timeout.at, timeout).unwrap();
    assert!(
        a.compare()
            .unwrap()
            .contains("Без ответа · нет замеров пинга → 1")
    );

    let mut reply = sample(START + 4000, 10.);
    reply.values[9] = Some(0.);
    a.push(reply.at, reply).unwrap();
    assert!(a.compare().unwrap().contains("Без ответа · 1 → 0"));
    let history = a.history(START + 4000, 7).unwrap();
    for status in ["нет замеров пинга", "1", "0"] {
        assert!(history.contains(&format!("Запросов без ответа · {status}")));
    }
}

#[test]
fn history_only_uses_in_range_recordings_and_compatible_pairs() {
    let mut a = series();
    assert!(a.compare().is_err());
    let t = START + 9 * DAY_MS;
    a.push(t, sample(t + 1000, 17.)).unwrap();
    let cmp = a.compare().unwrap();
    assert!(cmp.contains("57.0 → 17.0 (-40.0)") && cmp.contains("нет пары"));
    assert!(a.history(t + 1500, 7).unwrap().contains("записей 1"));
    assert!(a.history(t + 1500, 30).unwrap().contains("записей 2"));
    assert!(a.history(t + 32 * DAY_MS, 30).is_err());
    a.push(t + 32 * DAY_MS, sample(t + 32 * DAY_MS, 50.))
        .unwrap();
    assert_eq!(a.runs.len(), 1);
    for i in 1..=140 {
        let at = t + 32 * DAY_MS + i * 5000;
        a.push(at, sample(at, 65.)).unwrap();
    }
    assert_eq!(a.runs.len(), MAX_RUNS);
}

#[test]
fn saved_series_recovers_and_support_export_is_numeric() {
    let ctx = context();
    let mut a = series();
    a.save(&ctx).unwrap();
    let old = Archive::open(&ctx).unwrap();
    assert_eq!(old.latest().unwrap(), a.latest().unwrap());
    a.push(START, sample(START + 8000, 100.)).unwrap();
    a.save(&ctx).unwrap();
    let out = summary(&ctx).unwrap();
    assert!(out.contains("100.0") && !out.contains("UTC") && !out.contains("timeline"));
    assert!(
        run("timeline", "last", "", &ctx)
            .unwrap()
            .contains("Точек · 3")
    );
    std::fs::remove_dir_all(ctx.data).unwrap();
}

#[test]
fn recorder_bom_history_loads_without_rewriting_the_file() {
    let ctx = context();
    let data = series();
    let path = ctx.data.join("timeline-v1.json");
    let text = format!("\u{feff}{}", serde_json::to_string(&data).unwrap());
    files::write(&path, text.as_bytes(), false).unwrap();
    assert_eq!(
        Archive::open(&ctx).unwrap().latest().unwrap(),
        data.latest().unwrap()
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    std::fs::remove_dir_all(ctx.data).unwrap();
}

#[test]
fn corrupt_series_never_overwritten_or_exposed() {
    let ctx = context();
    let mut a = series();
    a.samples[0].at = u64::MAX;
    a.save(&ctx).unwrap();
    assert!(Archive::open(&ctx).is_err());
    let file = ctx.data.join("timeline-v1.json");
    std::fs::write(&file, b"broken").unwrap();
    assert!(summary(&ctx).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"broken");
    std::fs::remove_dir_all(ctx.data).unwrap();
}

#[test]
fn frames_are_time_aligned_and_do_not_mix_swap_chains() {
    let ctx = context();
    let csv = "Application,ProcessID,SwapChainAddress,CPUStartTime,FrameTime\n\"a,b.exe\",3,A,2000,125\n\"a,b.exe\",3,A,4000,10\n\"a,b.exe\",3,B,2200,140\nother.exe,42,C,9000,199";
    let s = frames::analyze(csv, 0, &series(), &ctx).unwrap();
    assert!(s.contains("a,b.exe") && s.contains("кадр +2.00 с") && s.contains("CPU ≥90% · 1"));
    assert!(s.contains("рядом с замером 1") && !s.contains("140.0 мс"));
    let shifted = frames::analyze(csv, 2000, &series(), &ctx).unwrap();
    assert!(
        !shifted.contains("CPU ≥90%")
            && shifted.contains("без ответа")
            && shifted.contains("Почему лагает")
    );
    assert!(frames::analyze(csv, 10000, &series(), &ctx).is_err());
    ctx.cancel.store(true, Ordering::Relaxed);
    assert!(frames::analyze(csv, 0, &series(), &ctx).is_err());
}

#[test]
fn quoted_decimal_commas_align_frame_time_and_duration() {
    let csv = "TimeInSeconds,FrameTime\n\"2,25\",\"52,5\"";
    let s = frames::analyze(csv, 0, &series(), &context()).unwrap();
    assert!(s.contains("52.5 мс · кадр +2.25 с · замер +2.00 с"));
}

#[test]
fn old_presentmon_semicolon_decimal_comma_and_signed_offset() {
    let ctx = context();
    let csv = "TimeInSeconds;MsBetweenPresents\n8,5;52,5\n2,0;NaN";
    series().save(&ctx).unwrap();
    let path = ctx.data.join("demo.csv");
    std::fs::write(&path, csv).unwrap();
    let output = run(
        "timeline",
        "frames",
        &format!("{}|-6,5", path.display()),
        &ctx,
    )
    .unwrap();
    assert!(output.contains("52.5 мс") && output.contains("кадр +2.00 с"));
    assert!(
        run(
            "timeline",
            "frames",
            &format!("{}|NaN", path.display()),
            &ctx
        )
        .is_err()
    );
    assert!(run("timeline", "frames", "relative.csv", &ctx).is_err());
    std::fs::remove_dir_all(ctx.data).unwrap();
}

#[test]
fn frames_find_nearest_valid_sample_past_a_slow_reading() {
    let ctx = context();
    let mut a = series();
    a.samples[1].elapsed = 3500;
    a.push(START, sample(START + 7500, 10.)).unwrap();
    let csv = "CPUStartTime,FrameTime\n4500,82\n4501,77";
    let s = frames::analyze(csv, 0, &a, &ctx).unwrap();
    assert!(s.contains("рядом с замером 1") && s.contains("CPU ≥90% · 1"));
    assert!(s.contains("кадр +4.50 с · замер +2.00 с"));
    assert!(!s.contains("Пинг без ответа"));
}

#[test]
fn empty_readings_do_not_hide_data_or_create_frame_and_event_matches() {
    let mut a = series();
    let csv = "CPUStartTime,FrameTime\n4000,85";
    let event = || {
        serde_json::from_value(serde_json::json!({
            "unavailable":0,
            "events":[{"at":START+4100,"source":"Display","id":4101,"level":3,"app":null}]
        }))
        .unwrap()
    };
    a.samples[1].values.fill(None);
    a.samples[1].timeout = false;
    let frames = frames::analyze(csv, 0, &a, &context()).unwrap();
    assert!(frames.contains("кадр +4.00 с · замер +2.00 с"), "{frames}");
    assert!(events::render(event(), &a, false).contains("За 2.1 с до записи события"));
    a.samples[0].values.fill(None);
    let frames = frames::analyze(csv, 0, &a, &context()).unwrap();
    assert!(frames.contains("рядом с замером 0"));
    assert!(events::render(event(), &a, false).contains("рядом с замером 0"));
    // A ping timeout is itself useful data, even when all other counters failed.
    a.samples[1].timeout = true;
    let frames = frames::analyze(csv, 0, &a, &context()).unwrap();
    assert!(frames.contains("Пинг без ответа · 1"));
    assert!(events::render(event(), &a, false).contains("пинг без ответа"));
}

#[test]
fn slowest_frames_remain_visible_during_sensor_gaps() {
    let mut a = series();
    a.push(START, sample(START + 24000, 50.)).unwrap();
    let csv = "CPUStartTime,FrameTime\n2000,60\n14000,300";
    let s = frames::analyze(csv, 0, &a, &context()).unwrap();
    assert!(s.contains("от 50 мс 2 · рядом с замером 1"));
    let missing = "300.0 мс · кадр +14.00 с · нет подходящего замера";
    let matched = "60.0 мс · кадр +2.00 с · замер +2.00 с";
    assert!(s.find(missing).unwrap() < s.find(matched).unwrap());

    a.samples[0].elapsed = 3000;
    a.samples[1].elapsed = 3000;
    let s = frames::analyze(csv, 0, &a, &context()).unwrap();
    assert!(s.contains("рядом с замером 0") && s.contains(missing));
    assert_eq!(s.matches("нет подходящего замера").count(), 2);
}

#[test]
fn sparse_data_and_slow_providers_never_fabricate_matches() {
    let ctx = context();
    let mut a = series();
    a.push(START, sample(START + 24000, 95.)).unwrap();
    a.samples[2].elapsed = 6000;
    let s = frames::analyze("CPUStartTime,FrameTime\n14000,82\n24000,77", 0, &a, &ctx).unwrap();
    assert!(s.contains("рядом с замером 0") && !s.contains("CPU ≥90%"));
    assert!(frames::analyze("FrameTime\n60", 0, &a, &ctx).is_err());
    assert!(frames::analyze("TimeInSeconds,FrameTime\nNaN,99", 0, &a, &ctx).is_err());
}

#[test]
fn events_only_use_readings_completed_by_the_event_time() {
    let a = series();
    let report = |at: u64| {
        let log = serde_json::json!({"unavailable":0,"events":[
            {"at":START+at,"source":"Display","id":4101,"level":3,"app":null}
        ]});
        events::render(serde_json::from_value(log).unwrap(), &a, false)
    };
    assert!(report(2099).contains("рядом с замером 0"));
    assert!(report(4099).contains("CPU 94.0%"));
    assert!(report(4100).contains("CPU 20.0%"));
    assert!(report(14_000).contains("рядом с замером 1"));
    assert!(report(14_001).contains("рядом с замером 0"));
}

#[test]
fn events_filter_provider_and_correlate_only_prior_samples() {
    let log = serde_json::json!({"unavailable":1,"events":[
        {"at":START+2500,"source":"Application Error","id":1000,"level":2,"app":"demo.exe"},
        {"at":START+1000,"source":"Application Hang","id":1002,"level":2,"app":"C:\\private.exe"},
        {"at":START+2500,"source":"OtherProvider","id":1000,"level":2,"app":"other.exe"},
        {"at":START+2300,"source":"Microsoft-Windows-WHEA-Logger","id":19,"level":3,"app":null},
        {"at":START+16000,"source":"Display","id":4101,"level":3,"app":null}
    ]});
    let s = events::render(
        serde_json::from_value(log.clone()).unwrap(),
        &series(),
        false,
    );
    assert!(
        s.contains("Совпадений 3") && s.contains("рядом с замером 1") && s.contains("demo.exe")
    );
    assert!(!s.contains("private") && !s.contains("other.exe") && s.contains("неполные"));
    let h = events::render(serde_json::from_value(log).unwrap(), &series(), true);
    assert!(h.contains("Совпадений 1") && h.contains("ID 19") && !h.contains(".exe"));
}

#[cfg(windows)]
#[test]
fn windows_sampler_cancels_after_one_local_tick() {
    let ctx = context();
    let mut seen = 0;
    recorder::stream("", 10, &ctx, |row| {
        assert!(row.at > START && row.values[9].is_none());
        seen += 1;
        ctx.cancel.store(true, Ordering::Relaxed);
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, 1);
    assert!(!ctx.data.exists());
}
