// Device-independent layout, rendered into a back buffer before the frame is shown.
#![allow(unsafe_op_in_unsafe_fn)]
use super::*;
use std::collections::BTreeMap;
use windows_sys::Win32::Graphics::GdiPlus::*;

pub struct Style {
    pub bg: u32,
    pub side: u32,
    pub card: u32,
    pub raised: u32,
    pub line: u32,
    pub ink: u32,
    pub muted: u32,
}
pub fn gray(v: u32) -> u32 {
    v * 0x010101
}
impl Style {
    pub fn new(light: bool) -> Self {
        let [bg, side, card, raised, line, ink, muted] = if light {
            [241, 235, 251, 228, 203, 17, 85]
        } else {
            [6, 10, 16, 24, 51, 245, 166]
        };
        Self {
            bg: gray(bg),
            side: gray(side),
            card: gray(card),
            raised: gray(raised),
            line: gray(line),
            ink: gray(ink),
            muted: gray(muted),
        }
    }
}
pub struct Resources {
    token: usize,
    logos: [*mut GpImage; 2],
    fonts: BTreeMap<(i32, bool, bool), HFONT>,
    pub brush: HBRUSH,
}
impl Resources {
    pub unsafe fn new(root: &std::path::Path) -> Self {
        let mut token = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        let mut logos = [null_mut(); 2];
        if GdiplusStartup(&mut token, &input, null_mut()) == 0 {
            for (i, file) in ["x2air.png", "x2air-ink.png"].iter().enumerate() {
                let mut p = root.join("resources").join(file);
                if !p.is_file() {
                    p = root.join("src/Zapret.Desktop/Assets").join(file)
                }
                GdipLoadImageFromFile(wide(&p.to_string_lossy()).as_ptr(), &mut logos[i]);
            }
        }
        Self {
            token,
            logos,
            fonts: BTreeMap::new(),
            brush: null_mut(),
        }
    }
    pub unsafe fn background(&mut self, color: u32) {
        if !self.brush.is_null() {
            DeleteObject(self.brush);
        }
        self.brush = CreateSolidBrush(color);
    }
    pub unsafe fn font(&mut self, px: i32, bold: bool, icon: bool) -> HFONT {
        *self.fonts.entry((px, bold, icon)).or_insert_with(|| {
            CreateFontW(
                -px,
                0,
                0,
                0,
                if bold { 600 } else { 400 },
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide(if icon {
                    "Segoe MDL2 Assets"
                } else {
                    "Segoe UI"
                })
                .as_ptr(),
            )
        })
    }
}
impl Drop for Resources {
    fn drop(&mut self) {
        unsafe {
            for h in self.fonts.values() {
                DeleteObject(*h);
            }
            if !self.brush.is_null() {
                DeleteObject(self.brush);
            }
            for p in self.logos {
                if !p.is_null() {
                    GdipDisposeImage(p);
                }
            }
            if self.token != 0 {
                GdiplusShutdown(self.token);
            }
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Area(pub i32, pub i32, pub i32, pub i32);
impl Area {
    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.0 && x < self.0 + self.2 && y >= self.1 && y < self.1 + self.3
    }
    pub fn rect(self, scale: f32) -> RECT {
        let px = |v: i32| (v as f32 * scale).round() as i32;
        RECT {
            left: px(self.0),
            top: px(self.1),
            right: px(self.0 + self.2),
            bottom: px(self.1 + self.3),
        }
    }
}
pub struct Canvas<'a> {
    pub dc: HDC,
    pub scale: f32,
    pub style: Style,
    pub light: bool,
    pub res: &'a mut Resources,
    pub hits: Vec<(Area, Cmd)>,
    pub pointer: (i32, i32),
    pub focus: Option<usize>,
}
impl Canvas<'_> {
    pub fn panel(&self, a: Area, radius: i32, fill: u32, stroke: u32) {
        unsafe {
            let rect = a.rect(self.scale);
            let brush = CreateSolidBrush(fill);
            let pen = CreatePen(PS_SOLID, 1, stroke);
            let old = SelectObject(self.dc, brush);
            let old_pen = SelectObject(self.dc, pen);
            let dia = (radius as f32 * self.scale * 2.) as i32;
            RoundRect(
                self.dc,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                dia,
                dia,
            );
            SelectObject(self.dc, old);
            SelectObject(self.dc, old_pen);
            DeleteObject(brush);
            DeleteObject(pen);
        }
    }
    pub fn text(&mut self, a: Area, label: &str, size: i32, color: u32, flags: u32) {
        let icon = flags & 8 != 0;
        let bold = flags & 1 != 0;
        let mut format = DT_NOPREFIX
            | DT_END_ELLIPSIS
            | if flags & 4 != 0 {
                DT_WORDBREAK
            } else {
                DT_SINGLELINE | DT_VCENTER
            };
        if flags & 2 != 0 {
            format |= DT_CENTER
        }
        let mut rect = a.rect(self.scale);
        unsafe {
            let font = self
                .res
                .font((size as f32 * self.scale).round() as i32, bold, icon);
            let prev = SelectObject(self.dc, font);
            SetBkMode(self.dc, TRANSPARENT as i32);
            SetTextColor(self.dc, color);
            DrawTextW(self.dc, wide(label).as_ptr(), -1, &mut rect, format);
            SelectObject(self.dc, prev);
        }
    }
    pub fn logo(&mut self, a: Area) {
        self.artwork(a, false);
    }
    pub fn artwork(&mut self, a: Area, emblem: bool) {
        unsafe {
            let img = self.res.logos[self.light as usize];
            if img.is_null() {
                return;
            }
            let mut g = null_mut();
            let r = a.rect(self.scale);
            if GdipCreateFromHDC(self.dc, &mut g) == 0 {
                GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
                let mut attr = null_mut();
                let (x, y, w, h) = if emblem {
                    (153, 33, 672, 606)
                } else {
                    (153, 695, 268, 120)
                };
                if emblem && GdipCreateImageAttributes(&mut attr) == 0 {
                    let mut matrix = ColorMatrix::default();
                    for i in [0, 6, 12, 24] {
                        matrix.m[i] = 1.;
                    }
                    matrix.m[18] = 0.055;
                    GdipSetImageAttributesColorMatrix(
                        attr,
                        ColorAdjustTypeBitmap,
                        1,
                        &matrix,
                        null(),
                        0,
                    );
                }
                if !emblem || !attr.is_null() {
                    GdipDrawImageRectRectI(
                        g,
                        img,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        x,
                        y,
                        w,
                        h,
                        UnitPixel,
                        attr,
                        0,
                        null_mut(),
                    );
                }
                if !attr.is_null() {
                    GdipDisposeImageAttributes(attr);
                }
                GdipDeleteGraphics(g);
            }
        }
    }
    pub fn hit(&mut self, a: Area, cmd: Cmd) -> bool {
        let over =
            a.contains(self.pointer.0, self.pointer.1) || self.focus == Some(self.hits.len());
        self.hits.push((a, cmd));
        over
    }
    pub fn button(&mut self, a: Area, title: &str, cmd: Cmd, primary: bool) {
        let over = self.hit(a, cmd);
        let c = &self.style;
        self.panel(
            a,
            10,
            if primary {
                c.ink
            } else if over {
                c.raised
            } else {
                c.card
            },
            if primary || over { c.muted } else { c.line },
        );
        self.text(
            Area(a.0 + 5, a.1, a.2 - 10, a.3),
            title,
            if a.3 >= 46 { 16 } else { 13 },
            if primary { c.bg } else { c.ink },
            3,
        );
    }
}
