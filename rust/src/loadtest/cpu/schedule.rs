//! All workers use the same monotonic clock. Cycling selects a software
//! worker, leaving logical-processor placement to the OS scheduler.
use super::{Duration, Plan};

const LEVELS: [&str; 4] = ["цель 25%", "цель 50%", "цель 75%", "цель 100%"];
const THREADS: [&str; 8] = [
    "поток 1",
    "поток 2",
    "поток 3",
    "поток 4",
    "поток 5",
    "поток 6",
    "поток 7",
    "поток 8",
];

#[derive(Clone, Copy)]
pub(super) struct Schedule {
    plan: Plan,
    workers: usize,
    stage_ms: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Stage {
    pub(super) active: bool,
    pub(super) pass: usize,
    pub(super) label: &'static str,
}

impl Schedule {
    pub(super) fn new(plan: Plan, workers: usize, duration: Duration) -> Self {
        // Several complete rotations even on short tests. Scale up to a few
        // seconds per phase on long runs. Never divide by zero on the last tick.
        let ms = duration.as_millis() as usize;
        let stage_ms = match plan {
            Plan::Variable => (ms / 4).clamp(1, 5_000),
            Plan::Cycle => (ms / (2 * workers)).clamp(1, 2_500),
            _ => 1,
        };
        Self {
            plan,
            workers,
            stage_ms,
        }
    }

    pub(super) fn stage(self, elapsed: Duration, id: usize) -> Stage {
        let ms = elapsed.as_millis() as usize;
        let phase = ms / self.stage_ms;
        match self.plan {
            Plan::Variable => {
                let level = phase % LEVELS.len();
                // Use integral windows for each phase. A busy fraction is a
                // target for each worker, not a measurement of total CPU usage.
                let windows = (self.stage_ms / 100).max(1);
                let position = (ms % self.stage_ms) * windows % self.stage_ms;
                Stage {
                    active: position * 4 < self.stage_ms * (level + 1),
                    pass: 1 + phase / LEVELS.len(),
                    label: LEVELS[level],
                }
            }
            Plan::Cycle => {
                let selected = phase % self.workers;
                Stage {
                    active: id == selected,
                    pass: 1 + phase / self.workers,
                    label: THREADS[selected],
                }
            }
            _ => Stage {
                active: true,
                pass: 1,
                label: self.plan.name(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn varying_load_has_four_distinct_duty_targets() {
        for seconds in [1, 10, 60, 900] {
            let schedule = Schedule::new(Plan::Variable, 3, Duration::from_secs(seconds));
            let size = schedule.stage_ms;
            for level in 0..4 {
                let mut busy = 0;
                for i in 0..size {
                    let time = Duration::from_millis((level * size + i) as u64);
                    let stage = schedule.stage(time, 0);
                    assert_eq!(stage, schedule.stage(time, 2));
                    assert_eq!(stage.pass, 1);
                    busy += usize::from(stage.active);
                }
                let fraction = busy as f64 / size as f64;
                assert!((fraction - (level + 1) as f64 / 4.).abs() <= 0.01);
            }
            assert_eq!(
                schedule
                    .stage(Duration::from_millis((size * 4) as u64), 1)
                    .pass,
                2
            );
        }
    }
    #[test]
    fn rotating_workers_have_no_overlap_or_skips() {
        for workers in 1..=8 {
            let schedule = Schedule::new(Plan::Cycle, workers, Duration::from_secs(1));
            let mut active = [0; 8];
            for t in 0..1000 {
                let mut count = 0;
                for (id, ticks) in active.iter_mut().enumerate().take(workers) {
                    let stage = schedule.stage(Duration::from_millis(t), id);
                    if stage.active {
                        *ticks += 1;
                        count += 1;
                        assert_eq!(stage.label, THREADS[id]);
                    }
                }
                assert_eq!(count, 1);
            }
            assert!(active[..workers].iter().all(|n| *n > 0));
        }
    }
}
