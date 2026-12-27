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
            [244, 236, 255, 225, 209, 20, 86]
        } else {
            [8, 13, 20, 32, 53, 248, 172]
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
    color: Option<u32>,
    art: BTreeMap<(bool, bool, i32, i32), Surface>,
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
                let mut p = root.join("resources/branding").join(file);
                // Older Rust portable packages stored the logos directly under resources.
                if !p.is_file() {
                    p = root.join("resources").join(file)
                }
                GdipLoadImageFromFile(wide(&p.to_string_lossy()).as_ptr(), &mut logos[i]);
            }
        }
        Self {
            token,
            logos,
            fonts: BTreeMap::new(),
            brush: null_mut(),
            color: None,
            art: BTreeMap::new(),
        }
    }
    pub unsafe fn background(&mut self, color: u32) {
        if self.color == Some(color) {
            return;
        }
        self.color = Some(color);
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
    pub transition: f32,
    pub previous: Option<usize>,
    pub heat: f32,
}
impl Canvas<'_> {
    // A hover invalidates only the affected rows. Still build every hit target, but
    // skip font selection, GDI+ paths and cached-image copies outside the paint clip.
    fn visible(&self, a: Area) -> bool {
        a.2 > 0 && a.3 > 0 && unsafe { RectVisible(self.dc, &a.rect(self.scale)) != 0 }
    }
    pub fn outline(&self, a: Area, color: u32) {
        unsafe {
            let r = a.rect(self.scale);
            let brush = SelectObject(self.dc, GetStockObject(NULL_BRUSH));
            let pen = SelectObject(self.dc, GetStockObject(DC_PEN));
            SetDCPenColor(self.dc, color);
            RoundRect(
                self.dc,
                r.left - 2,
                r.top - 2,
                r.right + 2,
                r.bottom + 2,
                20,
                20,
            );
            SelectObject(self.dc, pen);
            SelectObject(self.dc, brush);
        }
    }
    pub fn panel(&self, a: Area, radius: i32, fill: u32, stroke: u32) {
        if !self.visible(a) {
            return;
        }
        unsafe {
            let rect = a.rect(self.scale);
            let brush = GetStockObject(DC_BRUSH);
            SetDCBrushColor(self.dc, fill);
            let pen = GetStockObject(DC_PEN);
            SetDCPenColor(self.dc, stroke);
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
        }
    }
    pub fn text(&mut self, a: Area, label: &str, size: i32, color: u32, flags: u32) {
        if !self.visible(a) {
            return;
        }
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
            let text = wide(label);
            // Fit single-line captions to their actual Segoe UI width, not a byte count.
            if flags & 16 != 0 && !icon {
                let mut extent = SIZE::default();
                if GetTextExtentPoint32W(self.dc, text.as_ptr(), text.len() as i32 - 1, &mut extent)
                    != 0
                    && extent.cx > rect.right - rect.left
                {
                    let small = if size > 20 {
                        23
                    } else if size >= 16 {
                        14
                    } else {
                        12
                    };
                    SelectObject(self.dc, self.res.font(small, bold, false));
                }
            }
            SetBkMode(self.dc, TRANSPARENT as i32);
            SetTextColor(self.dc, color);
            DrawTextW(self.dc, text.as_ptr(), -1, &mut rect, format);
            SelectObject(self.dc, prev);
        }
    }
    pub fn logo(&mut self, a: Area) {
        self.artwork(a, false);
    }
    pub fn artwork(&mut self, a: Area, emblem: bool) {
        if !self.visible(a) {
            return;
        }
        unsafe {
            let img = self.res.logos[self.light as usize];
            if img.is_null() {
                return;
            }
            let mut g = null_mut();
            let area = a.rect(self.scale);
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let key = (self.light, emblem, width, height);
            if let Some(cache) = self.res.art.get(&key) {
                BitBlt(
                    self.dc, area.left, area.top, width, height, cache.dc, 0, 0, SRCCOPY,
                );
                return;
            }
            let Some(cache) = Surface::new(self.dc, width, height) else {
                return;
            };
            let r = RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            };
            let bg = if emblem {
                self.style.card
            } else if a.0 == 19 {
                self.style.bg
            } else {
                self.style.side
            };
            let brush = CreateSolidBrush(bg);
            FillRect(cache.dc, &r, brush);
            DeleteObject(brush);
            if GdipCreateFromHDC(cache.dc, &mut g) == 0 {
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
                BitBlt(
                    self.dc, area.left, area.top, width, height, cache.dc, 0, 0, SRCCOPY,
                );
                self.res.art.insert(key, cache);
            }
        }
    }
    pub fn hit(&mut self, a: Area, cmd: Cmd) -> bool {
        let over =
            a.contains(self.pointer.0, self.pointer.1) || self.focus == Some(self.hits.len());
        self.heat = if self.focus == Some(self.hits.len()) {
            1.
        } else if over {
            self.transition
        } else if self.previous == Some(self.hits.len()) {
            1. - self.transition
        } else {
            0.
        };
        self.hits.push((a, cmd));
        over
    }
    pub fn button(&mut self, a: Area, title: &str, cmd: Cmd, primary: bool) {
        self.hit(a, cmd);
        if !self.visible(a) {
            return;
        }
        let c = &self.style;
        let fill = if primary {
            blend(c.ink, c.muted, self.heat * 0.22)
        } else {
            blend(c.card, c.raised, self.heat)
        };
        let smooth = primary && self.res.token != 0 && unsafe { smooth_accent(self.dc, a, fill) };
        if !smooth {
            self.panel(
                a,
                10,
                fill,
                if primary {
                    c.muted
                } else {
                    blend(c.line, c.muted, self.heat)
                },
            );
        }
        self.text(
            Area(a.0 + 5, a.1, a.2 - 10, a.3),
            title,
            if a.3 >= 46 { 16 } else { 13 },
            if primary { c.bg } else { c.ink },
            3 | 16,
        );
    }
}

/// Only discard a DC after its original bitmap has been selected back into it.
pub(super) struct Surface {
    pub dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pub w: i32,
    pub h: i32,
}
impl Surface {
    pub unsafe fn new(target: HDC, w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let dc = CreateCompatibleDC(target);
        if dc.is_null() {
            return None;
        }
        let bitmap = CreateCompatibleBitmap(target, w, h);
        if bitmap.is_null() {
            DeleteDC(dc);
            return None;
        }
        let previous = SelectObject(dc, bitmap);
        if previous.is_null() {
            DeleteObject(bitmap);
            DeleteDC(dc);
            return None;
        }
        Some(Self {
            dc,
            bitmap,
            previous,
            w,
            h,
        })
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}
pub(super) fn blend(from: u32, to: u32, t: f32) -> u32 {
    gray((((from & 255) as f32) * (1. - t) + ((to & 255) as f32) * t).round() as u32)
}

/// Only the high contrast accent uses a curved antialiased path. The rest of the
/// frame keeps the cheap stock GDI objects, including on machines without GDI+.
unsafe fn smooth_accent(dc: HDC, a: Area, fill: u32) -> bool {
    let mut graphics = null_mut();
    if GdipCreateFromHDC(dc, &mut graphics) != 0 {
        return false;
    }
    let mut path = null_mut();
    let mut brush = null_mut();
    let mut ok = false;
    if GdipCreatePath(FillModeWinding, &mut path) == 0
        && GdipCreateSolidFill(0xff000000 | fill, &mut brush) == 0
    {
        GdipSetSmoothingMode(graphics, SmoothingModeAntiAlias);
        let d = 20;
        let (x, y, right, bottom) = (a.0, a.1, a.0 + a.2 - d - 1, a.1 + a.3 - d - 1);
        for (left, top, angle) in [
            (x, y, 180.),
            (right, y, 270.),
            (right, bottom, 0.),
            (x, bottom, 90.),
        ] {
            GdipAddPathArcI(path, left, top, d, d, angle, 90.);
        }
        GdipClosePathFigure(path);
        ok = GdipFillPath(graphics, brush.cast(), path) == 0;
    }
    if !brush.is_null() {
        GdipDeleteBrush(brush.cast());
    }
    if !path.is_null() {
        GdipDeletePath(path);
    }
    GdipDeleteGraphics(graphics);
    ok
}
