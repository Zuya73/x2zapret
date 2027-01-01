//! Aggregates only. Keep neither the typed keys nor any audio buffer after analysis.
#[derive(Default)]
pub(super) struct Delay {
    bins: [u32; 32],
    overflow: u32,
    peak: u32,
    count: u32,
}
impl Delay {
    pub fn push(&mut self, posted: u32, now: u32) {
        let delay = now.wrapping_sub(posted);
        if delay > 60_000 || self.count == u32::MAX {
            return;
        }
        self.count += 1;
        self.peak = self.peak.max(delay);
        if let Some(bin) = self.bins.get_mut(delay as usize) {
            *bin += 1;
        } else {
            self.overflow += 1;
        }
    }
    fn bin_at_rank(&self, rank: u32) -> usize {
        let mut sum = 0;
        for (i, n) in self.bins.iter().enumerate() {
            sum += n;
            if sum >= rank {
                return i;
            }
        }
        self.bins.len()
    }
    fn percentile(&self, p: u64) -> String {
        let rank = (self.count as u64 * p).div_ceil(100) as u32;
        let bin = self.bin_at_rank(rank);
        if bin == self.bins.len() {
            format!("≥{bin}")
        } else {
            bin.to_string()
        }
    }
    fn median(&self) -> String {
        let lower = self.bin_at_rank(self.count.div_ceil(2));
        let upper = self.bin_at_rank(self.count / 2 + 1);
        // The overflow bin only gives a lower bound for the middle pair.
        let prefix = if upper == self.bins.len() { "≥" } else { "" };
        format!("{prefix}{}", (lower + upper) as f64 / 2.)
    }
    pub fn report(&self) -> String {
        if self.count == 0 {
            return "Ожидаем ввод в этом окне.".into();
        }
        format!(
            "Очередь Windows · {} событий · медиана {} мс · p95 {} мс\nМаксимум {} мс · от 32 мс и выше {}. Без задержки USB и дисплея.",
            self.count,
            self.median(),
            self.percentile(95),
            self.peak,
            self.overflow
        )
    }
}

#[derive(Default)]
pub(super) struct Levels {
    quiet: u64,
    quiet_energy: f64,
    voice: u64,
    voice_energy: f64,
    clipped: u64,
}
fn db(energy: f64, n: u64) -> Option<f64> {
    (energy > 0. && n > 0).then(|| 10. * (energy / (n as f64 * 32768_f64.powi(2))).log10())
}
impl Levels {
    pub fn push(&mut self, samples: &[i16]) {
        for &s in samples {
            let energy = f64::from(s).powi(2);
            if s == i16::MIN || s == i16::MAX {
                self.clipped += 1;
            }
            if self.quiet < 44100 * 3 {
                self.quiet += 1;
                self.quiet_energy += energy;
            } else {
                self.voice += 1;
                self.voice_energy += energy;
            }
        }
    }
    pub fn instruction(&self) -> &'static str {
        if self.quiet < 44100 * 3 {
            "Первые 3 секунды соблюдайте тишину."
        } else {
            "Говорите обычным голосом."
        }
    }
    pub fn report(&self) -> String {
        let base = format!("Отсчётов на пределе диапазона · {}", self.clipped);
        if self.voice < 44100 {
            return format!("{base}\nСлишком мало данных для сравнения речи и фона.");
        }
        let quiet = db(self.quiet_energy, self.quiet);
        let voice = db(self.voice_energy, self.voice);
        let level = |v: Option<f64>| match v {
            Some(n) => format!("{n:.1} dBFS RMS"),
            None => "цифровая тишина".into(),
        };
        let difference = match (quiet, voice) {
            (Some(q), Some(v)) => format!("Разница · {:+.1} дБ.", v - q),
            _ => "При нулевом сигнале разницу в дБ определить нельзя.".into(),
        };
        format!(
            "{base}\nФон за первые 3 с · {}. Далее · {}. {difference}\nСравнение имеет смысл, если сначала была тишина, затем речь.",
            level(quiet),
            level(voice)
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn median_averages_middle_delays_and_marks_overflow_bounds() {
        let mut d = Delay::default();
        d.push(0, 8);
        d.push(0, 1);
        assert!(d.report().contains("медиана 4.5 мс · p95 8 мс"));
        d.push(0, 100);
        assert_eq!(d.median(), "8");
        d.push(0, 40);
        assert_eq!(d.median(), "≥20");
        d.push(0, 90);
        assert_eq!(d.median(), "≥32");
    }
    #[test]
    fn bounded_queue_and_wrap() {
        let mut d = Delay::default();
        for _ in 0..19 {
            d.push(u32::MAX - 2, 1);
        }
        d.push(5, 105);
        d.push(12, 10);
        assert_eq!((d.count, d.peak, d.overflow), (20, 100, 1));
        assert_eq!(d.percentile(95), "4");
        assert!(d.report().contains("100 мс"));
        assert_eq!(d.percentile(100), "≥32");
    }
    #[test]
    fn digital_silence_has_no_finite_level_or_difference() {
        let mut x = Levels::default();
        x.push(&vec![0; 44100 * 4]);
        let s = x.report();
        assert_eq!(s.matches("цифровая тишина").count(), 2);
        assert!(!s.contains("dBFS") && !s.contains("Разница ·"));
        x.push(&[1000]);
        let s = x.report();
        assert!(s.contains("Далее · -") && !s.contains("Разница ·"));
    }
    #[test]
    fn sparse_pcm_below_minus_100_dbfs_keeps_its_level_difference() {
        let mut x = Levels::default();
        x.push(&[1, 1, 1]);
        x.push(&vec![0; 44100 * 3 - 3]);
        x.push(&[2]);
        x.push(&vec![0; 44100 - 1]);
        assert!(x.report().contains("Разница · +6.0 дБ"));
    }
    #[test]
    fn separates_room_from_voice_and_counts_clipping() {
        let mut x = Levels::default();
        assert!(x.instruction().contains('3'));
        x.push(&vec![100; 44100 * 3]);
        assert!(x.instruction().contains("Говорите"));
        x.push(&vec![1000; 44100]);
        assert!(x.report().contains("+20.0"));
        x.push(&[i16::MAX, i16::MIN]);
        assert_eq!(x.clipped, 2);
    }
}
