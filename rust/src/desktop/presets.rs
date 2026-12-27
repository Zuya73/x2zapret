//! Stress controls have no side effects until the user confirms an action.
use super::*;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use x2zapret_rust::stress::{CPU, RAM, Sequence};

#[derive(Clone, Debug)]
pub(super) enum Control {
    Time(u16),
    Strict,
    Errors,
    Cpu(usize),
    Ram(usize),
    Import,
    Level(u8),
}
fn duration(input: &str, gpu: bool) -> Option<u16> {
    let s = input.split('@').next()?.trim();
    if s.is_empty() {
        return Some(10);
    }
    s.split('|')
        .nth(usize::from(gpu))
        .unwrap_or("10")
        .trim()
        .parse()
        .ok()
}
fn forced(input: &str, gpu: bool) -> bool {
    duration(input, gpu).is_some_and(|s| s > if gpu { 30 } else { 60 })
}
// Edit a single dimension, retaining module size, thread count, adapter and heat cap.
fn preset(raw: &str, gpu: bool, seconds: u16) -> String {
    let (main, limit) = raw
        .trim()
        .split_once('@')
        .map_or((raw.trim(), ""), |(m, l)| (m, l));
    let mut fields = main.split('|').collect::<Vec<_>>();
    let value = seconds.to_string();
    if gpu && fields[0].is_empty() {
        fields[0] = "1";
    }
    if gpu && fields.len() == 1 {
        fields.push("10");
    }
    if seconds != 0 {
        fields[usize::from(gpu)] = &value;
    } else if !gpu && fields[0].is_empty() {
        fields[0] = "10";
    }
    let mut text = fields.join("|");
    if seconds == 0 {
        let t = limit.strip_suffix('!').unwrap_or(limit);
        text.push('@');
        text.push_str(if t.is_empty() { "85" } else { t });
        if !limit.ends_with('!') {
            text.push('!');
        }
    } else if !limit.is_empty() {
        text += &format!("@{limit}");
    }
    text
}

pub(super) fn gpu_input(input: &str, action: &str, level: u8) -> String {
    let (body, suffix) = input
        .trim()
        .split_once('@')
        .map_or((input.trim(), String::new()), |(b, s)| (b, format!("@{s}")));
    let mut fields = body.split('|').collect::<Vec<_>>();
    // The edit box is shared by all four tests. Keep unknown values so the
    // backend rejects them, but ignore a valid setting for another test.
    if fields.len() == 3
        && let Ok(n) = fields[2].trim().parse::<u8>()
        && match n {
            1..=3 => action != "3d",
            16..=128 => action != "vram",
            _ => false,
        }
    {
        fields.pop();
    }
    if action == "3d" && fields.len() < 3 {
        if fields[0].trim().is_empty() {
            fields[0] = "1";
        }
        if fields.len() == 1 {
            fields.push("10");
        }
        return format!("{}|{level}{suffix}", fields.join("|"));
    }
    format!("{}{suffix}", fields.join("|"))
}

fn pick_cfg(hwnd: HWND) -> Fallible<Option<Sequence>> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    let mut buffer = vec![0u16; 32768];
    let filters = wide("Профили TestMem5 (*.cfg)\0*.cfg\0");
    let caption = wide("Выбрать последовательность тестов RAM");
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: filters.as_ptr(),
        lpstrTitle: caption.as_ptr(),
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR
            | OFN_DONTADDTORECENT
            | OFN_EXPLORER,
        ..Default::default()
    };
    // SAFETY: all pointers are valid through the modal call and buffer has nMaxFile elements.
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        return if unsafe { CommDlgExtendedError() } == 0 {
            Ok(None)
        } else {
            Err("Не удалось открыть окно выбора CFG.".into())
        };
    }
    let end = buffer
        .iter()
        .position(|v| *v == 0)
        .ok_or("Слишком длинный путь.")?;
    let path = PathBuf::from(OsString::from_wide(&buffer[..end]));
    Sequence::load(&path).map(Some)
}
impl App {
    pub(super) fn has_presets(&self) -> bool {
        matches!(self.page, "loadtest" | "gpu-test")
    }
    pub(super) fn stress_top(&self) -> i32 {
        if self.page == "loadtest" { 288 } else { 248 }
    }
    pub(super) fn select_preset(&mut self, control: Control) -> Fallible<()> {
        if !self.has_presets() || self.busy() {
            return Ok(());
        }
        let gpu = self.page == "gpu-test";
        let value = get(self.field);
        match control {
            Control::Time(n) => set(self.field, &preset(&value, gpu, n)),
            Control::Strict if forced(&value, gpu) => {
                return Err("Для длительной нагрузки датчики обязательны.".into());
            }
            Control::Strict => set(self.field, &preset(&value, gpu, 0)),
            Control::Errors => self.stress.stop = !self.stress.stop,
            Control::Level(n) => {
                self.gpu_level = n;
                let mut v = value.splitn(2, '@');
                let body = v.next().unwrap_or("");
                if let Some((head, old)) = body.rsplit_once('|')
                    && head.contains('|')
                    && old.trim().parse::<u8>().is_ok_and(|s| s <= 3)
                {
                    set(
                        self.field,
                        &format!(
                            "{head}|{n}{}",
                            v.next().map(|l| format!("@{l}")).unwrap_or_default()
                        ),
                    );
                }
            }
            Control::Cpu(i) => self.stress.cpu = i,
            Control::Ram(i) => {
                self.stress.ram = i;
                self.stress.custom = None;
            }
            Control::Import => {
                if let Some(seq) = pick_cfg(self.hwnd)? {
                    let text = seq.description();
                    self.stress.custom = Some(seq);
                    self.say(false, text.clone());
                    let _ = unsafe {
                        MessageBoxW(
                            self.hwnd,
                            wide(&text).as_ptr(),
                            wide("Импорт RAM · x2zapret").as_ptr(),
                            MB_OK | MB_ICONINFORMATION,
                        )
                    };
                }
            }
        }
        Ok(())
    }
    pub(super) fn preset_row(&self, c: &mut Canvas, x: i32, width: i32) {
        let input = get(self.field);
        let gpu = self.page == "gpu-test";
        let time = duration(&input, gpu);
        let required = forced(&input, gpu);
        let checked = required || input.trim().ends_with('!');
        let choose = |c: &mut Canvas, area: Area, title: &str, cmd: Control, active: bool| {
            if self.busy() {
                c.text(
                    area,
                    title,
                    13,
                    if active { c.style.ink } else { c.style.muted },
                    if active { 19 } else { 2 },
                );
            } else {
                c.button(area, title, Cmd::Preset(cmd), active);
            }
        };
        let right = x + width;
        choose(
            c,
            Area(right - 337, 116, 132, 42),
            if required {
                "Датчик обязат."
            } else {
                "Строгий °C"
            },
            Control::Strict,
            checked,
        );
        choose(
            c,
            Area(right - 199, 116, 199, 42),
            if self.stress.stop {
                "Стоп при ошибке · Вкл"
            } else {
                "Стоп при ошибке · Выкл"
            },
            Control::Errors,
            self.stress.stop,
        );
        let slot = (width + 6) / 7;
        for (i, (n, label)) in [
            (5, "5 с"),
            (10, "10 с"),
            (30, "30 с"),
            (60, "1 мин"),
            (300, "5 мин"),
            (900, "15 мин"),
        ]
        .iter()
        .enumerate()
        {
            choose(
                c,
                Area(x + i as i32 * slot, 166, slot - 6, 32),
                label,
                Control::Time(*n),
                time == Some(*n),
            );
        }
        c.button(
            Area(x + 6 * slot, 166, width - 6 * slot, 32),
            "История",
            Cmd::Page("bench"),
            false,
        );
        if gpu {
            let level = input
                .split('@')
                .next()
                .and_then(|s| s.split('|').nth(2))
                .and_then(|s| s.trim().parse::<u8>().ok())
                .filter(|v| (1..=3).contains(v))
                .unwrap_or(self.gpu_level);
            c.text(Area(x, 206, 62, 32), "3D", 14, c.style.muted, 17);
            let step = (width - 56) / 3;
            for (i, title) in ["960 × 540", "1280 × 720", "1920 × 1080"]
                .iter()
                .enumerate()
            {
                choose(
                    c,
                    Area(x + 62 + i as i32 * step, 206, step - 6, 32),
                    title,
                    Control::Level(i as u8 + 1),
                    level == i as u8 + 1,
                );
            }
        } else {
            let step = (width - 48) / 5;
            for (i, label) in ["CPU", "RAM"].into_iter().enumerate() {
                let y = 206 + i as i32 * 40;
                c.text(Area(x, y, 52, 32), label, 14, c.style.muted, 17);
                for k in 0..5 {
                    let area = Area(x + 54 + k as i32 * step, y, step - 6, 32);
                    let (title, action, on) = if i == 0 {
                        (CPU[k], Control::Cpu(k), self.stress.cpu == k)
                    } else if k < RAM.len() {
                        (
                            RAM[k],
                            Control::Ram(k),
                            self.stress.custom.is_none() && self.stress.ram == k,
                        )
                    } else {
                        (
                            if self.stress.custom.is_some() {
                                "CFG ✓"
                            } else {
                                "Из CFG…"
                            },
                            Control::Import,
                            self.stress.custom.is_some(),
                        )
                    };
                    choose(c, area, title, action, on);
                }
            }
        }
    }

    pub(super) fn load_card(&self, c: &mut Canvas, area: Area, job: &Job, detail: &str) {
        let Area(x, y, w, h) = area;
        let mid = y + h / 2;
        let left = x + 18;
        let Style {
            ink, muted, raised, ..
        } = c.style;
        let data = x2zapret_rust::loadtest::error_status();
        let visual = job.key == "3d";
        let (n, latest) = data.clone().unwrap_or_default();
        let tag = if visual {
            "3D · FPS в окне".to_string()
        } else if data.is_none() {
            "Подготовка".into()
        } else {
            format!("Ошибок · {n}")
        };
        c.text(Area(left, mid - 66, w - 211, 27), job.label, 17, ink, 17);
        c.text(
            Area(x + w - 188, mid - 66, 170, 27),
            &tag,
            16,
            if n > 0 { 0x497aff } else { ink },
            19,
        );
        c.text(Area(left, mid - 36, w - 36, 39), detail, 14, muted, 4);
        let span = w - 36;
        c.panel(Area(left, mid + 7, span, 5), 2, raised, raised);
        if let Some(part) = x2zapret_rust::loadtest::fraction() {
            let done = (span as f32 * part) as i32;
            if done >= 5 {
                c.panel(Area(left, mid + 7, done, 5), 2, ink, ink);
            }
        }
        let hint = if visual {
            "Оценивайте артефакты визуально. Esc завершит тест."
        } else if self.stress.stop {
            "Остановка при первом несовпадении."
        } else {
            "Продолжать при ошибках · предел 1000."
        };
        c.text(
            Area(left, mid + 21, w - 36, 44),
            latest.as_deref().unwrap_or(hint),
            13,
            if n > 0 { ink } else { muted },
            4,
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switching_gpu_tests_keeps_adapter_duration_and_thermal_policy() {
        for action in ["gpu", "combined"] {
            for value in [1, 3, 16, 64, 128] {
                let input = format!("2|30|{value}@75!");
                assert_eq!(gpu_input(&input, action, 2), "2|30@75!");
            }
            for input in ["1|30|4", "1|5|129@80!", "1|5|text", "1|5|2|3"] {
                assert_eq!(gpu_input(input, action, 2), input);
            }
        }
        assert_eq!(gpu_input("2|5|128@75!", "vram", 1), "2|5|128@75!");
        assert_eq!(gpu_input("2|5|3@75!", "3d", 1), "2|5|3@75!");
    }

    #[test]
    fn retains_dimensions() {
        assert_eq!(preset("10|512@75!", false, 5), "5|512@75!");
        assert_eq!(preset("2|5|64@70", true, 30), "2|30|64@70");
        assert_eq!(preset("", false, 0), "10@85!");
        assert_eq!(preset("", true, 0), "1|10@85!");
        assert_eq!(preset("5@80!", false, 0), "5@80");
        assert!(forced("300", false) && forced("2|60", true));
        assert_eq!(gpu_input("2|10|64@79!", "3d", 3), "2|10|3@79!");
        assert_eq!(gpu_input("", "3d", 1), "1|10|1");
        assert_eq!(gpu_input("2|30|2@75!", "vram", 1), "2|30@75!");
    }
}
