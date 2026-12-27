//! Patterns are pure functions of global word index and cycle. Worker count and
//! progress timing therefore have no effect on the expected value of a cell.
use super::{Checked, WORD};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Pattern {
    Address,
    Complement,
    Checker,
    ReverseChecker,
    Zeros,
    Ones,
    Random,
    WalkOne,
    WalkZero,
    Invert,
    Swap,
    Lines,
    Stride,
    Rotate,
    Stripes,
    ReverseRandom,
    Scatter,
    Disturb,
    HoldZero,
    HoldOne,
}
use Pattern::*;

pub(super) const SUITE: [Pattern; 20] = [
    Address,
    Complement,
    Checker,
    ReverseChecker,
    Zeros,
    Ones,
    Random,
    WalkOne,
    WalkZero,
    Invert,
    Swap,
    Lines,
    Stride,
    Rotate,
    Stripes,
    ReverseRandom,
    Scatter,
    Disturb,
    HoldZero,
    HoldOne,
];

impl Pattern {
    pub(super) fn name(self) -> &'static str {
        match self {
            Address => "Адреса",
            Complement => "Обратные адреса",
            Checker => "Шахматный 0xAA",
            ReverseChecker => "Шахматный 0x55",
            Zeros => "Нули",
            Ones => "Единицы",
            Random => "Случайные слова",
            WalkOne => "Бегущая единица",
            WalkZero => "Бегущий ноль",
            Invert => "Инверсия назад",
            Swap => "Обмен блоков",
            Lines => "Строки по 64 Б",
            Stride => "Шаг 257",
            Rotate => "Сдвиг блоков",
            Stripes => "Полосы байтов",
            ReverseRandom => "Обратные слова",
            Scatter => "Разброс битов",
            Disturb => "Соседние слова",
            HoldZero => "Выдержка нулей",
            HoldOne => "Выдержка единиц",
        }
    }
    pub(super) fn modifies(self) -> bool {
        matches!(self, Invert | Swap | Rotate | Disturb)
    }
    pub(super) fn hold(self) -> bool {
        matches!(self, HoldZero | HoldOne)
    }
}

#[derive(Clone, Copy)]
pub(super) struct Test {
    pub pattern: Pattern,
    pub cycle: usize,
}

// Stateless mixer for reproducible data. Use wrapping arithmetic on every build.
fn random(index: u64, cycle: u64) -> u64 {
    let mut x = index.wrapping_add(0x9e3779b97f4a7c15u64.wrapping_mul(cycle.wrapping_add(1)));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

fn address(index: usize, cycle: usize) -> u64 {
    (index as u64)
        .wrapping_mul(0x9e3779b97f4a7c15)
        .rotate_left(17)
        ^ cycle as u64
}

impl Test {
    fn initial(self, index: usize) -> u64 {
        let i = index as u64;
        let c = self.cycle as u64;
        let walk = || 1u64.rotate_left(i.wrapping_add(c) as u32);
        match self.pattern {
            Address => address(index, self.cycle),
            Complement => !address(index, self.cycle),
            Checker => 0xaaaaaaaaaaaaaaaa,
            ReverseChecker => 0x5555555555555555,
            Zeros | HoldZero => 0,
            Ones | HoldOne => u64::MAX,
            WalkOne => walk(),
            WalkZero => !walk(),
            Random | Invert | Swap | Rotate | Stride | Disturb => random(i, c),
            ReverseRandom => !random(i, c),
            Lines => 0u64.wrapping_sub(((i >> 3) ^ c) & 1),
            Stripes => 0x00ff00ff00ff00ffu64.rotate_left(((i ^ c) & 7) as u32),
            Scatter => 1u64.rotate_left(random(i, c) as u32),
        }
    }

    fn expected(self, base: usize, i: usize, len: usize) -> u64 {
        match self.pattern {
            Invert => !self.initial(base + i),
            Swap => self.initial(base + (i + len / 2) % len),
            Rotate => self.initial(base + (i + 67) % len),
            Disturb if !(base + i + self.cycle).is_multiple_of(17) => !self.initial(base + i),
            _ => self.initial(base + i),
        }
    }

    pub(super) fn fill(self, block: &mut [u64], base: usize) {
        match self.pattern {
            Zeros | Ones | Checker | ReverseChecker | HoldZero | HoldOne => {
                block.fill(self.initial(0))
            }
            Address | Complement => {
                let mask = if self.pattern == Complement {
                    u64::MAX
                } else {
                    0
                };
                for (i, word) in block.iter_mut().enumerate() {
                    *word = address(base + i, self.cycle) ^ mask;
                }
            }
            _ => {
                for (i, word) in block.iter_mut().enumerate() {
                    *word = self.initial(base + i);
                }
            }
        }
    }

    // All workers finish the initial fill before any block is transformed. Keep
    // transformations independent from the expected-value code above.
    pub(super) fn transform(self, block: &mut [u64], base: usize) {
        match self.pattern {
            Invert => {
                for w in block.iter_mut().rev() {
                    *w = !read(w);
                }
            }
            Swap => {
                let (left, right) = block.split_at_mut(block.len() / 2);
                left.swap_with_slice(right);
            }
            Rotate => block.rotate_left(67 % block.len()),
            Disturb => {
                for (i, w) in block.iter_mut().enumerate() {
                    if !(base + i + self.cycle).is_multiple_of(17) {
                        *w = !read(w);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn verify(
        self,
        block: &[u64],
        base: usize,
        mut mismatch: impl FnMut(Fault) -> Checked<()>,
    ) -> Checked<()> {
        let mut compare = |i: usize, expected: u64| {
            let actual = read(&block[i]);
            if actual == expected {
                Ok(())
            } else {
                mismatch(Fault {
                    offset: (base + i) * WORD,
                    expected,
                    actual,
                })
            }
        };
        // Choose the fast path once per block for the common Quick suite. The
        // per-word loop is just a volatile load and comparison for constants.
        match self.pattern {
            Zeros | Ones | Checker | ReverseChecker | HoldZero | HoldOne => {
                let expected = self.initial(0);
                for i in 0..block.len() {
                    compare(i, expected)?;
                }
            }
            Address => {
                for i in 0..block.len() {
                    compare(i, address(base + i, self.cycle))?;
                }
            }
            Complement => {
                for i in (0..block.len()).rev() {
                    compare(i, !address(base + i, self.cycle))?;
                }
            }
            _ => {
                for step in 0..block.len() {
                    let i = match self.pattern {
                        // Odd stride traverses every power-of-two slot.
                        Stride if block.len().is_power_of_two() => (step * 257) & (block.len() - 1),
                        ReverseRandom => block.len() - step - 1,
                        _ => step,
                    };
                    compare(i, self.expected(base, i, block.len()))?;
                }
            }
        }
        Ok(())
    }
}

fn read(word: &u64) -> u64 {
    // SAFETY: this worker owns the slice. The read is aligned and initialized.
    // Volatile preserves the actual load. It does not bypass CPU caches.
    unsafe { std::ptr::read_volatile(word) }
}

#[derive(Debug)]
pub(super) struct Fault {
    pub offset: usize,
    pub expected: u64,
    pub actual: u64,
}

impl Fault {
    pub(super) fn message(&self, test: Test, number: usize) -> String {
        format!(
            "RAM · цикл {} · тест {number} ({}) · смещение {} байт внутри буфера · ожидалось 0x{:016X} · получено 0x{:016X} · отличающихся битов: {}",
            test.cycle + 1,
            test.pattern.name(),
            self.offset,
            self.expected,
            self.actual,
            (self.expected ^ self.actual).count_ones()
        )
    }
}
