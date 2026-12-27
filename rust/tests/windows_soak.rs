//! Dedicated hosted runner, separate from a normal cargo test and release packaging.
//! Exercise the public dispatch API, including its thermal guard, with fixed small budgets.
#![cfg(windows)]
use std::{
    env, fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};
use x2zapret_rust::{api::Context, catalog, loadtest, stress};

#[test]
#[ignore = "extended Windows CI diagnostics on a disposable runner"]
fn windows_soak() {
    assert_eq!(
        env::var("RUNNER_ENVIRONMENT").as_deref(),
        Ok("github-hosted")
    );
    let root = PathBuf::from(env::var_os("RUNNER_TEMP").unwrap()).join("x2-soak");
    fs::create_dir(&root).unwrap();
    let ctx = Context {
        data: root.clone(),
        bundle: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .into(),
        confirmed: true,
        cancel: Default::default(),
    };
    let cpu = (0..stress::CPU.len()).map(|cpu| {
        (
            "cpu",
            "60|1",
            stress::Options {
                cpu,
                ..Default::default()
            },
        )
    });
    let memory = ["ram", "ddr3", "ddr4", "ddr5"]
        .into_iter()
        .enumerate()
        .map(|(ram, key)| {
            (
                key,
                "60|64",
                stress::Options {
                    ram,
                    ..Default::default()
                },
            )
        });
    for (i, (key, budget, options)) in cpu.chain(memory).enumerate() {
        let began = Instant::now();
        let mut high = 0.0;
        let mut samples = 0;
        let report = thread::scope(|scope| {
            let job =
                scope.spawn(|| catalog::dispatch_with("loadtest", key, budget, &ctx, &options));
            while !job.is_finished() {
                if let Some(value) = loadtest::fraction() {
                    assert!((high..=1.0).contains(&value));
                    high = value;
                    samples += 1;
                }
                thread::sleep(Duration::from_millis(250));
            }
            job.join().unwrap().unwrap()
        });
        assert!(report.contains("Ошибок проверки · 0"));
        assert!(high > 0.90 && samples > 100 && began.elapsed().as_secs() >= 59);
        assert!(loadtest::progress().is_none() && loadtest::fraction().is_none());
        let history: Vec<serde_json::Value> =
            serde_json::from_slice(&fs::read(root.join("bench-v1.json")).unwrap()).unwrap();
        assert_eq!(history.len(), i + 1);
        let last = &history[i];
        assert_eq!(last["setup"]["seconds"], 60);
        if key == "cpu" {
            assert_eq!(last["setup"]["workers"], 1);
        } else {
            assert_eq!(last["setup"]["mib"], 64);
        }
        let completed = last["completed"].as_u64().unwrap();
        assert!(completed > 0);
        println!(
            "soak {key} {} completed={completed} samples={samples} elapsed={:?}",
            options.label(key),
            began.elapsed()
        );
        thread::sleep(Duration::from_secs(3));
    }
    fs::remove_dir_all(&root).unwrap();
}
