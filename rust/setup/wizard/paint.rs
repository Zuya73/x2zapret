//! Cached monochrome artwork and a double-buffered Win32 form.
use super::*;
use std::result::Result::Ok;
use windows::{Win32::UI::Shell::SHCreateMemStream, core::Interface};

pub(super) struct Graphics(usize);
impl Graphics {
    pub(super) unsafe fn init() -> ResultOf<Self> {
        let mut token = 0;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            ..Default::default()
        };
        if GdiplusStartup(&mut token, &input, null_mut()) != 0 {
            return Err("Не удалось запустить GDI+.".into());
        }
        Ok(Self(token))
    }
}
impl Drop for Graphics {
    fn drop(&mut self) {
        unsafe { GdiplusShutdown(self.0) }
    }
}

pub(super) struct Surface {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    scale: f32,
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
fn gray(v: u32) -> u32 {
    v * 0x010101
}
impl Surface {
    unsafe fn new(target: HDC, scale: f32) -> ResultOf<Self> {
        let dc = CreateCompatibleDC(target);
        let bmp = CreateCompatibleBitmap(target, px(W, scale), px(H, scale));
        if bmp.is_null() || dc.is_null() {
            if !bmp.is_null() {
                DeleteObject(bmp);
            }
            if !dc.is_null() {
                DeleteDC(dc);
            }
            return Err("Не удалось создать буфер окна.".into());
        }
        let old = SelectObject(dc, bmp);
        SetBkMode(dc, TRANSPARENT as i32);
        Ok(Self {
            dc,
            bmp,
            old,
            scale,
        })
    }
    fn rect(&self, (x, y, w, h): Rect) -> RECT {
        let d = |v| px(v, self.scale);
        RECT {
            left: d(x),
            top: d(y),
            right: d(x + w),
            bottom: d(y + h),
        }
    }
    unsafe fn box_at(&self, r: Rect, radius: i32, fill: u32, stroke: u32) {
        let dc = self.dc;
        let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
        let pen = SelectObject(dc, GetStockObject(DC_PEN));
        SetDCBrushColor(dc, gray(fill));
        SetDCPenColor(dc, gray(stroke));
        let r = self.rect(r);
        let d = px(radius * 2, self.scale);
        RoundRect(dc, r.left, r.top, r.right, r.bottom, d, d);
        SelectObject(dc, pen);
        SelectObject(dc, brush);
    }
    // Style bits: semibold, centered, symbol, path, multiline.
    unsafe fn text(&self, area: Rect, s: &str, size: i32, color: u32, style: u32) {
        let font = CreateFontW(
            -px(size, self.scale),
            0,
            0,
            0,
            if style & 1 != 0 { 600 } else { 400 },
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            if style & 4 != 0 {
                w!("Segoe MDL2 Assets")
            } else {
                w!("Segoe UI")
            },
        );
        let previous = SelectObject(self.dc, font);
        SetTextColor(self.dc, gray(color));
        let mut r = self.rect(area);
        let mut flags = DT_NOPREFIX
            | if style & 16 != 0 {
                DT_WORDBREAK
            } else {
                DT_SINGLELINE | DT_VCENTER
            };
        if style & 2 != 0 {
            flags |= DT_CENTER
        }
        flags |= if style & 8 != 0 {
            DT_PATH_ELLIPSIS | DT_END_ELLIPSIS
        } else {
            DT_END_ELLIPSIS
        };
        DrawTextW(self.dc, wide(s).as_ptr(), -1, &mut r, flags);
        SelectObject(self.dc, previous);
        DeleteObject(font);
    }
    unsafe fn artwork(&self) -> ResultOf<()> {
        self.box_at((0, 0, W, H), 0, 12, 56);
        self.box_at((1, 1, 278, H - 2), 0, 18, 18);
        for x in (20..275).step_by(20) {
            for y in (22..H - 7).step_by(20) {
                self.box_at((x, y, 1, 1), 0, 40, 40);
            }
        }
        let mut g = null_mut();
        if GdipCreateFromHDC(self.dc, &mut g) != 0 {
            return Err("Нет контекста графики".into());
        }
        GdipSetSmoothingMode(g, SmoothingModeAntiAlias);
        GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
        let scale = self.scale;
        // A terrain profile built from smooth lines, entirely vector at each DPI.
        for n in 0..45 {
            let f = n as f32 / 44.;
            let mut pen = null_mut();
            let shade = 32 + ((1. - f).powf(3.) * 125.) as u32;
            if GdipCreatePen1(0xff000000 | gray(shade), 0.85 * scale, UnitPixel, &mut pen) != 0 {
                continue;
            }
            let points: [PointF; 139] = std::array::from_fn(|i| {
                let x = (i * 2 + 2) as f32;
                let y = 292.
                    + f * 108.
                    + (x / 60. + f * 3.1).sin() * 23.
                    + (x / 29. - f * 2.7).cos() * 11.
                    + (x / 86. + f * 4.).sin() * 24.;
                PointF {
                    X: x * scale,
                    Y: y * scale,
                }
            });
            GdipDrawLines(g, pen, points.as_ptr(), points.len() as i32);
            GdipDeletePen(pen);
        }
        let mut image = null_mut();
        let stream = SHCreateMemStream(Some(include_bytes!(
            "../../../resources/branding/x2air.png"
        )));
        let ok = if let Some(source) = &stream
            && GdipLoadImageFromStream(source.as_raw(), &mut image) == 0
        {
            let d = |n| px(n, scale);
            let result = GdipDrawImageRectRectI(
                g,
                image,
                d(30),
                d(29),
                d(58),
                d(26),
                153,
                695,
                268,
                120,
                UnitPixel,
                null(),
                0,
                null_mut(),
            ) == 0
                && GdipDrawImageRectRectI(
                    g,
                    image,
                    d(42),
                    d(73),
                    d(196),
                    d(177),
                    153,
                    33,
                    672,
                    606,
                    UnitPixel,
                    null(),
                    0,
                    null_mut(),
                ) == 0;
            GdipDisposeImage(image);
            result
        } else {
            false
        };
        GdipDeleteGraphics(g);
        if !ok {
            return Err("Не удалось открыть логотип x2zapret".into());
        }
        self.text((95, 26, 135, 32), "zapret", 18, 243, 1);
        self.text((30, 398, 138, 26), "WINDOWS  /  x64", 12, 184, 1);
        self.text((185, 398, 58, 26), env!("CARGO_PKG_VERSION"), 12, 162, 3);
        Ok(())
    }
    unsafe fn button(&self, s: &Wizard, item: Item, label: &str) {
        let r = item.rect();
        let hover = s.hover == Some(item);
        let primary = item == Item::Primary;
        let fill = match (primary, hover, s.pressed == Some(item)) {
            (true, _, true) => 183,
            (true, true, _) => 255,
            (true, _, _) => 238,
            (false, _, true) => 48,
            (false, true, _) => 35,
            _ => 12,
        };
        let stroke = if s.focus == Some(item) {
            if primary { 120 } else { 230 }
        } else {
            fill
        };
        self.box_at(r, 10, fill, stroke);
        self.text(
            r,
            label,
            if primary { 16 } else { 15 },
            if primary { 10 } else { 206 },
            if item == Item::Close { 6 } else { 3 },
        );
    }
    unsafe fn form(&self, s: &Wizard) {
        let p = &s.plan;
        let done = matches!(s.stage, Stage::Done);
        let title = match s.stage {
            Stage::Ready if p.remove => "Удалить x2zapret?",
            Stage::Ready if p.update => "Обновление x2zapret",
            Stage::Ready => "Установка x2zapret",
            Stage::Busy if p.remove => "Удаляем x2zapret",
            Stage::Busy => "Устанавливаем x2zapret",
            Stage::Done if p.remove => "x2zapret удалён",
            Stage::Done => "Всё готово",
        };
        let next = if done {
            if p.remove {
                "Закрыть"
            } else {
                "Запустить x2zapret"
            }
        } else if p.remove {
            "Удалить"
        } else if p.update {
            "Обновить"
        } else {
            "Установить"
        };
        self.text((320, 42, 414, 48), title, 31, 248, 1);
        let size = crate::engine::size().div_ceil(1024 * 1024);
        let details = if p.remove {
            "Настройки и отчёты останутся на компьютере.".to_string()
        } else if done {
            "x2zapret установлен для текущего пользователя.".to_string()
        } else {
            format!("Для текущего пользователя    ·    {size} МБ на диске")
        };
        self.text((321, 90, 423, 25), &details, 15, 168, 0);
        match s.stage {
            Stage::Ready => {
                self.text((320, 128, 386, 23), "Папка установки", 14, 224, 1);
                let highlight = s.hover == Some(Item::Browse) || s.focus == Some(Item::Browse);
                self.box_at(Item::Browse.rect(), 9, 23, if highlight { 168 } else { 54 });
                // Keep the folder legible even when the Windows symbol font varies.
                self.box_at((332, 174, 9, 6), 2, 199, 199);
                self.box_at((332, 176, 18, 12), 2, 23, 199);
                self.box_at((333, 179, 16, 1), 0, 199, 199);
                let fixed = p.remove || p.update;
                self.text(
                    (358, 157, if fixed { 368 } else { 285 }, 48),
                    &p.root.display().to_string(),
                    13,
                    233,
                    8,
                );
                if !fixed {
                    self.box_at((651, 164, 81, 34), 6, if highlight { 62 } else { 41 }, 58);
                    self.text((651, 164, 81, 34), "Выбрать", 13, 235, 3);
                }
                if p.remove {
                    self.text((320,228,417,103),"Будут удалены файлы программы и её ярлыки. Если вы включали фоновую службу, отключите её в «Диагностике» перед удалением.",16,208,16);
                } else {
                    for (item, checked, label) in [
                        (Item::Desktop, p.desktop, "Ярлык на рабочем столе"),
                        (Item::Start, p.start, "Ярлык в меню «Пуск»"),
                    ] {
                        let (x, y, _, _) = item.rect();
                        if s.focus == Some(item) {
                            self.box_at((x - 6, y - 2, 432, 36), 6, 12, 133);
                        }
                        let hover = s.hover == Some(item);
                        let fill = if checked {
                            if hover { 255 } else { 230 }
                        } else {
                            21
                        };
                        self.box_at(
                            (x, y + 6, 20, 20),
                            5,
                            fill,
                            if hover {
                                248
                            } else if checked {
                                230
                            } else {
                                90
                            },
                        );
                        if checked {
                            self.text((x, y + 6, 20, 20), "\u{e73e}", 13, 12, 6);
                        }
                        self.text(
                            (x + 32, y, 375, 32),
                            label,
                            16,
                            if hover { 255 } else { 220 },
                            0,
                        );
                    }
                }
            }
            Stage::Busy => {
                let value = s.progress;
                let phase = s.began.elapsed().as_secs_f32();
                self.text(
                    (320, 184, 330, 38),
                    if p.remove {
                        "Удаление файлов"
                    } else if value < 94 {
                        "Копирование и проверка файлов"
                    } else {
                        "Создание ярлыков"
                    },
                    16,
                    215,
                    1,
                );
                self.text((677, 184, 64, 38), &format!("{value} %"), 16, 235, 3);
                self.box_at((320, 239, 420, 9), 4, 49, 49);
                if value > 0 {
                    let light = 219 + (32. * (phase * 4.).sin().abs()) as u32;
                    self.box_at(
                        (320, 239, (420 * value as i32 / 100).max(8), 9),
                        4,
                        light,
                        light,
                    );
                }
            }
            Stage::Done => {
                self.box_at((321, 157, 50, 50), 25, 238, 238);
                self.text((321, 157, 50, 50), "\u{e73e}", 24, 12, 6);
                self.text(
                    (388, 153, 354, 56),
                    if p.remove {
                        "Удаление завершено"
                    } else {
                        "Установка завершена"
                    },
                    20,
                    241,
                    1,
                );
                self.text((320,237,416,90),if p.remove{"Чтобы вернуться к работе, установите x2zapret повторно."}else{"В X2 Tools нажмите Ctrl + J для быстрого перехода к инструменту или Ctrl + K для поиска."},16,180,16);
            }
        }
        self.box_at((320, 344, 420, 1), 0, 43, 43);
        if !matches!(s.stage, Stage::Busy) {
            self.button(s, Item::Close, "\u{e8bb}");
            if !done || !p.remove {
                self.button(
                    s,
                    Item::Cancel,
                    if done {
                        "Закрыть"
                    } else {
                        "Отмена"
                    },
                );
            }
            self.button(s, Item::Primary, next);
        }
    }
}

unsafe fn render(s: &mut Wizard, target: HDC) -> ResultOf<Surface> {
    if s.art.is_none() {
        let art = Surface::new(target, s.scale)?;
        art.artwork()?;
        s.art = Some(art);
    }
    let surface = Surface::new(target, s.scale)?;
    let art = s.art.as_ref().unwrap();
    BitBlt(
        surface.dc,
        0,
        0,
        px(W, s.scale),
        px(H, s.scale),
        art.dc,
        0,
        0,
        SRCCOPY,
    );
    surface.form(s);
    Ok(surface)
}
pub(super) unsafe fn show(s: &mut Wizard, target: HDC) {
    if let Ok(frame) = render(s, target) {
        BitBlt(
            target,
            0,
            0,
            px(W, s.scale),
            px(H, s.scale),
            frame.dc,
            0,
            0,
            SRCCOPY,
        );
    }
}
pub(super) unsafe fn capture(s: &mut Wizard, path: &Path) -> ResultOf<()> {
    let dc = GetDC(null_mut());
    let result = render(s, dc);
    ReleaseDC(null_mut(), dc);
    let frame = result?;
    SelectObject(frame.dc, frame.old);
    let (width, height) = (px(W, s.scale), px(H, s.scale));
    let len = 54 + (width * height * 4) as usize;
    let mut data = vec![0u8; len];
    data[..2].copy_from_slice(b"BM");
    data[2..6].copy_from_slice(&(len as u32).to_le_bytes());
    data[10] = 54;
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: 40,
            biWidth: width,
            biHeight: height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    if GetDIBits(
        frame.dc,
        frame.bmp,
        0,
        height as u32,
        data.as_mut_ptr().add(54).cast(),
        &mut info,
        DIB_RGB_COLORS,
    ) != height
    {
        return Err("Не удалось сохранить снимок мастера".into());
    }
    std::ptr::copy_nonoverlapping(
        &info.bmiHeader as *const _ as *const u8,
        data.as_mut_ptr().add(14),
        40,
    );
    std::fs::write(path, data).map_err(err)
}
