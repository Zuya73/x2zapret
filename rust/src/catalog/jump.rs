//! Shared ordering for the Tools filters and the quick-access menu. Numbers
//! always refer to the unfiltered catalog, regardless of favorites or history.
use super::{ALL, Entry, search};

pub const CATEGORIES: &[&str] = &[
    "Сеть",
    "Оборудование",
    "Система",
    "Игровые",
    "Диагностика",
    "Накопители",
    "Очистка",
    "Программы",
    "Клиент",
    "История",
];

#[derive(Debug)]
pub struct Group {
    pub title: &'static str,
    pub entries: Vec<&'static Entry>,
}

pub fn groups(favorites: &[String], recent: &[String]) -> Vec<Group> {
    let mut result = Vec::with_capacity(CATEGORIES.len() + 2);
    for (title, ids) in [("Избранное", favorites), ("Недавние", recent)] {
        let entries = search("", "Избранное", ids);
        if !entries.is_empty() {
            result.push(Group { title, entries });
        }
    }
    for &title in CATEGORIES {
        let entries = ALL.iter().filter(|e| e.category == title).collect();
        result.push(Group { title, entries });
    }
    result
}

pub fn by_number(index: usize) -> Option<&'static Entry> {
    ALL.get(index.checked_sub(1)?)
}

pub fn number(id: &str) -> Option<usize> {
    ALL.iter().position(|e| e.id == id).map(|i| i + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn stable_one_based_numbers_and_invalid_input() {
        assert!(by_number(0).is_none());
        assert!(by_number(ALL.len() + 1).is_none());
        assert!(by_number(usize::MAX).is_none());
        assert!(number("unknown").is_none());
        for (i, e) in ALL.iter().enumerate() {
            assert_eq!(number(e.id), Some(i + 1));
            assert_eq!(by_number(i + 1).unwrap().id, e.id);
        }
    }

    #[test]
    fn categories_cover_every_tool_once() {
        let menu = groups(&[], &["removed".into()]);
        assert_eq!(menu.len(), CATEGORIES.len());
        let mut ids = BTreeSet::new();
        for (group, &title) in menu.iter().zip(CATEGORIES) {
            assert_eq!(group.title, title);
            assert!(!group.entries.is_empty());
            for e in &group.entries {
                assert_eq!(e.category, title);
                assert!(ids.insert(e.id));
            }
        }
        assert_eq!(ids.len(), ALL.len());
    }

    #[test]
    fn personal_groups_preserve_independent_order_and_skip_stale_ids() {
        let favorites = ["Settings", "pc", "removed", "pc", "Logs"].map(String::from);
        let recent = ["removed", "Logs", "pc", "Logs", "Settings"].map(String::from);
        let menu = groups(&favorites, &recent);
        assert_eq!(menu.len(), CATEGORIES.len() + 2);
        let ids = |i: usize| menu[i].entries.iter().map(|e| e.id).collect::<Vec<_>>();
        assert_eq!(menu[0].title, "Избранное");
        assert_eq!(ids(0), ["Settings", "pc", "Logs"]);
        assert_eq!(menu[1].title, "Недавние");
        assert_eq!(ids(1), ["Logs", "pc", "Settings"]);
        assert_eq!(groups(&[], &recent)[0].title, "Недавние");
        assert_eq!(groups(&favorites, &[])[0].title, "Избранное");
    }
}
