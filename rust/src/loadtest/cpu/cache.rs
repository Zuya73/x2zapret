//! Alternate a 32 KiB hot buffer with a 2 MiB working set. Validation of the
//! large set visits pages in a permutation after the complete write sweep.
//! No cache flushing or assumptions about a particular cache topology.
use super::Checked;

const WORDS: usize = 32 * 1024 / size_of::<u64>();
const BLOCKS: usize = 64;
const STEP: u64 = 0x9E37_79B9_7F4A_7C15;

fn write(block: &mut [u64], start: u64) {
    let mut value = start;
    for slot in block {
        *slot = value;
        value = value.wrapping_add(STEP);
    }
}

fn verify(block: &[u64], start: u64, page: usize, label: &str) -> Checked<()> {
    for (i, word) in block.iter().enumerate() {
        // SAFETY: word points into an initialized, exclusively owned buffer.
        // Force a real read while allowing normal caching by the processor.
        let actual = unsafe { std::ptr::read_volatile(word) };
        let expected = start.wrapping_add((i as u64).wrapping_mul(STEP));
        if actual != expected {
            return Err(format!(
                "{label} · смещение {} байт · отличающихся битов {}",
                (page * WORDS + i) * size_of::<u64>(),
                (actual ^ expected).count_ones()
            ));
        }
    }
    Ok(())
}

pub(super) const STEPS: u64 = 3 * BLOCKS as u64;
pub(super) fn phase(step: u64) -> (usize, &'static str) {
    let label = match (step % STEPS) as usize / BLOCKS {
        0 => "32 КиБ",
        1 => "2 МиБ · запись",
        _ => "2 МиБ · сверка",
    };
    (1 + (step / STEPS) as usize, label)
}

pub(super) struct Buffer {
    data: Vec<u64>,
    seed: u64,
}

impl Buffer {
    pub(super) fn new(id: usize) -> Checked<Self> {
        let mut data = Vec::new();
        data.try_reserve_exact(WORDS * BLOCKS).map_err(|_| {
            format!(
                "Поток {} · не удалось выделить 2 МиБ для проверки кэша.",
                id + 1
            )
        })?;
        data.resize(WORDS * BLOCKS, 0);
        Ok(Self {
            data,
            seed: ((id as u64) + 1) << 56,
        })
    }

    // One bounded step per cancellation check. A write-only step earns no
    // throughput credit. Advance the step on a mismatch as well, so continue
    // mode moves on instead of repeatedly reporting the same bad word.
    pub(super) fn step(&mut self, step: u64) -> Checked<u64> {
        let cycle = step / STEPS;
        let offset = (step % STEPS) as usize;
        let seed = self.seed ^ cycle.wrapping_mul(0xD134_2543_DE82_EF95);
        if offset < BLOCKS {
            let key = seed ^ (offset as u64).rotate_right(17);
            let block = &mut self.data[..WORDS];
            write(block, key);
            verify(block, key, 0, "32 КиБ")?;
            return Ok(1);
        }
        let writing = offset < 2 * BLOCKS;
        // 17 and 64 are coprime. Every page is verified exactly once.
        let page = if writing {
            offset - BLOCKS
        } else {
            (offset * 17) % BLOCKS
        };
        let key = (!seed).wrapping_add(((page * WORDS) as u64).wrapping_mul(STEP));
        let block = &mut self.data[page * WORDS..(page + 1) * WORDS];
        if writing {
            write(block, key);
            Ok(0)
        } else {
            verify(block, key, page, "2 МиБ")?;
            Ok(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_buffer_detects_one_bit_and_reports_offset() {
        let mut data = vec![0; WORDS];
        write(&mut data, u64::MAX);
        verify(&data, u64::MAX, 0, "32 КиБ").unwrap();
        data[8] ^= 0x100;
        let msg = verify(&data, u64::MAX, 0, "32 КиБ").unwrap_err();
        assert!(msg.contains("64 байт") && msg.contains("битов 1"));
    }
    #[test]
    fn large_set_checks_every_page_even_after_mismatches() {
        let mut cache = Buffer::new(1).unwrap();
        for step in 0..2 * BLOCKS {
            assert_eq!(cache.step(step as u64).unwrap(), u64::from(step < BLOCKS));
        }
        // Corrupt every page. All offsets must be visited exactly once.
        for block in cache.data.chunks_mut(WORDS) {
            block[0] ^= 1;
        }
        let mut locations = std::collections::BTreeSet::new();
        for step in 2 * BLOCKS..3 * BLOCKS {
            let msg = cache.step(step as u64).unwrap_err();
            assert!(msg.contains("2 МиБ") && locations.insert(msg));
        }
        assert_eq!(locations.len(), BLOCKS);
        let completed: u64 = (3 * BLOCKS..6 * BLOCKS)
            .map(|step| cache.step(step as u64).unwrap())
            .sum();
        assert_eq!(completed, 128);
    }
    #[test]
    fn per_worker_and_per_pass_patterns_are_distinct() {
        let mut first = Buffer::new(0).unwrap();
        let mut second = Buffer::new(7).unwrap();
        first.step(0).unwrap();
        second.step(0).unwrap();
        assert_ne!(first.data[0], second.data[0]);
        let old = first.data[0];
        first.step((3 * BLOCKS) as u64).unwrap();
        assert_ne!(old, first.data[0]);
    }
}
