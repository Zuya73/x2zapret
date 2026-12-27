//! Bounded in-memory process details. Nothing is written to a log or to disk.
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Instant;

static RUNS: Mutex<VecDeque<(Instant, String)>> = Mutex::new(VecDeque::new());

pub(super) fn remember(summary: String) {
    if let Ok(mut runs) = RUNS.lock() {
        runs.push_front((Instant::now(), summary));
        runs.truncate(24);
    }
}

pub(super) fn show() -> String {
    let mut text = String::from(
        "Последние 24 замера в этом сеансе. Показаны средние значения до пяти процессов за каждый замер. При выходе история удаляется.\n",
    );
    if let Ok(runs) = RUNS.lock() {
        if runs.is_empty() {
            text.push_str("Сначала измерьте нагрузку.");
        }
        for (start, summary) in runs.iter() {
            let age = start.elapsed().as_secs();
            text.push_str(&format!(
                "\n{} мин {} с назад · {summary}\n",
                age / 60,
                age % 60
            ));
        }
    }
    text
}

#[test]
fn newest_first_and_bounded() {
    for n in 0..28 {
        remember(format!("run-{n:03}"));
    }
    let text = show();
    assert!(text.contains("run-027") && !text.contains("run-003"));
    assert_eq!(text.matches("run-").count(), 24);
}
