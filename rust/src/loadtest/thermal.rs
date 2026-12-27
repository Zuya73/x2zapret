//! Optional WMI telemetry. Once a temperature is observed, its loss stops the workload.
//! Measurements are advisory and cannot replace the hardware's own protection.
use super::{Checked, Context, Report, check};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Default)]
pub(crate) struct Display {
    peak: Arc<AtomicU8>,
    cutoff: u8,
}
impl Display {
    pub(super) fn label(&self) -> String {
        match self.peak.load(Ordering::Relaxed) {
            0 => "без датчика".into(),
            temp => format!("{temp}/{} °C", self.cutoff),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Policy {
    cutoff: u8,
    strict: bool,
}
impl Policy {
    pub(super) fn require_sensor(&mut self) {
        self.strict = true;
    }
}
pub(crate) fn parameters(input: &str, combined: bool) -> Checked<(&str, Policy)> {
    let (params, limit) = input.split_once('@').unwrap_or((input, "85"));
    let trimmed = limit.trim();
    let strict = combined || trimmed.ends_with('!');
    let raw = trimmed.strip_suffix('!').unwrap_or(trimmed);
    let cutoff = raw
        .parse::<u8>()
        .ok()
        .filter(|v| (50..=95).contains(v) && raw.bytes().all(|c| c.is_ascii_digit()))
        .ok_or("Укажите порог 50–95 °C после @. Пример @80! требует датчик.")?;
    Ok((params, Policy { cutoff, strict }))
}

#[derive(Default, Deserialize)]
pub(super) struct Frame {
    pub(super) types: Vec<u16>,
    rows: Vec<Reading>,
}
#[derive(Deserialize)]
struct Reading {
    group: String,
    parent: String,
    id: String,
    kind: String,
    name: String,
    value: f64,
}

impl Reading {
    fn is_placeholder(&self) -> bool {
        // LibreHardwareMonitor exposes DDR5 SPD configuration as temperatures.
        // Limits and resolution must neither trip the cutoff nor satisfy strict mode.
        match self.group.as_str() {
            "RAM" => matches!(
                self.name.as_str(),
                "Temperature Sensor Resolution"
                    | "Thermal Sensor Low Limit"
                    | "Thermal Sensor High Limit"
                    | "Thermal Sensor Critical Low Limit"
                    | "Thermal Sensor Critical High Limit"
            ),
            // A single-CCD Ryzen may expose an unused second cache at zero.
            // A previously active sensor disappearing still fails the subset check.
            "CPU" => {
                self.parent.starts_with("/amdcpu/") && self.name == "L3 (CCD2)" && self.value == 0.0
            }
            _ => false,
        }
    }
}

#[derive(Default)]
struct Trend {
    peak: f64,
    hot_peak: f64,
    drop_samples: u32,
    flagged: bool,
}
impl Trend {
    fn sample(&mut self, clock: f64, busy: bool) {
        self.peak = self.peak.max(clock);
        if busy {
            self.hot_peak = self.hot_peak.max(clock);
        }
        if busy && clock < self.hot_peak * 0.8 {
            self.drop_samples += 1;
            self.flagged |= self.drop_samples >= 2;
        } else {
            self.drop_samples = 0;
        }
    }
}

struct Watch<'a> {
    groups: &'a [&'a str],
    policy: Policy,
    required: BTreeSet<(String, String, String)>,
    peaks: BTreeMap<String, f64>,
    clocks: BTreeMap<String, Trend>,
    covered: bool,
    display: Display,
}
impl<'a> Watch<'a> {
    fn new(groups: &'a [&'a str], policy: Policy) -> Self {
        Self {
            groups,
            policy,
            required: Default::default(),
            peaks: Default::default(),
            clocks: Default::default(),
            covered: false,
            display: Display {
                peak: Default::default(),
                cutoff: policy.cutoff,
            },
        }
    }
    fn observe(&mut self, frame: &Frame, gpu_count: usize) -> Checked<()> {
        let mut hottest = 0.0f64;
        let mut current = BTreeSet::new();
        let mut gpu = BTreeSet::new();
        let mut measured = BTreeSet::new();
        let mut clocks = BTreeMap::<_, f64>::new();
        let mut busy = BTreeSet::new();
        for r in &frame.rows {
            if !self.groups.contains(&r.group.as_str()) || r.id.is_empty() || r.parent.is_empty() {
                continue;
            }
            match r.kind.as_str() {
                "temp" => {
                    if r.is_placeholder() {
                        continue;
                    }
                    if !r.value.is_finite() || !(1.0..=150.0).contains(&r.value) {
                        return Err(format!(
                            "Недостоверная температура {}. Нагрузка заблокирована.",
                            r.group
                        ));
                    }
                    if r.value >= f64::from(self.policy.cutoff) {
                        return Err(format!(
                            "Термоостановка · {} {:.1} °C, порог {} °C. Дождитесь охлаждения.",
                            r.group, r.value, self.policy.cutoff
                        ));
                    }
                    hottest = hottest.max(r.value);
                    // An ID can be reused by another component or adapter.
                    // Keep the original hardware binding for the whole run.
                    current.insert((r.group.clone(), r.parent.clone(), r.id.clone()));
                    measured.insert(r.group.as_str());
                    if r.group == "GPU" {
                        gpu.insert(&r.parent);
                    }
                    let peak = self.peaks.entry(r.group.clone()).or_default();
                    *peak = peak.max(r.value);
                }
                "clock" if (1.0..=15000.0).contains(&r.value) => {
                    let peak = clocks.entry(&r.parent).or_default();
                    *peak = peak.max(r.value);
                }
                "load" if (80.0..=100.0).contains(&r.value) => {
                    busy.insert(&r.parent);
                }
                _ => {}
            }
        }
        if !self.required.is_subset(&current) {
            return Err("Потерян датчик температуры. Нагрузка прекращена.".into());
        }
        self.required = current;
        self.covered = self.groups.iter().all(|g| measured.contains(g)) && gpu.len() >= gpu_count;
        self.display.peak.store(
            if self.covered { hottest as u8 } else { 0 },
            Ordering::Relaxed,
        );
        if self.policy.strict && !self.covered {
            return Err(format!(
                "Строгий режим требует датчики {}. Включите WMI LibreHardwareMonitor или OpenHardwareMonitor. Для GPU нужны показания со всех видеокарт. Нагрузка не запущена.",
                self.groups.join(" и ")
            ));
        }
        // A missing clock interrupts a sequence of consecutive dips.
        for (parent, trend) in &mut self.clocks {
            if !clocks.contains_key(parent) {
                trend.drop_samples = 0;
            }
        }
        for (parent, mhz) in clocks {
            self.clocks
                .entry(parent.clone())
                .or_default()
                .sample(mhz, busy.contains(parent));
        }
        Ok(())
    }
    fn summary(&self) -> String {
        let mut lines = vec![format!(
            "Контроль нагрева · порог {} °C · WMI",
            self.policy.cutoff
        )];
        for name in self.groups {
            if let Some(t) = self.peaks.get(*name) {
                lines.push(format!("{name} · пик {t:.1} °C"));
            } else {
                lines.push(format!(
                    "{name} · датчик недоступен, автостоп по этому компоненту не работал."
                ));
            }
        }
        if !self.covered && self.groups.contains(&"GPU") {
            lines.push("Температура выбранной карты не подтверждена.".into());
        }
        if self.groups.contains(&"GPU") {
            lines.push("Показания GPU относятся ко всем доступным картам. Отдельный датчик VRAM не гарантирован.".into());
        }
        for (id, t) in &self.clocks {
            lines.push(format!("{id} · пик {:.0} МГц", t.peak));
            if t.flagged {
                lines.push("Частота упала более чем на 20% под высокой нагрузкой в двух замерах подряд. Возможен троттлинг. Проверьте нагрев и лимиты питания.".into());
            }
        }
        if self.clocks.is_empty() {
            lines.push("Частоты недоступны. Оценить троттлинг нельзя.".into());
        }
        lines.join("\n")
    }
}

#[cfg(windows)]
pub(super) fn detect(ctx: &Context) -> Vec<u16> {
    super::probe::Probe::start(ctx)
        .map(|(_, data)| data.types)
        .unwrap_or_default()
}
#[cfg(not(windows))]
pub(super) fn detect(_: &Context) -> Vec<u16> {
    Vec::new()
}

pub(crate) fn guarded(
    ctx: &Context,
    groups: &[&str],
    gpu_count: usize,
    policy: Policy,
    task: impl FnOnce(&Context, &[u16], Display) -> Report,
) -> Report {
    check(ctx)?;
    #[cfg(windows)]
    let (probe, initial) = match super::probe::Probe::start(ctx) {
        Ok((probe, frame)) => (Some(probe), frame),
        Err(e) if policy.strict => return Err(e),
        Err(_) => (None, Frame::default()),
    };
    #[cfg(not(windows))]
    let initial = Frame::default();
    check(ctx)?;
    let mut watch = Watch::new(groups, policy);
    watch.observe(&initial, gpu_count)?;
    #[cfg(windows)]
    if let Some(probe) = probe
        && !initial.rows.is_empty()
    {
        use std::{
            sync::atomic::{AtomicBool, Ordering},
            time::{Duration, Instant},
        };
        let local = Context {
            data: ctx.data.clone(),
            bundle: ctx.bundle.clone(),
            confirmed: ctx.confirmed,
            cancel: Default::default(),
        };
        let display = watch.display.clone();
        let done = AtomicBool::new(false);
        let result = std::thread::scope(|scope| -> Report {
            let done = &done;
            let load = &local;
            let monitor = &mut watch;
            let watcher = std::thread::Builder::new()
                .name("x2-thermal".into())
                .spawn_scoped(scope, move || -> Checked<()> {
                    let mut last = Instant::now();
                    super::stop_on_failure(load, || {
                        while !done.load(Ordering::Acquire) {
                            check(ctx)?;
                            if last.elapsed() > Duration::from_secs(3) {
                                return Err(
                                    "Датчики не обновлялись 3 секунды. Нагрузка прекращена.".into(),
                                );
                            }
                            if let Some(frame) = probe.next()? {
                                monitor.observe(&frame, gpu_count)?;
                                last = Instant::now();
                            }
                        }
                        Ok(())
                    })
                })
                .map_err(|_| "Не удалось запустить контроль нагрева.")?;
            struct Finish<'a>(&'a AtomicBool);
            impl Drop for Finish<'_> {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::Release)
                }
            }
            let finish = Finish(done);
            let result = task(&local, &initial.types, display);
            drop(finish);
            watcher.join().map_err(|_| "Сбор датчиков прерван.")??;
            check(ctx)?;
            result
        })?;
        return Ok(format!("{result}\n{}", watch.summary()));
    }
    let report = task(ctx, &initial.types, watch.display.clone())?;
    check(ctx)?;
    Ok(format!("{report}\n{}", watch.summary()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sensor(group: &str, id: &str, temp: f64) -> Reading {
        Reading {
            group: group.into(),
            parent: group.into(),
            id: id.into(),
            kind: "temp".into(),
            name: id.into(),
            value: temp,
        }
    }
    fn frame(rows: Vec<Reading>) -> Frame {
        Frame {
            types: vec![],
            rows,
        }
    }
    #[test]
    fn spd_limits_do_not_count_as_measurements() {
        let mut watch = Watch::new(&["RAM"], parameters("@55!", false).unwrap().1);
        let mut data = frame(vec![
            sensor("RAM", "Thermal Sensor Critical High Limit", 85.),
            sensor("RAM", "Temperature Sensor Resolution", 0.25),
            sensor("RAM", "Thermal Sensor Low Limit", 0.),
            sensor("RAM", "Thermal Sensor High Limit", 55.),
            sensor("RAM", "Thermal Sensor Critical Low Limit", 0.),
        ]);
        assert!(watch.observe(&data, 0).unwrap_err().contains("Строгий"));
        data.rows.push(sensor("RAM", "DIMM #1", 42.));
        watch.observe(&data, 0).unwrap();
        assert_eq!(watch.display.label(), "42/55 °C");
        data.rows.last_mut().unwrap().value = 55.;
        assert!(
            watch
                .observe(&data, 0)
                .unwrap_err()
                .contains("Термоостановка")
        );
    }
    #[test]
    fn unused_ccd_does_not_mask_a_lost_sensor() {
        let mut watch = Watch::new(&["CPU"], parameters("@80!", false).unwrap().1);
        let mut ccd = sensor("CPU", "L3 (CCD2)", 0.);
        ccd.parent = "/amdcpu/0".into();
        let mut data = frame(vec![sensor("CPU", "Package", 55.), ccd]);
        watch.observe(&data, 0).unwrap();
        data.rows[1].value = 60.;
        watch.observe(&data, 0).unwrap();
        data.rows[1].value = 0.;
        assert!(watch.observe(&data, 0).unwrap_err().contains("Потерян"));
    }
    #[test]
    fn threshold_is_optional_and_bounded() {
        assert_eq!(
            parameters("10|16", false).unwrap(),
            (
                "10|16",
                Policy {
                    cutoff: 85,
                    strict: false
                }
            )
        );
        assert_eq!(
            parameters("10|16@80!", false).unwrap(),
            (
                "10|16",
                Policy {
                    cutoff: 80,
                    strict: true
                }
            )
        );
        assert!(parameters("1|5@95", true).unwrap().1.strict);
        for bad in ["@", "@85!!", "@93@50", "@+80", "@96", "@49", "@82.3", "@a"] {
            assert!(parameters(bad, false).is_err())
        }
    }
    #[test]
    fn optional_start_still_stops_if_sensor_drops_or_overheats() {
        let mut watch = Watch::new(&["CPU"], parameters("", false).unwrap().1);
        watch.observe(&frame(vec![]), 0).unwrap();
        assert!(watch.summary().contains("недоступен"));
        watch
            .observe(&frame(vec![sensor("CPU", "pkg", 75.0)]), 0)
            .unwrap();
        assert!(watch.summary().contains("75.0"));
        assert_eq!(watch.display.label(), "75/85 °C");
        assert!(
            watch
                .observe(&frame(vec![sensor("CPU", "core", 55.0)]), 0)
                .is_err()
        );
        for v in [f64::NAN, -12.0, 0.0, 85.0, 151.0] {
            assert!(
                watch
                    .observe(&frame(vec![sensor("CPU", "pkg", v)]), 0)
                    .is_err()
            );
        }
    }
    #[test]
    fn combined_demands_each_device_and_rejects_other_sources() {
        let policy = parameters("", true).unwrap().1;
        let mut watch = Watch::new(&["CPU", "GPU"], policy);
        let mut initial = frame(vec![
            sensor("CPU", "cpu0", 71.0),
            sensor("RAM", "ram0", 45.0),
        ]);
        assert!(watch.observe(&initial, 1).is_err());
        initial.rows.push(sensor("GPU", "gpu0", 65.0));
        initial.rows.push(sensor("GPU", "gpu0-hotspot", 81.0));
        assert!(watch.observe(&initial, 2).is_err());
        watch.observe(&initial, 1).unwrap();
        assert!(watch.summary().contains("81.0"));
        initial.rows.pop();
        assert!(watch.observe(&initial, 1).is_err());
    }
    #[test]
    fn sensor_identity_includes_device_even_if_ids_collide() {
        let policy = parameters("", false).unwrap().1;
        let mut watch = Watch::new(&["GPU"], policy);
        let mut a = sensor("GPU", "core", 75.0);
        let mut b = sensor("GPU", "core", 70.0);
        a.parent = "card-1".into();
        b.parent = "card-2".into();
        let mut both = frame(vec![a, b]);
        watch.observe(&both, 2).unwrap();
        assert!(watch.covered);
        both.rows.remove(0);
        assert!(watch.observe(&both, 2).unwrap_err().contains("Потерян"));
    }

    #[test]
    fn missing_frequency_interrupts_throttle_streak() {
        let mut watch = Watch::new(&["CPU"], parameters("", false).unwrap().1);
        for clock in [Some(4000.), Some(2900.), None, Some(2900.)] {
            let mut rows = vec![sensor("CPU", "temp", 65.0)];
            let mut load = sensor("CPU", "util", 96.);
            load.kind = "load".into();
            rows.push(load);
            if let Some(mhz) = clock {
                let mut value = sensor("CPU", "clock", mhz);
                value.kind = "clock".into();
                rows.push(value);
            }
            watch.observe(&frame(rows), 0).unwrap();
        }
        assert!(!watch.clocks["CPU"].flagged);
        assert_eq!(watch.clocks["CPU"].drop_samples, 1);
    }

    #[test]
    fn throttling_heuristic_ignores_idle_and_short_dips() {
        let mut trend = Trend::default();
        for (freq, active) in [(4000., true), (2000., true), (500., false), (3000., true)] {
            trend.sample(freq, active);
            assert!(!trend.flagged);
        }
        trend.sample(3000., true);
        assert!(trend.flagged);
    }
}
