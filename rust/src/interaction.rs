//! Input and timing policy shared by the Win32 host and headless tests.
pub const HOVER_MS: u64 = 120;
pub fn easing(ms: u64) -> f32 {
    let t = (ms.min(HOVER_MS) as f32) / (HOVER_MS as f32);
    t * t * (3. - 2. * t)
}
pub fn wheel(remaining: &mut i32, delta: i16) -> i32 {
    let total = *remaining + i32::from(delta);
    *remaining = total % 120;
    -(total / 120)
}
pub fn offset(current: usize, steps: i32, rows: usize, len: usize) -> usize {
    let stride = rows.max(1);
    let last = (len.saturating_sub(1) / stride) * stride;
    current
        .saturating_add_signed((steps as isize).saturating_mul(stride as isize))
        .min(last)
}
pub fn tab(current: Option<usize>, count: usize, backward: bool) -> Option<usize> {
    if count == 0 {
        return None;
    }
    Some(match current.filter(|&n| n < count) {
        None if backward => count - 1,
        None => 0,
        Some(0) if backward => count - 1,
        Some(n) if backward => n - 1,
        Some(n) => (n + 1) % count,
    })
}
pub fn grid_lines(visible: usize) -> usize {
    visible.div_ceil(2).max(1)
}
fn across(index: usize, visible: usize, right: bool) -> Option<usize> {
    let step = grid_lines(visible);
    if index >= visible || right != (index < step) {
        return None;
    }
    if right {
        if step == visible {
            None
        } else {
            Some((index + step).min(visible - 1))
        }
    } else {
        index.checked_sub(step)
    }
}
pub fn grid_neighbor(cursor: usize, offset: usize, visible: usize, right: bool) -> Option<usize> {
    let pos = across(cursor.checked_sub(offset)?, visible, right)?;
    offset.checked_add(pos)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_jumps_or_overshoot() {
        assert_eq!(easing(0), 0.);
        assert_eq!(easing(120), 1.);
        assert_eq!(easing(u64::MAX), 1.);
        for t in 0..200 {
            assert!(easing(t) <= easing(t + 1));
        }
    }
    #[test]
    fn touchpad_accumulates_partial_deltas() {
        let mut rest = 0;
        for _ in 0..3 {
            assert_eq!(wheel(&mut rest, 30), 0)
        }
        assert_eq!(wheel(&mut rest, 30), -1);
        assert_eq!(wheel(&mut rest, -240), 2);
        assert_eq!(rest, 0);
    }
    #[test]
    fn pagination_is_bounded_even_for_empty_results() {
        for len in 0..=50 {
            for rows in 1..=16 {
                for steps in [-50, -1, 0, 1, 50] {
                    let n = offset(0, steps, rows, len);
                    assert!(n < len.max(1));
                    assert_eq!(n % rows, 0);
                    assert_eq!(offset(n, -100, rows, len), 0)
                }
            }
        }
    }
    #[test]
    fn focus_roundtrip() {
        for count in 1..80 {
            let mut f = None;
            for i in 0..count {
                f = tab(f, count, false);
                assert_eq!(f, Some(i));
            }
            assert_eq!(tab(f, count, false), Some(0));
            assert_eq!(tab(Some(0), count, true), Some(count - 1));
        }
    }
    #[test]
    fn sideways_never_skips_a_page_or_opens_a_missing_result() {
        for n in 0..=45 {
            let size = grid_lines(n);
            for i in 0..n {
                for right in [true, false] {
                    if let Some(next) = across(i, n, right) {
                        assert!(next < n);
                        assert_ne!(i / size, next / size);
                        assert_eq!(next > i, right);
                    }
                }
            }
            assert_eq!(across(n, n, true), None);
            assert_eq!(across(n, n, false), None);
        }
        assert_eq!(across(0, 1, true), None);
        assert_eq!(across(2, 5, true), Some(4));
        assert_eq!(across(4, 5, false), Some(1));
    }
    #[test]
    fn grid_moves_from_focused_row_within_current_page() {
        for rows in [6, 8, 9, 13] {
            for start in (0..45).step_by(2 * rows) {
                let visible = (45 - start).min(2 * rows);
                let lines = grid_lines(visible);
                for row in 0..visible - lines {
                    let cursor = start + row;
                    let other = cursor + lines;
                    assert_eq!(grid_neighbor(cursor, start, visible, true), Some(other));
                    assert_eq!(grid_neighbor(other, start, visible, false), Some(cursor));
                }
                assert_eq!(grid_neighbor(start + visible, start, visible, false), None);
            }
        }
        assert_eq!(grid_neighbor(0, 8, 8, true), None);
        assert_eq!(grid_neighbor(0, 0, 0, true), None);
    }
}
