use super::*;
use frame::BUTTON_WIDTH;

// The body keeps its original logical coordinates, including native child edits.
// Only the host translates between body and client space.
fn button(width: i32, (x, y): (i32, i32)) -> Option<usize> {
    let start = width - 3 * BUTTON_WIDTH;
    ((-BAR..0).contains(&y) && (start..width).contains(&x))
        .then(|| ((x - start) / BUTTON_WIDTH) as usize)
}

impl App {
    pub(super) fn caption_at(&self, p: (i32, i32)) -> Option<usize> {
        button(self.w, p)
    }
    pub(super) unsafe fn redraw_caption(&self) {
        InvalidateRect(
            self.hwnd,
            &Area(self.w - 3 * BUTTON_WIDTH, 0, 3 * BUTTON_WIDTH, BAR).rect(1.),
            0,
        );
    }
    pub(super) unsafe fn move_pointer(&mut self, p: (i32, i32)) {
        if self.caption_at(p) != self.caption_at(self.pointer) {
            self.redraw_caption();
        }
        self.point(p);
    }
    pub(in crate::desktop) unsafe fn paint_window(&mut self, dc: HDC) {
        let saved = SaveDC(dc);
        IntersectClipRect(dc, 0, BAR, self.w, self.h + BAR);
        SetViewportOrgEx(dc, 0, BAR, null_mut());
        self.paint(dc);
        RestoreDC(dc, saved);
        if RectVisible(dc, &Area(0, 0, self.w, BAR).rect(1.)) == 0 {
            return;
        }
        let light = self.light();
        let hover = self.caption_at(self.pointer);
        let mut c = Canvas {
            dc,
            scale: 1.,
            style: Style::new(light),
            light,
            res: self.icons.as_mut().unwrap(),
            hits: Vec::new(),
            pointer: self.pointer,
            focus: None,
            transition: 1.,
            previous: None,
            heat: 0.,
        };
        let Style {
            side,
            ink,
            muted,
            line,
            raised,
            ..
        } = c.style;
        c.panel(Area(0, 0, self.w, BAR), 0, side, side);
        c.panel(Area(0, BAR - 1, self.w, 1), 0, line, line);
        c.text(Area(20, 0, 70, BAR), "x2zapret", 14, ink, 1);
        c.text(
            Area(93, 1, 86, BAR - 2),
            env!("CARGO_PKG_VERSION"),
            12,
            muted,
            0,
        );
        let middle = if IsZoomed(self.hwnd) != 0 {
            "\u{e923}"
        } else {
            "\u{e922}"
        };
        for (i, glyph) in ["\u{e921}", middle, "\u{e8bb}"].into_iter().enumerate() {
            let x = self.w - (3 - i as i32) * BUTTON_WIDTH;
            let hot = hover == Some(i) && self.caption_press.is_none_or(|b| b == i);
            if hot {
                let color = match (i, self.caption_press.is_some()) {
                    (2, true) => 0x261797,
                    (2, false) => 0x3525c9,
                    (_, true) => line,
                    _ => raised,
                };
                c.panel(Area(x + 2, 3, BUTTON_WIDTH - 4, BAR - 6), 7, color, color);
            }
            c.text(
                Area(x, 0, BUTTON_WIDTH, BAR),
                glyph,
                11,
                if hot && i == 2 { 0xffffff } else { ink },
                10,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caption_buttons_do_not_overlap_page_or_drag_region() {
        for width in [390, 930, 1050, 1920] {
            assert_eq!(button(width, (width - 139, -18)), None);
            for (dx, n) in [(138, 0), (93, 0), (92, 1), (47, 1), (46, 2), (1, 2)] {
                assert_eq!(button(width, (width - dx, -18)), Some(n));
                assert_eq!(button(width, (width - dx, 0)), None);
                assert_eq!(button(width, (width - dx, -BAR - 1)), None);
            }
            assert_eq!(button(width, (width, -18)), None);
        }
    }
}
