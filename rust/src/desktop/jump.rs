//! Native tools switcher. A successful MF_POPUP append transfers ownership of
//! the child to its parent. All other paths release each handle independently.
use super::*;
use std::collections::BTreeSet;
use x2zapret_rust::catalog::jump::{by_number, groups, number};

struct Popup(HMENU);
impl Drop for Popup {
    fn drop(&mut self) {
        // SAFETY: this wrapper owns the root and all successfully attached children.
        unsafe {
            DestroyMenu(self.0);
        }
    }
}

impl Popup {
    unsafe fn new() -> Fallible<Self> {
        let handle = CreatePopupMenu();
        if handle.is_null() {
            return Err("Не удалось создать меню инструментов.".into());
        }
        Ok(Self(handle))
    }

    unsafe fn append(&self, flags: u32, id: usize, title: &str) -> Fallible<()> {
        let text = wide(&title.replace('&', "&&"));
        if AppendMenuW(self.0, flags, id, text.as_ptr()) == 0 {
            return Err("Не удалось добавить пункт меню.".into());
        }
        Ok(())
    }

    unsafe fn entry(&self, entry: &catalog::Entry, app: &App) -> Fallible<()> {
        let id = number(entry.id).ok_or("Нет номера инструмента.")?;
        let flags = if entry.id == app.page {
            MF_CHECKED
        } else {
            MF_STRING
        };
        let shortcut = app
            .layout
            .favorites
            .iter()
            .take(9)
            .position(|s| s == entry.id);
        let title = shortcut.map_or_else(
            || entry.title.to_owned(),
            |i| format!("{}\tCtrl+{}", entry.title, i + 1),
        );
        self.append(flags, id, &title)
    }

    unsafe fn attach(&self, title: &str, child: Self) -> Fallible<()> {
        self.append(MF_POPUP, child.0 as usize, title)?;
        std::mem::forget(child);
        Ok(())
    }
}

fn shortcut_group(title: &str) -> bool {
    matches!(title, "Избранное" | "Недавние")
}

impl App {
    unsafe fn jump_menu(&self) -> Fallible<(Popup, usize)> {
        let root = Popup::new()?;
        let sections = groups(&self.layout.favorites, &self.nav.recent);
        let mut quick = BTreeSet::new();
        for entry in sections
            .iter()
            .filter(|g| shortcut_group(g.title))
            .flat_map(|g| g.entries.iter())
        {
            if quick.insert(entry.id) {
                root.entry(entry, self)?;
            }
            if quick.len() == 5 {
                break;
            }
        }
        if !quick.is_empty() {
            root.append(MF_SEPARATOR, 0, "")?;
        }
        let first_group = quick.len() + usize::from(!quick.is_empty());
        // Keep category order identical to Tools. Full personal collections
        // remain available even if they did not fit in the shortcuts above.
        for personal in [false, true] {
            for group in sections
                .iter()
                .filter(|g| shortcut_group(g.title) == personal)
            {
                let child = Popup::new()?;
                for entry in &group.entries {
                    child.entry(entry, self)?;
                }
                root.attach(group.title, child)?;
            }
        }
        Ok((root, first_group))
    }

    pub(super) unsafe fn show_jump(&mut self) {
        let (root, _) = match self.jump_menu() {
            Ok(menu) => menu,
            Err(e) => {
                self.say(true, e);
                return;
            }
        };
        let mut rect = RECT::default();
        if GetClientRect(self.hwnd, &mut rect) == 0 || rect.right < 1 || rect.bottom < 1 {
            return;
        }
        let mut anchor = self
            .hits
            .iter()
            .find_map(|(area, cmd)| {
                let Area(x, y, _, h) = *area;
                (matches!(cmd, Cmd::Jump)
                    && self.page != "compact"
                    && x >= 0
                    && x < rect.right
                    && y >= 0
                    && y + h + shell::BAR < rect.bottom)
                    .then_some(POINT {
                        x,
                        y: y + h + shell::BAR,
                    })
            })
            .unwrap_or(POINT {
                x: rect.right / 2,
                y: rect.bottom / 3,
            });
        if ClientToScreen(self.hwnd, &mut anchor) == 0 {
            return;
        }
        // No WM_COMMAND dispatch from the popup's modal loop. Release the
        // entire tree before a possible unsaved-changes dialog or navigation.
        let choice = TrackPopupMenu(
            root.0,
            TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_WORKAREA,
            anchor.x,
            anchor.y,
            0,
            self.hwnd,
            null(),
        );
        drop(root);
        if choice > 0
            && let Some(entry) = by_number(choice as usize)
        {
            self.click(Cmd::JumpTo(entry.id));
        }
    }

    pub(super) unsafe fn smoke_menu(&self) -> Fallible<usize> {
        let (root, first) = self.jump_menu()?;
        let groups = groups(&self.layout.favorites, &self.nav.recent);
        if GetMenuItemCount(root.0) != (first + groups.len()) as i32 {
            return Err("Неверное количество разделов меню.".into());
        }
        let mut seen = BTreeSet::new();
        let ordered = groups
            .iter()
            .filter(|g| !shortcut_group(g.title))
            .chain(groups.iter().filter(|g| shortcut_group(g.title)));
        for (index, group) in ordered.enumerate() {
            let pos = (first + index) as i32;
            let submenu = GetSubMenu(root.0, pos);
            if submenu.is_null() || GetMenuItemCount(submenu) != group.entries.len() as i32 {
                return Err(format!("Неполное подменю {}", group.title));
            }
            let mut title = [0u16; 128];
            let n = GetMenuStringW(
                root.0,
                pos as u32,
                title.as_mut_ptr(),
                title.len() as i32,
                MF_BYPOSITION,
            );
            if n <= 0 || String::from_utf16_lossy(&title[..n as usize]) != group.title {
                return Err("Неверное название подменю.".into());
            }
            for (i, expected) in group.entries.iter().enumerate() {
                let id = GetMenuItemID(submenu, i as i32) as usize;
                let entry = by_number(id).ok_or("Неизвестная команда меню.")?;
                let state = GetMenuState(submenu, i as u32, MF_BYPOSITION);
                if entry.id != expected.id
                    || number(entry.id) != Some(id)
                    || state == u32::MAX
                    || (state & MF_CHECKED != 0) != (entry.id == self.page)
                {
                    return Err(format!("Неверная команда меню {}", expected.id));
                }
                if !shortcut_group(group.title)
                    && (group.title != entry.category || !seen.insert(entry.id))
                {
                    return Err(format!("Неверная категория для {}", entry.id));
                }
            }
        }
        if seen.len() != catalog::ALL.len() || catalog::ALL.iter().any(|e| !seen.contains(e.id)) {
            return Err("В меню доступны не все инструменты.".into());
        }
        Ok(seen.len())
    }
}
