//! Exercise native mouse routing on the disposable --smoke window. Capture
//! ordinary actions before dispatch. Protected actions open the actual dialog
//! and are declined. Never start a worker during this sweep.
use super::*;
use std::cell::Cell;
use std::collections::BTreeSet;

thread_local! {
    static CAPTURE: Cell<bool> = const { Cell::new(false) };
    static RECEIVED: Cell<Option<usize>> = const { Cell::new(None) };
    static DECLINE: Cell<Option<&'static str>> = const { Cell::new(None) };
    static POSTED: Cell<bool> = const { Cell::new(false) };
    static RESPONSE: Cell<Option<i32>> = const { Cell::new(None) };
}

pub(super) fn captured(index: usize, cmd: &Cmd) -> bool {
    if !CAPTURE.get() {
        return false;
    }
    RECEIVED.set(Some(index));
    // A changed hit map must never dispatch a different command during a probe.
    !matches!(cmd, Cmd::Run(key) if DECLINE.get() == Some(*key))
}

pub(in crate::desktop) fn probing() -> bool {
    CAPTURE.get()
}

pub(in crate::desktop) fn record_dialog_result(result: i32) {
    if probing() && DECLINE.get().is_some() {
        RESPONSE.set(Some(result));
    }
}

unsafe extern "system" fn answer_no(owner: HWND, _: u32, _: usize, _: u32) {
    if DECLINE.get().is_none() || POSTED.get() {
        return;
    }
    let popup = GetWindow(owner, GW_ENABLEDPOPUP);
    if popup.is_null() || popup == owner || GetWindow(popup, GW_OWNER) != owner {
        return;
    }
    let no = GetDlgItem(popup, IDNO);
    if !no.is_null() && PostMessageW(popup, WM_COMMAND, IDNO as usize, no as LPARAM) != 0 {
        POSTED.set(true);
    }
}

fn app<T>(inspect: impl FnOnce(&mut App) -> T) -> T {
    APP.with(|slot| inspect(slot.borrow_mut().as_mut().expect("attached smoke desktop")))
}

unsafe fn mouse(hwnd: HWND, Area(x, y, w, h): Area) {
    let point = (((y + BAR + h / 2) << 16) | (x + w / 2)) as LPARAM;
    SendMessageW(hwnd, WM_LBUTTONDOWN, 1, point);
    SendMessageW(hwnd, WM_LBUTTONUP, 0, point);
}

#[derive(Default)]
struct Coverage {
    clicks: usize,
    dialogs: usize,
    profiles: BTreeSet<usize>,
    cards: BTreeSet<&'static str>,
    actions: BTreeMap<&'static str, BTreeSet<&'static str>>,
}

impl Coverage {
    unsafe fn sweep_pages(&mut self, hwnd: HWND) -> Fallible<()> {
        let (page, count, rows) = app(|a| (a.page, a.count(), a.rows()));
        for offset in (0..count.max(1)).step_by(rows) {
            if offset > 0 {
                let area = app(|a| {
                    a.hits
                        .iter()
                        .find_map(|(area, cmd)| matches!(cmd, Cmd::Next(1)).then_some(*area))
                })
                .ok_or_else(|| format!("Нет следующей страницы {page}"))?;
                mouse(hwnd, area);
            }
            if app(|a| a.page != page || a.offset != offset) {
                return Err(format!("Не открыта страница {page} с позиции {offset}"));
            }
            self.sweep(hwnd)?;
        }
        Ok(())
    }

    unsafe fn sweep(&mut self, hwnd: HWND) -> Fallible<()> {
        UpdateWindow(hwnd);
        let (page, hits, actions) = app(|a| (a.page, a.hits.clone(), a.actions()));
        if hits.is_empty() {
            return Err(format!("Нет активных кнопок: {page}"));
        }
        for (i, (area, cmd)) in hits.iter().enumerate() {
            let mut decline = None;
            if let Cmd::Run(key) = cmd {
                if *key == "telegram" || actions.iter().any(|a| a.0 == *key && a.2) {
                    decline = Some(*key);
                }
                if actions.iter().any(|a| a.0 == *key) {
                    self.actions.entry(page).or_default().insert(key);
                }
            }
            if decline.is_some() && SetTimer(hwnd, 71, 25, Some(answer_no)) == 0 {
                return Err("Не запущен таймер проверки диалога".into());
            }
            RECEIVED.set(None);
            POSTED.set(false);
            RESPONSE.set(None);
            DECLINE.set(decline);
            CAPTURE.set(true);
            mouse(hwnd, *area);
            CAPTURE.set(false);
            DECLINE.set(None);
            if decline.is_some() {
                KillTimer(hwnd, 71);
                // Posting IDNO is asynchronous. Only MessageBoxW's return value
                // confirms which answer the application actually received.
                if RESPONSE.get() != Some(IDNO) {
                    return Err(format!(
                        "Не проверен отказ: {page}/{cmd:?}, кнопка {:?}, отправлено {}, ответ {:?}",
                        RECEIVED.get(),
                        POSTED.get(),
                        RESPONSE.get()
                    ));
                }
                self.dialogs += 1;
            }
            if RECEIVED.get() != Some(i) || app(|a| a.busy() || a.page != page || a.press.is_some())
            {
                return Err(format!("Неверная обработка нажатия: {page}/{cmd:?}"));
            }
            self.clicks += 1;
            if let Cmd::Profile(index) = cmd {
                self.profiles.insert(*index);
            }
            if page == "Home" && area.0 >= app(|a| a.side()) {
                for (id, _, target, _) in workspace::CARDS {
                    let matched = match id {
                        "telegram" => matches!(cmd, Cmd::Run("telegram")),
                        "favorites" => matches!(cmd, Cmd::Favorites),
                        _ => matches!(cmd, Cmd::Page(p) if *p == target),
                    };
                    if matched {
                        self.cards.insert(id);
                    }
                }
            }
            if decline.is_some() {
                UpdateWindow(hwnd);
            }
        }
        for (key, _, _) in actions {
            if !hits
                .iter()
                .any(|(_, c)| matches!(c, Cmd::Run(k) if *k==key))
            {
                return Err(format!("Нет кнопки {page}/{key}"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn dialog_probe_tracks_the_actual_response_and_blocks_unexpected_commands() {
    CAPTURE.set(true);
    DECLINE.set(Some("observe"));
    assert!(captured(1, &Cmd::Page("Home")));
    assert!(captured(2, &Cmd::Run("other")));
    assert!(!captured(3, &Cmd::Run("observe")));
    POSTED.set(true);
    assert_eq!(RESPONSE.get(), None);
    record_dialog_result(IDYES);
    assert_ne!(RESPONSE.get(), Some(IDNO));
    POSTED.set(false);
    record_dialog_result(IDNO);
    assert_eq!(RESPONSE.get(), Some(IDNO));
    CAPTURE.set(false);
    DECLINE.set(None);
    RESPONSE.set(None);
    RECEIVED.set(None);
}

// Use the native mouse path here: invoking click() alone skips the focus
// transfer on WM_LBUTTONUP, hiding broken keyboard input after navigation.
unsafe fn check_search_mouse(hwnd: HWND) -> Fallible<()> {
    let field = app(|a| {
        a.click(Cmd::Search);
        a.field
    });
    set(field, "джиттер");
    let press = |find: fn(&Cmd) -> bool| -> Fallible<()> {
        UpdateWindow(hwnd);
        let area = app(|a| {
            a.hits
                .iter()
                .find_map(|(area, cmd)| find(cmd).then_some(*area))
        })
        .ok_or("Нет кнопки перехода из поиска")?;
        mouse(hwnd, area);
        Ok(())
    };
    press(|cmd| matches!(cmd, Cmd::Category("Очистка")))?;
    if GetFocus() != field || get(field) != "джиттер" {
        return Err("Смена категории прервала ввод поискового запроса".into());
    }
    press(|cmd| matches!(cmd, Cmd::History(-1)))?;
    if GetFocus() != field || !app(|a| a.category.is_empty()) {
        return Err("При возврате из категории потерян фокус поиска".into());
    }
    SendMessageW(field, WM_CHAR, 'ы' as usize, 1);
    if get(field) != "джиттеры" || !app(|a| a.query == "джиттеры") {
        return Err("При возврате к поиску курсор не в конце запроса".into());
    }
    UpdateWindow(hwnd);
    let clear = app(|a| {
        a.hits
            .iter()
            .find_map(|(area, cmd)| matches!(cmd, Cmd::ClearQuery).then_some(*area))
    })
    .ok_or("Нет кнопки очистки поиска")?;
    for point in [(-1, -1), (clear.0 + 5, clear.1 + 5), (-1, -1)] {
        UpdateWindow(hwnd);
        app(|a| a.point(point));
        if point != (-1, -1) {
            let mut dirty = RECT::default();
            if GetUpdateRect(hwnd, &mut dirty, 0) == 0 || dirty.bottom < app(|a| a.h + BAR - 10) {
                return Err("Не обновлена подсказка кнопки очистки поиска".into());
            }
        }
    }
    press(|cmd| matches!(cmd, Cmd::ClearQuery))?;
    if GetFocus() != field || !get(field).is_empty() || app(|a| a.busy()) {
        return Err("Не удалось продолжить ввод после очистки поиска".into());
    }
    Ok(())
}

pub(super) unsafe fn run(hwnd: HWND) -> Fallible<Value> {
    check_search_mouse(hwnd)?;
    let mut coverage = Coverage::default();
    let mut opened = BTreeSet::new();
    // Include optional cards and all reorder buttons in the disposable layout.
    let original_cards = app(|a| {
        let all = workspace::CARDS.iter().map(|c| c.0.to_owned()).collect();
        std::mem::replace(&mut a.layout.visible_cards, all)
    });
    app(|a| a.click(Cmd::Search));
    let entries = app(|a| a.tool_items());
    for (index, entry) in entries.iter().enumerate() {
        app(|a| {
            a.click(Cmd::Search);
            a.click(Cmd::SelectTool(index));
        });
        UpdateWindow(hwnd);
        let row = app(|a| {
            a.hits.iter().find_map(|(area, cmd)| {
                (area.0 >= a.side()
                    && area.1 >= 222
                    && matches!(cmd,Cmd::Page(id) if *id==entry.id))
                .then_some(*area)
            })
        })
        .ok_or_else(|| format!("Нет строки {}", entry.id))?;
        mouse(hwnd, row);
        if app(|a| a.page != entry.id || a.busy()) || !opened.insert(entry.id) {
            return Err(format!("Не открыт инструмент {}", entry.id));
        }
        if matches!(entry.id, "Home" | "Strategies") {
            coverage.sweep_pages(hwnd)?;
        } else {
            coverage.sweep(hwnd)?;
        }
    }
    app(|a| {
        a.layout.visible_cards = original_cards;
        a.click(Cmd::Search);
    });
    coverage.sweep_pages(hwnd)?;
    for page in ["ports", "lists"] {
        app(|a| a.click(Cmd::Page(page)));
        coverage.sweep(hwnd)?;
    }
    if coverage.cards.len() != workspace::CARDS.len()
        || !coverage
            .profiles
            .iter()
            .copied()
            .eq(0..connection::profiles().len())
    {
        return Err("Проверены не все карточки обзора или профили".into());
    }
    let mut routes = 0;
    for entry in catalog::ALL {
        if let Some(module) = catalog::module(entry.id) {
            for (key, _, _) in (module.actions)(entry.id) {
                if !coverage
                    .actions
                    .get(entry.id)
                    .is_some_and(|keys| keys.contains(key))
                {
                    return Err(format!("Пропущено нажатие {}/{key}", entry.id));
                }
                routes += 1;
            }
        }
    }
    if opened.len() != catalog::ALL.len() {
        return Err("Неполный обход каталога".into());
    }
    app(|a| {
        a.click(Cmd::Page("Home"));
        a.nav = Default::default();
    });
    Ok(
        json!({"opened":opened,"mouseRoutes":routes,"buttonReleases":coverage.clicks,
              "actionKeys":coverage.actions,
              "declinedDialogs":coverage.dialogs,"cards":coverage.cards,
              "profiles":coverage.profiles.len()}),
    )
}
