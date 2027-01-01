use super::{ALL, Entry, Host};
use std::sync::OnceLock;

fn fold(text: &str) -> String {
    text.to_lowercase()
        .replace('ё', "е")
        .replace(['-', '‑', '–', '—'], "")
}

// A mixed token such as СPU or мышкa may contain lookalikes copied from
// another alphabet. Leave complete Russian and English words alone.
fn alternatives(word: &str) -> Vec<String> {
    if word.is_ascii()
        || !word.bytes().any(|b| b.is_ascii_alphabetic())
        || !word.chars().any(|c| ('а'..='я').contains(&c))
    {
        return vec![layout(word)];
    }
    const EN: &str = "abekmhopctyx";
    const RU: &str = "авекмнорстух";
    // Both readings of a prefix can be valid in different categories.
    // Choose only after applying filters and matching the remaining words.
    [(RU, EN), (EN, RU)]
        .into_iter()
        .map(|(from, to)| {
            word.chars()
                .map(|c| {
                    from.chars()
                        .zip(to.chars())
                        .find_map(|(a, b)| (c == a).then_some(b))
                        .unwrap_or(c)
                })
                .collect()
        })
        .collect()
}

fn layout(text: &str) -> String {
    const EN: &str = "qwertyuiop[]asdfghjkl;'zxcvbnm,./";
    const RU: &str = "йцукенгшщзхъфывапролджэячсмитьбю.";
    text.chars()
        .map(|c| {
            // Shift produces punctuation on the English layout for several
            // uppercase Russian letters. The index also folds ё into е.
            let c = match c {
                '`' | '~' => return 'е',
                '{' => '[',
                '}' => ']',
                ':' => ';',
                '"' => '\'',
                '<' => ',',
                '>' => '.',
                _ => c,
            };
            EN.chars()
                .zip(RU.chars())
                .find_map(|(en, ru)| {
                    if c == en {
                        Some(ru)
                    } else if c == ru {
                        Some(en)
                    } else {
                        None
                    }
                })
                .unwrap_or(c)
        })
        .collect()
}

// One substitution, missing/extra letter or adjacent transposition.
// Do not guess short acronyms or change numbers such as DDR generations.
fn typo(a: &str, b: &str) -> bool {
    let mut x = a.chars();
    let mut y = b.chars();
    let n = x.clone().count();
    let m = y.clone().count();
    if n < 4
        || n.abs_diff(m) > 1
        || !a.chars().all(char::is_alphabetic)
        || !b.chars().all(char::is_alphabetic)
    {
        return false;
    }
    loop {
        let (Some(left), Some(right)) = (x.next(), y.next()) else {
            return true;
        };
        if left == right {
            continue;
        }
        return match n.cmp(&m) {
            std::cmp::Ordering::Less => std::iter::once(left).chain(x).eq(y),
            std::cmp::Ordering::Greater => x.eq(std::iter::once(right).chain(y)),
            std::cmp::Ordering::Equal => {
                x.as_str() == y.as_str()
                    || (x.next() == Some(right)
                        && y.next() == Some(left)
                        && x.as_str() == y.as_str())
            }
        };
    }
}

struct Row {
    title: String,
    id: String,
    text: String,
}

impl Row {
    fn contains(&self, word: &str) -> bool {
        if !self.text.contains(word) {
            return false;
        }
        // Short Latin queries are typically technical abbreviations. Match
        // token prefixes (DDR → DDR5), not arbitrary infixes (RAM → frametime).
        !word.is_ascii()
            || word.len() > 4
            || self
                .text
                .split_whitespace()
                .any(|term| term.starts_with(word) || (word == "ram" && term == "vram"))
    }

    fn rank(&self, query: &str, words: &[(&str, Vec<String>)], pass: u8) -> Option<usize> {
        // A recovered shortcut must keep the same primary result as direct input.
        let query = match words {
            [(_, others)] if pass > 0 => others
                .iter()
                .find(|other| self.contains(other))
                .map_or(query, String::as_str),
            _ => query,
        };
        if self.title == query {
            return Some(0);
        }
        if self.title.starts_with(query) {
            return Some(1);
        }
        // Common standalone abbreviations can appear in many related tools.
        // Match their primary page before secondary keyword associations.
        let primary = match query {
            "ssd" | "hdd" | "nvme" | "ссд" | "хдд" => "smart",
            "фпс" | "fps" => "session",
            "пинг" | "ping" | "dns" | "днс" => "network",
            "автозагрузка" => "startupbasic",
            "температура" | "temp" => "sensors",
            _ => query,
        };
        if self.id == primary {
            return Some(2);
        }
        let mut rank = 3;
        let mut corrected = false;
        for (word, others) in words {
            let item = if self.contains(word) {
                *word
            } else if let Some(other) = others.iter().find(|other| self.contains(other)) {
                other.as_str()
            } else if pass == 2
                && !corrected
                && self
                    .text
                    .split_whitespace()
                    .any(|term| typo(word, term) || others.iter().any(|s| typo(s, term)))
            {
                corrected = true;
                rank += 8;
                continue;
            } else {
                return None;
            };
            rank += if self.title.split_whitespace().any(|s| s == item) {
                0
            } else if self.title.split_whitespace().any(|s| s.starts_with(item)) {
                1
            } else if self.text.split_whitespace().any(|s| s == item) {
                2
            } else if self.text.split_whitespace().any(|s| s.starts_with(item)) {
                3
            } else {
                // A match inside another word ("памяти" in "видеопамяти")
                // is a weaker signal than multiple whole keywords.
                6
            };
        }
        Some(rank)
    }
}

pub fn search(query: &str, category: &str, stars: &[String]) -> Vec<&'static Entry> {
    static INDEX: OnceLock<Vec<Row>> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        ALL.iter()
            .map(|e| Row {
                title: fold(e.title),
                id: fold(e.id),
                text: fold(&format!("{} {} {} {}", e.title, e.category, e.terms, e.id)),
            })
            .collect()
    });
    let q = fold(query.trim());
    let mut words = q
        .split_whitespace()
        .map(|word| (word, Vec::new()))
        .collect::<Vec<_>>();
    let mut hits = Vec::new();
    // Only attempt recovery after a full pass over the selected category.
    for pass in 0..=2 {
        if pass == 1 {
            for (word, others) in &mut words {
                *others = alternatives(word);
            }
        }
        for (entry, row) in ALL.iter().zip(index) {
            let favorite = stars
                .iter()
                .position(|id| id == entry.id)
                .unwrap_or(usize::MAX);
            if category == "Избранное" {
                if favorite == usize::MAX {
                    continue;
                }
            } else if !matches!(category, "" | "Все") && category != entry.category {
                continue;
            }
            let rank = if q.is_empty() {
                0
            } else if let Some(rank) = row.rank(&q, &words, pass) {
                rank
            } else {
                continue;
            };
            let indirect = q.is_empty()
                && matches!(entry.host, Host::Page | Host::Workspace | Host::Maintenance);
            hits.push(((rank, favorite, indirect), entry));
        }
        if !hits.is_empty() || q.is_empty() {
            break;
        }
    }
    hits.sort_by_key(|(score, _)| *score);
    hits.into_iter().map(|(_, entry)| entry).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_names_win_even_with_other_favorites() {
        let stars = ALL
            .iter()
            .rev()
            .map(|e| e.id.to_string())
            .collect::<Vec<_>>();
        for entry in ALL {
            assert_eq!(search(entry.title, "", &stars)[0].id, entry.id);
        }
        assert_eq!(search("тест мыш", "", &stars)[0].id, "mouse");
    }
    #[test]
    fn recents_preserve_order_drop_unknown_and_deduplicate() {
        let stars = ["Settings", "pc", "ghost", "pc", "Logs", "audio"].map(String::from);
        let ids = search(" ", "Избранное", &stars)
            .into_iter()
            .map(|e| e.id)
            .collect::<Vec<_>>();
        assert_eq!(ids, ["Settings", "pc", "Logs", "audio"]);
        assert_eq!(search("", "Все", &[]).len(), ALL.len());
        assert_eq!(search("", "", &[])[0].id, "pc-health");
    }
    #[test]
    fn short_codes_match_prefixes_and_related_terms_only() {
        let ids = |q: &str| {
            search(q, "", &[])
                .into_iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("RAM"), ["loadtest", "bench", "gpu-test"]);
        assert_eq!(ids("кфь"), ids("RAM"));
        assert_eq!(ids("VRAM"), ["gpu-test", "bench"]);
        assert_eq!(ids("DDR"), ["loadtest"]);
        assert_eq!(ids("spd"), ["pc"]);
        assert_eq!(ids("frametime"), ["session"]);
        assert!(!ids("ram fps").contains(&"session"));
    }
    #[test]
    fn mixed_alphabet_lookalikes_keep_shortcuts_and_filters() {
        let stars = ["bench", "sensors", "gpu-test", "loadtest"].map(String::from);
        let ids = |q: &str, category: &str| {
            search(q, category, &stars)
                .into_iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>()
        };
        for (typed, expected) in [
            ("СPU", "CPU"),
            ("RАМ", "RAM"),
            ("FРS", "FPS"),
            ("SМАRТ", "SMART"),
            ("мышкa", "мышка"),
            ("тeмпeрaтурa GРU", "температура GPU"),
            ("TМ5", "TM5"),
        ] {
            assert!(!ids(expected, "").is_empty());
            for category in ["", "Диагностика", "Избранное", "Сеть"] {
                assert_eq!(ids(typed, category), ids(expected, category), "{typed}");
            }
        }
        assert!(ids("TМ6", "").is_empty());
    }
    #[test]
    fn ambiguous_mixed_prefix_uses_the_selected_category_and_other_words() {
        let stars = ["Settings".to_string()];
        // The middle e is Latin. English "tem" matches temp, Russian "тем" matches тема.
        for (query, category) in [
            ("тeм", "Клиент"),
            ("тeм", "Избранное"),
            ("тeм оформление", "Все"),
        ] {
            let hits = search(query, category, &stars);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].id, "Settings");
        }
        assert_eq!(search("тeм", "Очистка", &stars)[0].id, "cleanup");
    }
    #[test]
    fn wrong_layout_preserves_shortcut_ranking() {
        let stars = ["health", "gpu-test"].map(String::from);
        let ids = |q: &str| {
            search(q, "", &stars)
                .into_iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids("ыыв"), ids("ssd"));
        assert_eq!(ids("азы"), ids("fps"));
    }
    #[test]
    fn wrong_layout_recovers_shifted_letters_and_yo() {
        for (typed, expected) in [
            (":ehyfk", "Logs"),      // Журнал
            ("J<PJH", "Home"),       // ОБЗОР
            ("n`vyfz", "Settings"),  // тёмная
            (":~CNRBQ", "smart"),    // ЖЁСТКИЙ
            ("{LL", "smart"),        // ХДД
            ("\"rcghtcc", "health"), // Экспресс
        ] {
            assert_eq!(
                search(typed, "", &[]).first().map(|e| e.id),
                Some(expected),
                "{typed}"
            );
        }
    }
    #[test]
    fn layout_aliases_and_fallback() {
        for (q, id) in [
            ("ntvgthfnehf GPU", "sensors"),
            ("цшащ", "wifi"),
            ("цшаш", "wifi"),
            ("сзг", "loadtest"),
            ("микрофно", "audio"),
            ("мышка", "mouse"),
            ("fps", "session"),
            ("ssd", "smart"),
            ("скрытых майнеров", "miner"),
            ("видеокарты тест", "gpu-test"),
            ("ддр5", "loadtest"),
            ("мыши тест", "mouse"),
            ("памяти проверка", "loadtest"),
            ("клавиатра", "keyboard"),
            ("порцессор", "loadtest"),
        ] {
            assert_eq!(search(q, "", &[]).first().map(|e| e.id), Some(id), "{q}");
        }
        assert!(search("DDR6", "", &[]).is_empty());
        assert!(search("мышка", "Сеть", &[]).is_empty());
        assert!(search("клавиатра", "Избранное", &[]).is_empty());
        assert_eq!(search("папки", "", &[]).len(), 1);
    }
}
