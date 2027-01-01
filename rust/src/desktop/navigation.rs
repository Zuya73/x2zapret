//! Only navigation state lives here. Going back never repeats an action.
//! Input values and reports remain owned by pages, and recent IDs live in RAM.
use super::*;

const LIMIT: usize = 48;
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Selection {
    query: String,
    category: &'static str,
    index: usize,
    // Keep the result order stable while a visit changes the recent list.
    items: Vec<&'static str>,
}

#[derive(PartialEq, Eq)]
struct Visit {
    page: &'static str,
    catalog: Option<Selection>,
    offset: usize,
    tab: usize,
    filter: Option<(String, bool)>,
}
#[derive(Default)]
pub(super) struct Navigation {
    back: Vec<Visit>,
    next: Vec<Visit>,
    pub(super) recent: Vec<String>,
}

fn push(items: &mut Vec<Visit>, visit: Visit) {
    if items.last() == Some(&visit) {
        return;
    }
    if items.len() >= LIMIT {
        items.remove(0);
    }
    items.push(visit);
}
impl App {
    pub(super) fn catalog_return_label(&self) -> &'static str {
        match self.tools_return.as_ref() {
            Some(view) if !view.query.is_empty() => "К результатам",
            Some(view) if view.category == "Избранное" => "К избранному",
            Some(view) if view.category == "Недавние" => "К недавним",
            _ => "К инструментам",
        }
    }

    pub(super) fn tool_items(&self) -> Vec<&'static catalog::Entry> {
        if self.category == "Недавние" {
            catalog::search(&self.query, "Избранное", &self.nav.recent)
        } else {
            catalog::search(&self.query, self.category, &self.layout.favorites)
        }
    }
    pub(super) fn choose_tool(&mut self, index: usize) {
        if self.page != "Tools" {
            return;
        }
        self.cursor = index.min(self.count().saturating_sub(1));
        let size = self.rows();
        self.offset = self.cursor / size * size;
    }
    pub(super) fn selection(&self) -> Selection {
        Selection {
            category: self.category,
            query: self.query.clone(),
            index: self.cursor,
            items: self.tool_items().iter().map(|e| e.id).collect(),
        }
    }
    pub(super) fn restore_selection(&mut self, selection: Selection) {
        self.category = selection.category;
        // Reordering favorites leaves the query intact. Rewriting the same
        // EDIT text would discard both the selection and the undo history.
        if self.query != selection.query {
            self.query = selection.query;
            set(self.field, &self.query);
        }
        let index = selection
            .items
            .get(selection.index)
            .and_then(|id| self.tool_items().iter().position(|e| e.id == *id))
            .unwrap_or(selection.index);
        self.choose_tool(index);
    }
    fn visit(&self) -> Visit {
        Visit {
            page: self.page,
            catalog: if self.page == "Tools" {
                Some(self.selection())
            } else {
                self.tools_return.clone()
            },
            offset: self.offset,
            tab: self.list,
            filter: matches!(self.page, "Logs" | "notifications")
                .then(|| (self.query.clone(), self.only_errors)),
        }
    }
    // Re-selecting the open result is not a new visit. Preserve the search or
    // collection that owns its return link and its adjacent tools.
    fn is_current_result(&self, id: &str) -> bool {
        self.page == id
            && self
                .tools_return
                .as_ref()
                .is_some_and(|view| view.items.get(view.index).copied() == Some(id))
    }
    pub(super) fn jump_to(&mut self, id: &'static str) -> Fallible<()> {
        if self.is_current_result(id) {
            self.remember(id);
            return Ok(());
        }
        let entry = catalog::find(id).ok_or("Инструмент недоступен")?;
        let items: Vec<_> = catalog::search("", entry.category, &self.layout.favorites)
            .into_iter()
            .map(|e| e.id)
            .collect();
        let index = items
            .iter()
            .position(|&e| e == id)
            .ok_or("Не найдена категория инструмента")?;
        self.open_selection(Selection {
            category: entry.category,
            index,
            items,
            ..Default::default()
        });
        Ok(())
    }
    fn open_selection(&mut self, view: Selection) {
        let id = view.items[view.index];
        if self.page != id {
            self.navigate(id);
        }
        self.remember(id);
        self.tools_return = Some(view);
    }
    fn remember(&mut self, id: &'static str) {
        self.nav.recent.retain(|entry| entry != id);
        self.nav.recent.insert(0, id.into());
        self.nav.recent.truncate(12);
    }
    pub(super) fn open_page(&mut self, id: &'static str) {
        // Ctrl+F and the active sidebar button refresh the current report.
        // Keep both its filters and the selection to return to in Tools.
        if self.page == id && matches!(id, "Logs" | "notifications") {
            self.output();
            return;
        }
        if self.is_current_result(id) {
            return;
        }
        let recent =
            catalog::module(id).is_some() || (self.page == "Tools" && catalog::find(id).is_some());
        self.navigate(id);
        if recent {
            self.remember(id);
        }
    }
    fn navigate(&mut self, id: &'static str) {
        if self.page == "Tools"
            && catalog::find(id).is_some()
            && let Some(i) = self.tool_items().iter().position(|e| e.id == id)
            && (self.offset..self.offset + self.rows()).contains(&i)
        {
            self.cursor = i;
        }
        if self.page != id
            || (id == "Tools"
                && (!self.query.is_empty() || !self.category.is_empty() || self.cursor != 0))
        {
            self.save_visit();
        }
        self.goto(id);
    }
    fn save_visit(&mut self) {
        let visit = self.visit();
        push(&mut self.nav.back, visit);
        self.nav.next.clear();
    }

    // Category buttons filter the current search. Sidebar shortcuts start a
    // fresh collection. Either action should be reversible in one step.
    pub(super) fn change_category(&mut self, category: &'static str) {
        if self.page == "Tools" && self.category != category {
            self.save_visit();
            self.category = category;
            self.choose_tool(0);
        }
    }
    pub(super) fn history_available(&self, dir: i32) -> bool {
        if dir < 0 {
            !self.nav.back.is_empty()
        } else {
            !self.nav.next.is_empty()
        }
    }
    pub(super) fn move_history(&mut self, dir: i32) {
        let Some(target) = (if dir < 0 {
            self.nav.back.pop()
        } else {
            self.nav.next.pop()
        }) else {
            return;
        };
        let now = self.visit();
        push(
            if dir < 0 {
                &mut self.nav.next
            } else {
                &mut self.nav.back
            },
            now,
        );
        self.tools_return = None;
        self.goto_view(target.page, target.tab, target.filter);
        if target.page == "Tools" {
            self.restore_selection(target.catalog.unwrap_or_default());
        } else {
            self.tools_return = target.catalog;
            if matches!(self.page, "Home" | "Strategies") {
                self.offset = target.offset;
            }
        }
    }
    pub(super) fn open_catalog(&mut self, category: &'static str) {
        if self.page != "Tools" {
            self.open_page("Tools");
        } else if self.category != category || !self.query.is_empty() || self.cursor != 0 {
            self.save_visit();
        }
        self.restore_selection(Selection {
            category,
            ..Default::default()
        });
    }
}

impl App {
    pub(super) fn siblings(&self) -> Option<(usize, usize)> {
        let list = &self.tools_return.as_ref()?.items;
        if list.len() < 2 {
            return None;
        }
        Some((list.iter().position(|id| *id == self.page)?, list.len()))
    }
    pub(super) fn adjacent(&mut self, step: isize) {
        let Some((index, len)) = self.siblings() else {
            return;
        };
        let Some(n) = index.checked_add_signed(step).filter(|n| *n < len) else {
            return;
        };
        if let Some(mut view) = self.tools_return.clone() {
            view.index = n;
            self.open_selection(view);
        }
    }
    pub(super) fn sibling_controls(&self, c: &mut Canvas, right: i32, y: i32) -> i32 {
        let Some((i, len)) = self.siblings() else {
            return 0;
        };
        for (x, d, label, active) in [
            (right - 140, -1, "‹", i > 0),
            (right - 34, 1, "›", i + 1 < len),
        ] {
            let area = Area(x, y, 34, 32);
            if active {
                c.button(area, label, Cmd::Adjacent(d), false)
            } else {
                c.text(area, label, 16, c.style.muted, 2);
            }
        }
        c.text(
            Area(right - 106, y, 72, 32),
            &format!("{} / {}", i + 1, len),
            13,
            c.style.muted,
            2,
        );
        150
    }
    pub(super) fn history_controls(&self, c: &mut Canvas) {
        let narrow = self.layout.narrow;
        for (i, (dir, full, icon)) in [(-1, "←  Назад", "←"), (1, "Вперёд  →", "→")]
            .into_iter()
            .enumerate()
        {
            let (area, label) = if narrow {
                (Area(4 + i as i32 * 34, 51, 30, 32), icon)
            } else {
                (Area(12 + i as i32 * 100, 58, 94, 34), full)
            };
            if self.history_available(dir) {
                c.button(area, label, Cmd::History(dir), false);
            } else {
                c.text(
                    area,
                    label,
                    13,
                    draw::blend(c.style.side, c.style.muted, 0.65),
                    2,
                );
            }
        }
    }
    pub(super) fn catalog_pages(&self, c: &mut Canvas, x: i32, y: i32, width: i32, n: usize) {
        let rows = self.rows();
        let pages = n.div_ceil(rows);
        let page = self.offset / rows;
        let muted = c.style.muted;
        if pages <= 1 {
            if n > 0 {
                c.text(
                    Area(x, y, width, 36),
                    &format!("Найдено · {n}"),
                    13,
                    muted,
                    2,
                );
            }
            return;
        }
        for (left, dir, label, enabled) in [
            (x, -1, "Предыдущая", page > 0),
            (x + width - 104, 1, "Следующая", page + 1 < pages),
        ] {
            let area = Area(left, y, 104, 36);
            if enabled {
                c.button(area, label, Cmd::Next(dir), false)
            } else {
                c.text(area, label, 13, muted, 2)
            }
        }
        let limit = ((width - 224) / 38).max(1) as usize;
        let visible = limit.min(pages);
        let first = page.saturating_sub(visible / 2).min(pages - visible);
        let start = x + (width - 38 * visible as i32 + 4) / 2;
        for i in 0..visible {
            let p = first + i;
            c.button(
                Area(start + 38 * i as i32, y, 34, 36),
                &(p + 1).to_string(),
                Cmd::SelectTool(p * rows),
                p == page,
            );
        }
    }
}
