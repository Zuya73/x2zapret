use super::*;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

const LARGE: Memory = Memory {
    total: 16384,
    free: 8192,
    commit: 8192,
    virtual_free: 8192,
};
const PLANS: [Plan; 4] = [Plan::Quick, Plan::Balanced, Plan::Extreme, Plan::Long];

#[test]
fn memory_reserves_and_explicit_limits() {
    assert_eq!(LARGE.reserve(), 2048);
    let quick = |n| LARGE.choose_plan(n, 128, Plan::Quick);
    assert_eq!(quick(None), Ok(128));
    assert_eq!(quick(Some(1024)), Ok(1024));
    for n in [0, 15, 1025, usize::MAX] {
        assert!(quick(Some(n)).is_err())
    }
    let near = Memory {
        free: 2080,
        ..LARGE
    };
    let plenty = Memory {
        total: 65536,
        free: 60000,
        commit: 60000,
        virtual_free: 60000,
    };
    for (plan, auto) in PLANS.into_iter().zip([128, 4096, 6144, 5461]) {
        assert_eq!(LARGE.choose_plan(None, 128, plan), Ok(auto));
        assert_eq!(near.choose_plan(None, 128, plan), Ok(32));
        assert!(near.choose_plan(Some(33), 128, plan).is_err());
        let cap = plan.maximum();
        assert_eq!(plenty.choose_plan(Some(cap), 128, plan), Ok(cap));
        assert!(plenty.choose_plan(Some(cap + 1), 128, plan).is_err());
        for preset in [64, 128, 256] {
            assert_eq!(
                LARGE.choose_plan(None, preset, plan),
                Ok(if plan == Plan::Quick { preset } else { auto })
            );
            assert_eq!(LARGE.choose_plan(Some(512), preset, plan), Ok(512));
        }
        for low in [
            Memory { free: 512, ..LARGE },
            Memory {
                commit: 511,
                ..LARGE
            },
            Memory {
                virtual_free: 511,
                ..LARGE
            },
        ] {
            assert!(!low.safe() && low.choose_plan(None, 128, plan).is_err());
        }
    }
    let quarter = Memory {
        total: 4096,
        free: 2000,
        ..LARGE
    };
    assert_eq!(quarter.maximum(Plan::Quick), 500);
    assert_eq!(
        Memory {
            commit: 544,
            ..LARGE
        }
        .maximum(Plan::Extreme),
        32
    );
}

#[test]
fn bounded_parallelism_and_coverage() {
    for (plan, (threads, patterns)) in PLANS.into_iter().zip([(2, 6), (4, 12), (8, 18), (8, 20)]) {
        assert_eq!(plan.threads(1, 32), 1);
        assert_eq!(plan.threads(2, 32), 1);
        assert_eq!(plan.threads(32, 16), 2);
        assert_eq!(plan.threads(32, 128), threads);
        assert_eq!(plan.suite().len(), patterns);
    }
}

#[test]
fn detects_corrupted_bits_and_swapped_words() {
    let mut data = [0u64; CHUNK];
    for (index, pattern) in SUITE.into_iter().enumerate() {
        let test = Test { pattern, cycle: 3 };
        test.fill(&mut data, CHUNK);
        if pattern.modifies() {
            test.transform(&mut data, CHUNK);
        }
        test.verify(&data, CHUNK, |_| panic!("false positive in {pattern:?}"))
            .unwrap();
        let wanted = data[7];
        data[7] ^= 1 << 31;
        let error = test
            .verify(&data, CHUNK, |f| Err(f.message(test, index + 1)))
            .unwrap_err();
        for marker in [
            "65592",
            "битов: 1",
            "цикл 4",
            &format!("тест {} ", index + 1),
            &format!("0x{wanted:016X}"),
            &format!("0x{:016X}", data[7]),
        ] {
            assert!(error.contains(marker), "{pattern:?} · {error}");
        }
    }
    let test = Test {
        pattern: Pattern::Address,
        cycle: 0,
    };
    test.fill(&mut data, 0);
    data.swap(0, 1);
    let mut mismatches = Vec::new();
    test.verify(&data, 0, |f| {
        mismatches.push(f.offset);
        Ok(())
    })
    .unwrap();
    assert_eq!(mismatches, vec![0, 8]);
}

#[test]
fn verifies_every_word_and_obeys_fault_limit() {
    for pattern in [Pattern::Stride, Pattern::ReverseRandom, Pattern::Zeros] {
        let test = Test { pattern, cycle: 0 };
        let mut data = [0u64; CHUNK];
        test.fill(&mut data, 0);
        for x in &mut data {
            *x ^= 1;
        }
        for limit in [1, 1000, CHUNK + 1] {
            let mut offsets = std::collections::BTreeSet::new();
            let result = test.verify(&data, 0, |f| {
                assert!(offsets.insert(f.offset));
                if offsets.len() >= limit {
                    Err("stop".into())
                } else {
                    Ok(())
                }
            });
            assert_eq!(result.is_err(), limit <= CHUNK);
            assert_eq!(offsets.len(), CHUNK.min(limit));
        }
    }
}

#[derive(Default)]
struct Sim {
    calls: AtomicUsize,
    cancel: Option<usize>,
    phases: Mutex<Vec<(usize, &'static str)>>,
    reject_memory: bool,
}
impl Control for Sim {
    fn active(&self) -> Checked<bool> {
        let step = self.calls.fetch_add(1, Ordering::Relaxed);
        if self.cancel.is_some_and(|n| step >= n) {
            return Err("Esc".into());
        }
        Ok(true)
    }
    fn headroom(&self) -> Checked<()> {
        if self.reject_memory {
            return Err("reserve".into());
        }
        Ok(())
    }
    fn phase(&self, n: usize, name: &'static str) {
        self.phases.lock().unwrap().push((n, name));
    }
    fn mismatch(&self, f: Fault, t: Test, n: usize) -> Checked<()> {
        Err(f.message(t, n))
    }
}

#[test]
fn disjoint_workers_run_custom_order_to_cycle_limit() {
    let ctrl = Sim::default();
    let suite = translate(&[10, 9, 10, 12, 17, 13]).unwrap();
    let mut data = vec![0; 7 * CHUNK];
    let progress = engine::exercise(&mut data, &suite, 2, 3, &ctrl).unwrap();
    assert_eq!(progress.passes, 12);
    assert_eq!(progress.words, 12 * data.len() as u64);
    let phases = ctrl.phases.lock().unwrap();
    assert_eq!(phases.len(), 12);
    assert_eq!(phases[0], (1, Pattern::Swap.name()));
    assert_eq!(phases[8], (9, Pattern::Swap.name()));
    for (n, block) in data.chunks(CHUNK).enumerate() {
        Test {
            pattern: Pattern::Rotate,
            cycle: 1,
        }
        .verify(block, n * CHUNK, |_| panic!("shard address mismatch"))
        .unwrap();
    }
    assert!(translate(&[]).is_err() && translate(&[20]).is_err());
}

#[test]
fn cancellation_during_fill_verification_hold_and_allocation() {
    let mut data = vec![0u64; CHUNK * 7];
    for (kind, cancel) in [
        (Pattern::Zeros, 3),
        (Pattern::Zeros, 11),
        (Pattern::HoldOne, 10),
    ] {
        let ctrl = Sim {
            cancel: Some(cancel),
            ..Default::default()
        };
        assert_eq!(
            engine::exercise(&mut data, &[kind], 0, 3, &ctrl).unwrap_err(),
            "Esc"
        );
    }
    let low = Sim {
        reject_memory: true,
        ..Default::default()
    };
    assert_eq!(allocate(1, &low).unwrap_err(), "reserve");
    let cancelled = Sim {
        cancel: Some(0),
        ..Default::default()
    };
    assert_eq!(allocate(1, &cancelled).unwrap_err(), "Esc");
}

#[test]
fn different_cycles_and_distinct_bit_positions() {
    let initial = |pattern: Pattern, cycle| {
        let mut buf = [0; 64];
        Test { pattern, cycle }.fill(&mut buf, 0);
        buf
    };
    let random = initial(Pattern::Random, 0);
    assert_eq!(random[0], 0xe220a8397b1dcdaf);
    assert_ne!(random, initial(Pattern::Random, 1));
    for (n, bit) in initial(Pattern::WalkOne, 0).iter().enumerate() {
        assert_eq!(*bit, 1 << n);
        assert_eq!(initial(Pattern::WalkZero, 0)[n], !*bit);
    }
}

#[test]
fn shared_log_honors_both_stop_modes_across_workers() {
    use crate::stress::Errors;
    let test = Test {
        pattern: Pattern::Zeros,
        cycle: 5,
    };
    let failed = [0xDEAD_u64; CHUNK];
    for stop in [true, false] {
        let log = Errors::new(stop);
        std::thread::scope(|scope| {
            for n in 0..4 {
                let log = log.clone();
                let failed = &failed;
                scope.spawn(move || {
                    assert!(
                        test.verify(failed, n * CHUNK, |fault| log
                            .mismatch(fault.message(test, 3)))
                            .is_err()
                    );
                });
            }
        });
        assert!(log.stopped());
        assert_eq!(log.count(), if stop { 1 } else { 1000 });
        let detail = log.latest().unwrap();
        assert!(detail.contains("цикл 6 · тест 3") && detail.contains("0x000000000000DEAD"));
    }
}
