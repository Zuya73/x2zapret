//! State of one foreground connection. Never changes the selected profile on a single failed probe.
#[derive(Default)]
pub(super) struct Watch {
    failures: u8,
    last_change: Option<std::time::Instant>,
}
impl Watch {
    pub(super) fn should_retry(&mut self, ok: bool, online: bool, enabled: bool) -> bool {
        if ok || !online || !enabled {
            self.failures = 0;
            return false;
        }
        self.failures = self.failures.saturating_add(1);
        if self.failures < 2
            || self
                .last_change
                .is_some_and(|t| t.elapsed().as_secs() < 300)
        {
            return false;
        }
        self.failures = 0;
        self.last_change = Some(std::time::Instant::now());
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn monitor_requires_consecutive_failures_with_internet_and_cooldown() {
        let mut w = Watch::default();
        for offline in [false, true] {
            assert!(!w.should_retry(false, true, true));
            assert!(!w.should_retry(false, !offline, false));
        }
        assert!(!w.should_retry(false, true, true));
        assert!(!w.should_retry(false, false, true));
        assert!(!w.should_retry(false, true, true));
        assert!(!w.should_retry(true, true, true));
        assert!(!w.should_retry(false, true, true));
        assert!(w.should_retry(false, true, true));
        for _ in 0..4 {
            assert!(!w.should_retry(false, true, true))
        }
    }
}
