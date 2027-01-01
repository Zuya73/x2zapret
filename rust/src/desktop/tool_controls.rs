//! The list and the two-column browser share one selection and result order.
//! Columns fill from top to bottom so Down/Up work while typing in the EDIT.
use super::*;

impl App {
    pub(super) fn is_grid(&self) -> bool {
        self.page == "Tools" && self.layout.dense
    }
    pub(super) fn grid_cell(&self, x: i32, y: i32, width: i32, i: usize, total: usize) -> Area {
        let lines = interaction::grid_lines(self.rows().min(total.saturating_sub(self.offset)));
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
        interaction::grid_neighbor(self.cursor, self.offset, visible, right)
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
            Area(15, 360, 42, 36)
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

    pub(super) fn collection_controls(&self, c: &mut Canvas) {
        let Style {
            ink,
            muted,
            raised,
            side,
            ..
        } = c.style;
        for (i, (name, glyph, cmd, count)) in [
            (
                "Избранное",
                "\u{e734}",
                Cmd::Favorites,
                self.layout.favorites.len(),
            ),
            ("Недавние", "\u{e823}", Cmd::Recent, self.nav.recent.len()),
        ]
        .into_iter()
        .enumerate()
        {
            let y = if self.layout.narrow { 401 } else { 464 } + i as i32 * 38;
            let area = Area(12, y, self.side() - 24, 34);
            let selected = self.page == "Tools" && self.category == name;
            c.hit(area, cmd);
            let heat = if selected { 1. } else { c.heat };
            if heat > 0. {
                let fill = draw::blend(side, raised, heat);
                c.panel(area, 9, fill, fill);
            }
            if selected {
                c.panel(Area(12, y + 9, 3, 16), 2, ink, ink);
            }
            let color = draw::blend(muted, ink, heat);
            c.text(Area(20, y, 32, 34), glyph, 16, color, 10);
            if !self.layout.narrow {
                c.text(Area(55, y, 112, 34), name, 14, color, 0);
                c.text(Area(168, y, 32, 34), &count.to_string(), 13, muted, 2);
            }
        }
    }
}
