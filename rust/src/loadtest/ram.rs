//! Timed RAM checks. Profiles describe workload and sizing only. DDR generation
//! never changes test coverage, controller settings or memory timings.
mod engine;
mod patterns;
#[cfg(test)]
mod tests;

use super::{Checked, Context, Session, check};
use engine::Control;
use patterns::{Fault, Pattern, SUITE, Test};

const MIB: usize = 1024 * 1024;
const WORD: usize = size_of::<u64>();
const CHUNK: usize = 64 * 1024 / WORD;
const MIN: usize = 16;
const MAX: usize = 32 * 1024;
const COMMIT_RESERVE: u64 = 512;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Plan {
    Quick,
    Balanced,
    Extreme,
    Long,
}

impl Plan {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Quick => "Quick",
            Self::Balanced => "Balanced",
            Self::Extreme => "Extreme",
            Self::Long => "Long",
        }
    }
    fn suite(self) -> &'static [Pattern] {
        &SUITE[..match self {
            Self::Quick => 6,
            Self::Balanced => 12,
            Self::Extreme => 18,
            Self::Long => 20,
        }]
    }
    fn threads(self, logical: usize, mib: usize) -> usize {
        let cap = match self {
            Self::Quick => 2,
            Self::Balanced => 4,
            Self::Extreme | Self::Long => 8,
        };
        logical.saturating_sub(1).min(mib / 8).clamp(1, cap)
    }
    fn maximum(self) -> usize {
        if self == Self::Quick { 1024 } else { MAX }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Memory {
    total: u64,
    free: u64,
    commit: u64,
    virtual_free: u64,
}
impl Memory {
    fn reserve(self) -> u64 {
        (self.total / 8).max(1024)
    }
    fn maximum(self, plan: Plan) -> usize {
        let cap = if plan == Plan::Quick {
            self.free / 4
        } else {
            self.free
        };
        cap.min(self.free.saturating_sub(self.reserve()))
            .min(self.commit.saturating_sub(COMMIT_RESERVE))
            .min(self.virtual_free.saturating_sub(COMMIT_RESERVE))
            .min(plan.maximum() as u64) as usize
    }
    fn safe(self) -> bool {
        self.free >= self.reserve()
            && self.commit >= COMMIT_RESERVE
            && self.virtual_free >= COMMIT_RESERVE
    }
    pub(super) fn choose_plan(
        self,
        requested: Option<usize>,
        preset: usize,
        plan: Plan,
    ) -> Checked<usize> {
        validate(requested, plan)?;
        let limit = self.maximum(plan);
        if limit < MIN {
            return Err(format!(
                "Недостаточно свободной памяти. {} Закройте лишние программы и повторите.",
                self.summary()
            ));
        }
        let default = match plan {
            Plan::Quick => preset as u64,
            Plan::Balanced => self.free / 2,
            Plan::Extreme => self.free.saturating_mul(3) / 4,
            Plan::Long => self.free.saturating_mul(2) / 3,
        };
        let mib = requested.unwrap_or(default.clamp(MIN as u64, limit as u64) as usize);
        if mib > limit {
            return Err(format!(
                "Указано {mib} МиБ. Для {} сейчас доступно до {limit} МиБ. Уменьшите объём.",
                plan.name()
            ));
        }
        Ok(mib)
    }
    pub(super) fn summary(self) -> String {
        format!(
            "Доступно {} МиБ физической памяти. Резерв {} МиБ. Текущий предел Quick {} МиБ, остальных профилей {} МиБ.",
            self.free,
            self.reserve(),
            self.maximum(Plan::Quick),
            self.maximum(Plan::Extreme)
        )
    }
}

pub(super) fn validate(request: Option<usize>, plan: Plan) -> Checked<()> {
    if request.is_some_and(|n| !(MIN..=plan.maximum()).contains(&n)) {
        return Err(format!(
            "Для {} выберите от {MIN} до {} МиБ RAM.",
            plan.name(),
            plan.maximum()
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub(super) fn memory() -> Checked<Memory> {
    #[repr(C)]
    #[derive(Default)]
    struct Status {
        length: u32,
        load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page: u64,
        avail_page: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended: u64,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut Status) -> i32;
    }
    let mut m = Status {
        length: std::mem::size_of::<Status>() as u32,
        ..Default::default()
    };
    // SAFETY: Status mirrors MEMORYSTATUSEX, is initialized and exclusively borrowed until return.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0
        || m.total_phys == 0
        || m.avail_phys > m.total_phys
    {
        return Err("Windows не сообщила доступный объём памяти. Тест RAM заблокирован.".into());
    }
    let mib = MIB as u64;
    Ok(Memory {
        total: m.total_phys / mib,
        free: m.avail_phys / mib,
        commit: m.avail_page / mib,
        virtual_free: m.avail_virtual / mib,
    })
}
#[cfg(not(windows))]
pub(super) fn memory() -> Checked<Memory> {
    Err("Проверка доступной памяти поддерживается только в Windows.".into())
}

struct Live<'a> {
    ctx: &'a Context,
    session: &'a Session,
}
impl Control for Live<'_> {
    fn active(&self) -> Checked<bool> {
        check(self.ctx)?;
        Ok(!self.session.expired() && !self.session.errors.stopped())
    }
    fn headroom(&self) -> Checked<()> {
        if !memory()?.safe() {
            return Err(
                "Проверка RAM остановлена из-за нехватки свободной памяти. Буфер освобождён."
                    .into(),
            );
        }
        Ok(())
    }
    fn phase(&self, pass: usize, name: &'static str) {
        self.session.phase(pass, name);
    }
    fn mismatch(&self, fault: Fault, test: Test, number: usize) -> Checked<()> {
        self.session.errors.mismatch(fault.message(test, number))
    }
}

fn allocate(mib: usize, live: &impl Control) -> Checked<Vec<u64>> {
    let len = mib.checked_mul(MIB).ok_or("Недопустимый размер RAM.")? / WORD;
    let mut data = Vec::new();
    data.try_reserve_exact(len)
        .map_err(|_| format!("Не удалось выделить {mib} МиБ RAM. Уменьшите объём."))?;
    // Commit may already have changed at reservation. Check physical headroom
    // repeatedly during first touch, before entering the parallel phases.
    while data.len() < len {
        if !live.active()? {
            return Err("Время истекло при подготовке памяти. Сверено 0 МиБ. Уменьшите буфер или увеличьте время.".into());
        }
        live.headroom()?;
        data.resize((data.len() + 8 * MIB / WORD).min(len), 0);
    }
    live.headroom()?;
    Ok(data)
}

fn translate(indices: &[usize]) -> Checked<Vec<Pattern>> {
    if indices.is_empty() {
        return Err("Пустая последовательность тестов RAM.".into());
    }
    indices
        .iter()
        .map(|&index| {
            SUITE
                .get(index)
                .copied()
                .ok_or_else(|| "Неизвестный тест RAM.".to_owned())
        })
        .collect()
}

pub(super) struct Measurement {
    pub text: String,
    pub passes: u64,
    pub workers: usize,
    pub elapsed: std::time::Duration,
    pub reached_cycles: bool,
}

pub(super) fn run(
    mib: usize,
    initial: Memory,
    session: &Session,
    ctx: &Context,
    plan: Plan,
) -> Checked<Measurement> {
    check(ctx)?;
    let custom;
    let (plan, label, suite, cycles) = if let Some(seq) = session.custom.as_ref() {
        custom = translate(&seq.patterns)?;
        (
            Plan::Balanced,
            "Пользовательская последовательность",
            custom.as_slice(),
            seq.cycles,
        )
    } else {
        (plan, plan.name(), plan.suite(), 0)
    };
    memory()?.choose_plan(Some(mib), mib, plan)?;
    let count = plan.threads(super::cpu::available(), mib);
    let live = Live { ctx, session };
    let mut data = allocate(mib, &live)?;
    if let Ok(mut active) = super::ACTIVE.lock()
        && let Some(s) = active.as_mut()
    {
        s.steps = suite.len();
    }
    let progress = engine::exercise(&mut data, suite, cycles, count, &live)?;
    let elapsed = session.start.elapsed();
    drop(data);
    check(ctx)?;
    let checked = progress.words as f64 * WORD as f64 / MIB as f64;
    let passes = progress.passes;
    let total = suite.len();
    let mut text = format!(
        "RAM · {} · {:.2} с · буфер {mib} МиБ · потоков {count}\nПолных циклов {} · полных проходов {passes} · тестов в цикле {total}\nПроверено с учётом повторений {checked:.2} МиБ · резерв {} МиБ.",
        label,
        elapsed.as_secs_f64(),
        passes / total,
        initial.reserve()
    );
    if cycles > 0 {
        text.push_str(&format!(
            "\nЗавершено циклов по настройкам · {} из {cycles}.",
            passes / total
        ));
    }
    let partial = progress.words % (mib as u64 * (MIB / WORD) as u64);
    if passes == 0 || !passes.is_multiple_of(total) || partial > 0 {
        text.push_str(&format!(
            "\nНезавершённый цикл · пройдено {} из {total}.",
            passes % total
        ));
        if partial > 0 {
            text.push_str(&format!(
                " Следующий тест · {} · сверено {:.2} из {mib} МиБ.",
                suite[passes % total].name(),
                partial as f64 * WORD as f64 / MIB as f64
            ));
        }
    }
    if passes == 0 {
        return Err(format!(
            "{text}\nПолный проход не завершён. Уменьшите буфер или увеличьте время."
        ));
    }
    if let Some(seq) = &session.custom {
        text += &format!("\n{}", seq.description());
    }
    let errors = session.errors.count();
    if errors == 0 {
        text.push_str("\nВ проверенных данных расхождений нет.");
    } else {
        text.push_str(&format!("\nОбнаружены расхождения · {errors}. Повторите при штатных частотах. По смещению нельзя определить неисправный модуль."));
    }
    text.push_str(" Проверен выделенный буфер процесса. Windows может использовать кэш и подкачку. Для проверки всей физической памяти нужна отдельная диагностика.");
    Ok(Measurement {
        text,
        passes: passes as u64,
        workers: count,
        elapsed,
        reached_cycles: cycles > 0 && passes / total == cycles,
    })
}

pub(super) fn smoke(ctx: &Context, session: &Session) -> Checked<()> {
    let mut data = vec![0u64; CHUNK];
    for (n, pattern) in SUITE.into_iter().enumerate() {
        check(ctx)?;
        if session.expired() {
            return Err("Время самопроверки RAM истекло.".into());
        }
        let test = Test { pattern, cycle: 0 };
        test.fill(&mut data, 0);
        if pattern.modifies() {
            test.transform(&mut data, 0);
        }
        test.verify(&data, 0, |fault| Err(fault.message(test, n + 1)))?;
    }
    Ok(())
}
