use super::*;
const SOURCE: &str = "[Main Section]\r\nTests=4\nCycles=3\nTest Sequence=2,0,1,3,2\n[Test0]\nEnable=0\n[Test1]\nEnable=1\nFunction=MirrorMove128\n[Test2]\nEnable=1\nFunction=SimpleTest\nPattern Mode=2\nDLL Name=UNTRUSTED.dll\n[Test3]\nEnable=1\nFunction=RefreshStable";
#[test]
fn config_uses_only_active_steps_and_retains_repetitions() {
    let seq = Sequence::parse(SOURCE.as_bytes()).unwrap();
    assert_eq!(seq.patterns, [7, 13, 18, 7]);
    assert_eq!(seq.cycles, 3);
    assert!(!seq.description().contains("UNTRUSTED"));
    for malformed in [
        SOURCE.replace("MirrorMove128", "other"),
        SOURCE.replace("Tests=4", "Tests=9999"),
        SOURCE.replace("Cycles=3", "Cycles=1001"),
        SOURCE.replace("2,0,1,3,2", "0"),
        SOURCE.replace("Tests=4", "Tests=4\nTests=4"),
        SOURCE.replace("Tests=4", "Tests=4\0"),
    ] {
        assert!(Sequence::parse(malformed.as_bytes()).is_err())
    }
    assert!(Sequence::parse(&vec![1; 128 * 1024 + 1]).is_err());
}
#[test]
fn cfg_equivalent_numeric_spellings_select_the_same_patterns() {
    let patterns = |zero: &str, odd: &str| {
        let cfg = SOURCE
            .replace("MirrorMove128", &format!("MirrorMove\nParameter={odd}"))
            .replace(
                "Pattern Mode=2",
                &format!("Pattern Mode=1\nPattern Param0={zero}"),
            );
        Sequence::parse(cfg.as_bytes()).unwrap().patterns
    };
    assert_eq!(patterns("0", "1"), [2, 9, 18, 2]);
    assert_eq!(patterns("0x00000000", "0X01"), patterns("0", "1"));
    assert_eq!(patterns("000", "0x03"), patterns("0X00", "3"));
    assert_eq!(patterns("0x10", "0x02"), [6, 10, 18, 6]);
}

#[test]
fn cfg_rejects_malformed_numbers_only_when_used_to_select_a_pattern() {
    for step in [
        "MirrorMove\nParameter=0xZZ",
        "SimpleTest\nPattern Mode=0\nParameter=",
        "SimpleTest\nPattern Mode=1\nPattern Param0=18446744073709551616",
        "SimpleTest\nPattern Mode=2\nParameter=not-a-number",
    ] {
        let cfg = SOURCE.replace("MirrorMove128", step);
        assert!(
            Sequence::parse(cfg.as_bytes())
                .unwrap_err()
                .contains("Test1")
        );
    }
    let cfg = SOURCE
        .replace(
            "Enable=0",
            "Enable=0\nFunction=MirrorMove\nParameter=invalid",
        )
        .replace("Pattern Mode=2", "Pattern Mode=1\nParameter=unused");
    assert_eq!(
        Sequence::parse(cfg.as_bytes()).unwrap().patterns,
        [6, 13, 18, 6]
    );
}

fn temp() -> Context {
    Context {
        confirmed: true,
        cancel: Default::default(),
        bundle: Default::default(),
        data: std::env::temp_dir().join(files::nonce()),
    }
}
#[test]
fn stress_bom_history_keeps_earlier_errors_on_append() {
    let ctx = temp();
    settings::save(&ctx.data.join(JOURNAL), b"\xef\xbb\xbf[\"first\"]").unwrap();
    append(&ctx, "second".into()).unwrap();
    assert_eq!(history(&ctx).unwrap(), "second\n\nfirst");
    std::fs::remove_dir_all(ctx.data).unwrap();
}

#[test]
fn stop_first_vs_continue_and_never_report_success_on_mismatch() {
    let ctx = temp();
    let fail = Errors::new(true);
    assert!(fail.mismatch("expected 123".into()).is_err());
    assert!(fail.stopped());
    assert!(fail.finish(&ctx, "DDR5", Err("stop".into())).is_err());
    let observe = Errors::new(false);
    for i in 0..5 {
        observe.mismatch(format!("offset {i}")).unwrap();
    }
    assert!(!observe.stopped());
    let report = observe.finish(&ctx, "DDR3", Ok("done".into())).unwrap_err();
    assert!(report.contains("Ошибок · 5"));
    let saved = history(&ctx).unwrap();
    assert!(
        saved.find("DDR3").unwrap() < saved.find("DDR5").unwrap()
            && saved.contains("offset 4")
            && saved.contains("expected 123")
    );
    assert!(!ctx.data.join("bench-v1.json").exists());
    std::fs::remove_dir_all(ctx.data).unwrap();
}
#[test]
fn simultaneous_faults_are_bounded_and_keep_first_details() {
    for stop in [false, true] {
        let errors = Errors::new(stop);
        std::thread::scope(|s| {
            for _ in 0..8 {
                s.spawn(|| {
                    for _ in 0..200 {
                        let _ = errors.mismatch("fault".into());
                    }
                });
            }
        });
        assert!(errors.stopped());
        assert_eq!(errors.count(), if stop { 1 } else { CAP });
        assert_eq!(
            errors.0.lines.lock().unwrap().first.len(),
            if stop { 1 } else { DETAILS }
        );
    }
}
#[test]
fn driver_errors_always_abort_and_never_create_a_success() {
    let ctx = temp();
    for stop in [true, false] {
        let errors = Errors::new(stop);
        assert_eq!(
            errors.finish(&ctx, "GPU", Err("device lost".into())),
            Err("device lost".into())
        );
        assert!(
            errors
                .finish(&ctx, "RAM", Ok("verified".into()))
                .unwrap()
                .contains("Ошибок проверки · 0")
        );
        assert!(!ctx.data.exists());
    }
}

#[test]
fn live_error_advances_after_bounded_journal_fills() {
    let errors = Errors::new(false);
    for n in 1..=42 {
        errors.mismatch(format!("offset {n}")).unwrap();
        let (count, note) = errors.snapshot();
        assert_eq!(count, n);
        assert!(note.unwrap().starts_with(&format!("#{n} · ")));
    }
    {
        let _writing = errors.0.lines.lock().unwrap();
        assert_eq!(errors.snapshot(), (42, None));
    }
    let ctx = temp();
    let result = errors.finish(&ctx, "DDR4", Ok("done".into())).unwrap_err();
    assert!(result.contains("#32 · "));
    assert!(!result.contains("#33 · "));
    assert!(history(&ctx).unwrap().contains("первые 32 из 42"));
    std::fs::remove_dir_all(ctx.data).unwrap();
}
