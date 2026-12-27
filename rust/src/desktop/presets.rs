use super::*;
// Edit a single dimension, retaining the chosen module size, thread count, adapter and heat cap.
pub(super) fn preset(raw: &str, gpu: bool, seconds: u8) -> String {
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
impl App {
    pub(super) fn has_presets(&self) -> bool {
        matches!(self.page, "loadtest" | "gpu-test")
    }
    pub(super) fn preset_row(&self, c: &mut Canvas, x: i32, width: i32) {
        let text = get(self.field);
        let gpu = self.page == "gpu-test";
        let time = text
            .split('@')
            .next()
            .unwrap_or("")
            .split('|')
            .nth(usize::from(gpu))
            .unwrap_or("")
            .trim();
        let time = if time.is_empty() { "10" } else { time };
        let slot = (width + 6) / 5;
        let mut start = x;
        for (n, title) in [
            (5, "Быстро · 5 с"),
            (10, "Обычно · 10 с"),
            (30, "Дольше · 30 с"),
            (0, "Строгий °C"),
        ] {
            let selected = if n == 0 {
                text.trim().ends_with('!')
            } else {
                time == n.to_string()
            };
            let area = Area(start, 192, slot - 6, 32);
            if self.busy() {
                c.text(area, title, 13, c.style.muted, 2);
            } else {
                c.button(area, title, Cmd::Preset(n), selected);
            }
            start += slot;
        }
        c.button(
            Area(start, 192, x + width - start, 32),
            "Сравнение",
            Cmd::Page("bench"),
            false,
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keeps_custom_dimensions_when_switching_profiles() {
        assert_eq!(preset("10|512@75!", false, 5), "5|512@75!");
        assert_eq!(preset("2|5|64@70", true, 30), "2|30|64@70");
        assert_eq!(preset("2", true, 10), "2|10");
        assert_eq!(preset("", false, 0), "10@85!");
        assert_eq!(preset("", true, 0), "1|10@85!");
        assert_eq!(preset("5@80!", false, 0), "5@80");
    }
}
