use super::{Checked, Context, Session, check};
use std::time::{Duration, Instant};

const MIB: usize = 1024 * 1024;
const WORD: usize = std::mem::size_of::<u64>();
const CHUNK: usize = 64 * 1024 / WORD;
const MIN: usize = 16;
const MAX: usize = 1024;
const DEFAULT: usize = 128;
const COMMIT_RESERVE: u64 = 512;

// Values are rounded down to whole MiB. Windows reports both system and process limits.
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
    fn maximum(self) -> usize {
        (self.free / 4)
            .min(self.free.saturating_sub(self.reserve()))
            .min(self.commit.saturating_sub(COMMIT_RESERVE))
            .min(self.virtual_free.saturating_sub(COMMIT_RESERVE))
            .min(MAX as u64) as usize
    }
    fn safe(self) -> bool {
        self.free >= self.reserve()
            && self.commit >= COMMIT_RESERVE
            && self.virtual_free >= COMMIT_RESERVE
    }
    pub(super) fn choose(self, requested: Option<usize>) -> Checked<usize> {
        self.choose_preset(requested, DEFAULT)
    }
    pub(super) fn choose_preset(self, requested: Option<usize>, preset: usize) -> Checked<usize> {
        validate(requested)?;
        let limit = self.maximum();
        if limit < MIN {
            return Err(format!(
                "Недостаточно свободной памяти. {} Закройте лишние программы и повторите.",
                self.summary()
            ));
        }
        let mib = requested.unwrap_or(preset.min(limit));
        if mib > limit {
            return Err(format!(
                "Указано {mib} МиБ. {} Уменьшите объём.",
                self.summary()
            ));
        }
        Ok(mib)
    }
    pub(super) fn summary(self) -> String {
        format!(
            "Доступно {} МиБ физической памяти. Резерв {} МиБ. Текущий предел теста {} МиБ.",
            self.free,
            self.reserve(),
            self.maximum()
        )
    }
}
pub(super) fn validate(request: Option<usize>) -> Checked<()> {
    if request.is_some_and(|n| !(MIN..=MAX).contains(&n)) {
        return Err("Выберите от 16 до 1024 МиБ RAM.".into());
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

const PATTERNS: usize = 6;
fn pattern(pass: usize, index: usize) -> u64 {
    let seed = (pass / PATTERNS) as u64;
    let address = || {
        (index as u64)
            .wrapping_mul(0x9e3779b97f4a7c15)
            .rotate_left(17)
            ^ seed
    };
    match pass % PATTERNS {
        0 => address(),
        1 => !address(),
        2 => 0xaaaaaaaaaaaaaaaa,
        3 => 0x5555555555555555,
        4 => 0,
        _ => u64::MAX,
    }
}

fn write_chunk(chunk: &mut [u64], pass: usize, base: usize) {
    if pass % PATTERNS >= 2 {
        chunk.fill(pattern(pass, 0));
    } else {
        for (i, word) in chunk.iter_mut().enumerate() {
            *word = pattern(pass, base + i);
        }
    }
}

fn verify_chunk(chunk: &[u64], pass: usize, base: usize) -> Checked<()> {
    for (i, word) in chunk.iter().enumerate() {
        // SAFETY: word references an initialized element of the owned buffer. A volatile
        // read prevents optimization of a complete write/read cycle, but cannot bypass caches.
        let actual = unsafe { std::ptr::read_volatile(word) };
        let expected = pattern(pass, base + i);
        if actual != expected {
            return Err(format!(
                "RAM · проход {}, смещение {} байт внутри тестового буфера. Отличающихся битов: {}. Обнаружено расхождение, проверка остановлена. Повторите при штатных частотах и проверьте память средствами Windows. По этой ошибке нельзя определить неисправный модуль.",
                pass + 1,
                (base + i) * WORD,
                (actual ^ expected).count_ones()
            ));
        }
    }
    Ok(())
}

struct Guard<'a> {
    ctx: &'a Context,
    session: &'a Session,
    last: Instant,
}
impl Guard<'_> {
    fn proceed(&mut self, growing: bool) -> Checked<bool> {
        check(self.ctx)?;
        if self.session.expired() {
            return Ok(false);
        }
        if growing || self.last.elapsed() >= Duration::from_millis(150) {
            if !memory()?.safe() {
                return Err(
                    "Проверка RAM остановлена из-за нехватки свободной памяти. Буфер освобождён."
                        .into(),
                );
            }
            self.last = Instant::now();
        }
        Ok(true)
    }
}

pub(super) fn run(
    mib: usize,
    initial: Memory,
    session: &Session,
    ctx: &Context,
) -> Checked<(String, u64)> {
    check(ctx)?;
    // Recheck headroom just before reserving; the UI's earlier estimate may be stale.
    memory()?.choose(Some(mib))?;
    let len = mib * MIB / WORD;
    let mut buf = Vec::<u64>::new();
    buf.try_reserve_exact(len)
        .map_err(|_| format!("Не удалось выделить {mib} МиБ для проверки RAM."))?;
    if !memory()?.safe() {
        return Err("После выделения недостаточно резерва. Проверка RAM остановлена.".into());
    }
    let mut guard = Guard {
        ctx,
        session,
        last: Instant::now(),
    };
    let mut pass = 0usize;
    let mut checked = 0u64;
    'passes: loop {
        session.phase(pass + 1, "запись");
        for base in (0..len).step_by(CHUNK) {
            // Touching new pages can consume physical memory much faster than the periodic poll.
            let growing = pass == 0 && base % (16 * MIB / WORD) == 0;
            if !guard.proceed(growing)? {
                break 'passes;
            }
            let end = (base + CHUNK).min(len);
            if buf.len() < end {
                buf.resize(end, 0);
            }
            write_chunk(&mut buf[base..end], pass, base);
        }
        session.phase(pass + 1, "сверка");
        for (i, chunk) in buf.chunks(CHUNK).enumerate() {
            if !guard.proceed(false)? {
                break 'passes;
            }
            verify_chunk(chunk, pass, i * CHUNK)?;
            checked += (chunk.len() * WORD) as u64;
        }
        pass += 1;
    }
    drop(buf);
    check(ctx)?;
    let checked = checked / MIB as u64;
    let text = format!(
        "RAM · {:.2} с · буфер {mib} МиБ · полных проходов {pass}\nПроверено с учётом повторений: {checked} МиБ. Шаблонов полностью проверено: {} из {PATTERNS}. Резерв {} МиБ.",
        session.start.elapsed().as_secs_f64(),
        pass.min(PATTERNS),
        initial.reserve()
    );
    if pass == 0 {
        return Err(format!(
            "{text}\nПолный проход не завершён. Уменьшите буфер или увеличьте время."
        ));
    }
    Ok((
        format!(
            "{text}\nВ проверенных данных расхождений нет. Измеряется только выделенный буфер процесса. Windows может использовать кэш и подкачку. Для проверки всей физической памяти нужна отдельная диагностика."
        ),
        pass as u64,
    ))
}

pub(super) fn smoke(ctx: &Context, session: &Session) -> Checked<()> {
    let mut data = vec![0u64; CHUNK];
    for pass in 0..PATTERNS {
        check(ctx)?;
        if session.expired() {
            return Err("Время самопроверки RAM истекло.".into());
        }
        write_chunk(&mut data, pass, 0);
        verify_chunk(&data, pass, 0)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn memory_reserves_and_explicit_limits() {
        let plenty = Memory {
            total: 16384,
            free: 8192,
            commit: 8192,
            virtual_free: 8192,
        };
        assert_eq!(plenty.reserve(), 2048);
        assert_eq!(plenty.choose(None), Ok(128));
        assert_eq!(plenty.choose(Some(1024)), Ok(1024));
        for n in [0, 15, 1025, usize::MAX] {
            assert!(plenty.choose(Some(n)).is_err());
        }
        let near = Memory {
            free: 2080,
            ..plenty
        };
        assert_eq!(near.choose(None), Ok(32));
        for preset in [64, 128, 256] {
            assert_eq!(near.choose_preset(None, preset), Ok(32));
            assert_eq!(plenty.choose_preset(None, preset), Ok(preset));
            assert_eq!(plenty.choose_preset(Some(512), preset), Ok(512));
        }
        assert!(near.choose(Some(33)).is_err());
        let quarter = Memory {
            total: 4096,
            free: 2000,
            ..plenty
        };
        assert_eq!(quarter.maximum(), 500);
        for low in [
            Memory {
                free: 512,
                ..plenty
            },
            Memory {
                commit: 511,
                ..plenty
            },
            Memory {
                virtual_free: 511,
                ..plenty
            },
        ] {
            assert!(!low.safe() && low.choose(None).is_err());
        }
    }
    #[test]
    fn detects_corrupted_bits_and_swapped_words() {
        let mut data = [0; 32];
        for pass in 0..PATTERNS {
            write_chunk(&mut data, pass, CHUNK);
            verify_chunk(&data, pass, CHUNK).unwrap();
            data[7] ^= 1 << 31;
            let error = verify_chunk(&data, pass, CHUNK).unwrap_err();
            assert!(error.contains("65592") && error.contains("битов: 1"));
        }
        write_chunk(&mut data, 0, 0);
        data.swap(0, 1);
        assert!(verify_chunk(&data, 0, 0).is_err());
    }
}
