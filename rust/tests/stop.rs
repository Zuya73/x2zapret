//! Exercise the real cancellation token after the setup phase, when the test is active.
use std::{
    sync::atomic::Ordering,
    thread,
    time::{Duration, Instant},
};
use x2zapret_rust::{api::Context, catalog, loadtest};
#[test]
fn stop_each_ram_profile_and_cpu_without_publishing_partial_runs() {
    let root = std::env::temp_dir().join(format!(
        "x2-stop-{}-{}",
        std::process::id(),
        std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    for key in ["cpu", "ddr3", "ddr4", "ddr5", "ram"] {
        let ctx = Context {
            data: root.clone(),
            bundle: Default::default(),
            cancel: Default::default(),
            confirmed: true,
        };
        // The shipping allocator uses GlobalMemoryStatusEx and must fail closed on other hosts.
        #[cfg(not(windows))]
        if key != "cpu" {
            let error = catalog::dispatch("loadtest", key, "5|16", &ctx).unwrap_err();
            assert!(error.contains("Windows"));
            assert!(loadtest::progress().is_none());
            continue;
        }
        let cancel = ctx.cancel.clone();
        let handle = thread::spawn(move || {
            catalog::dispatch(
                "loadtest",
                key,
                if key == "cpu" { "5|1" } else { "5|16" },
                &ctx,
            )
        });
        let start = Instant::now();
        while loadtest::progress().is_none()
            && !handle.is_finished()
            && start.elapsed() < Duration::from_secs(12)
        {
            thread::sleep(Duration::from_millis(5));
        }
        let active = loadtest::fraction().is_some();
        thread::sleep(Duration::from_millis(40));
        cancel.store(true, Ordering::Release);
        let result = handle.join().unwrap();
        assert!(
            active && result.as_ref().is_err_and(|e| e.contains("пользователем")),
            "{key} {result:?}"
        );
        assert!(loadtest::progress().is_none());
        assert!(!root.join("bench-v1.json").exists());
    }
    std::fs::remove_dir(root).unwrap();
}
