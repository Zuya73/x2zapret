//! CPU-only replay. Does not report frame rate or imitate a graphics driver.
use std::time::Instant;
use x2zapret_rust::{catalog, interaction};
#[test]
fn replay_search_navigation_and_wheel() {
    let samples = [
        "",
        "джиттер",
        "wifi",
        "темпер",
        "профил",
        "выключ",
        "dns",
        "ssd",
        "тест",
        "звук",
        "фпс",
        "процессор",
        "ошибки",
        "сеть",
    ];
    let stars = vec!["sensors".into(), "pc".into(), "audio".into()];
    let mut found = 0;
    let mut residual = 0;
    let mut offset = 0;
    let mut elapsed = Vec::with_capacity(20_000);
    for i in 0..20_000 {
        let t = Instant::now();
        let items = catalog::search(samples[i % samples.len()], "", &stars);
        let step = interaction::wheel(&mut residual, if i % 17 < 8 { 30 } else { -30 });
        offset = interaction::offset(offset, step, 8, items.len());
        let focus = interaction::tab(None, items.len(), i % 2 == 0);
        if let Some(n) = focus {
            found += 1;
            assert!(!items[n].id.is_empty());
        }
        assert!(offset < items.len().max(1));
        elapsed.push(t.elapsed().as_nanos());
    }
    elapsed.sort_unstable();
    eprintln!(
        "Search+input replay: {} iterations, p50={}ns p95={}ns p99={}ns",
        elapsed.len(),
        elapsed[10000],
        elapsed[19000],
        elapsed[19800]
    );
    assert!(found >= 16000);
}
