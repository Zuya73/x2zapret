//! The list and the two-column browser share one selection and result order.
//! Columns fill from top to bottom so Down/Up work while typing in the EDIT.
use super::*;

fn split_page(visible: usize) -> usize {
    visible.div_ceil(2).max(1)
}
fn across(index: usize, visible: usize, right: bool) -> Option<usize> {
    let step = split_page(visible);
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
impl App {
    pub(super) fn is_grid(&self) -> bool {
        self.page == "Tools" && self.layout.dense
    }
    pub(super) fn grid_cell(&self, x: i32, y: i32, width: i32, i: usize, total: usize) -> Area {
        let lines = split_page(self.rows().min(total.saturating_sub(self.offset)));
        let col = i / lines;
        let left = (width - 8) / 2;
        let (x, width) = if col == 0 {
            (x, left)
        } else {
            (x + left + 8, width - left - 8)
        };
        Area(x, y + (i % lines) as i32 * 51, width, 46)
    }
    pub(super) fn grid_neighbor(&self, right: bool) -> Option<usize> {
        let visible = self.rows().min(self.count().saturating_sub(self.offset));
        across(self.cursor.checked_sub(self.offset)?, visible, right).map(|pos| pos + self.offset)
    }
    pub(super) fn tool_star(&self, c: &mut Canvas, area: Area, id: &'static str) {
        let starred = self.layout.favorites.iter().any(|entry| entry == id);
        let Style {
            card,
            ink,
            muted,
            raised,
            ..
        } = c.style;
        c.hit(area, Cmd::Star(id));
        if c.heat > 0. {
            let fill = draw::blend(card, raised, c.heat);
            c.panel(area, 8, fill, fill);
        }
        let color = if starred {
            ink
        } else {
            draw::blend(muted, ink, c.heat)
        };
        c.text(
            area,
            if starred { "\u{e735}" } else { "\u{e734}" },
            16,
            color,
            10,
        );
    }
    pub(super) fn jump_control(&self, c: &mut Canvas) {
        let Style {
            ink,
            muted,
            card,
            line,
            raised,
            ..
        } = c.style;
        let a = if self.layout.narrow {
            Area(15, 392, 42, 36)
        } else {
            Area(12, 416, self.side() - 24, 40)
        };
        c.hit(a, Cmd::Jump);
        let fill = draw::blend(card, raised, c.heat);
        c.panel(a, 10, fill, draw::blend(line, muted, c.heat));
        c.text(
            Area(a.0 + if self.layout.narrow { 5 } else { 6 }, a.1, 32, a.3),
            "\u{e712}",
            17,
            ink,
            10,
        );
        if !self.layout.narrow {
            c.text(Area(a.0 + 37, a.1, 109, a.3), "Быстрый доступ", 13, ink, 17);
            c.text(Area(a.0 + 145, a.1, 43, a.3), "Ctrl J", 12, muted, 2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sideways_never_skips_a_page_or_opens_a_missing_result() {
        for n in 0..=45 {
            let size = split_page(n);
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
}
