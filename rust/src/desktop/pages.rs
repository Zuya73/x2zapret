//! Bind native fields to the selected page without exporting hints or unfinished results.
use super::*;
impl App {
    pub(super) fn can_export(&self) -> bool {
        self.has_report && self.job.as_ref().is_none_or(|job| job.id != self.page)
    }
    pub(super) fn empty_report_hint(&self) -> &'static str {
        match self.page {
            "Tests" => {
                "Начните с быстрой проверки. Здесь появятся результаты сравнения и рекомендация."
            }
            "Diagnostics" => "Выберите проверку. Результаты появятся здесь.",
            "Logs" | "notifications" if !self.query.is_empty() || self.only_errors => {
                "Записей по этому фильтру нет."
            }
            "Logs" => "События текущего сеанса появятся здесь.",
            "notifications" => "Пока нет уведомлений.",
            page if catalog::module(page).is_some() => {
                "Выберите действие выше, чтобы получить отчёт."
            }
            _ => "",
        }
    }
    pub(super) fn output(&mut self) {
        let text = match self.page {
            "lists" => {
                match fs::read_to_string(self.data.join("lists").join(settings::LISTS[self.list])) {
                    Ok(s) => s.trim_start_matches('\u{feff}').into(),
                    Err(e) => {
                        self.say(true, err(e));
                        String::new()
                    }
                }
            }
            "notifications" => {
                let q = self.query.to_lowercase();
                self.notices
                    .iter()
                    .rev()
                    .filter(|r| {
                        (!self.only_errors || r.1 == workspace::CHANNELS[0])
                            && (q.is_empty() || r.2.to_lowercase().contains(&q))
                    })
                    .map(|r| format!("{}  ·  {}", r.1, r.2))
                    .collect::<Vec<_>>()
                    .join("\n\n")
            }
            "Logs" => {
                let query = self.query.to_lowercase();
                self.logs
                    .iter()
                    .rev()
                    .filter(|(bad, text)| {
                        (!self.only_errors || *bad)
                            && (query.is_empty() || text.to_lowercase().contains(&query))
                    })
                    .map(|(_, text)| text.as_str())
                    .collect::<Vec<_>>()
                    .join("\n\n")
            }
            _ => self.results.get(self.page).cloned().unwrap_or_default(),
        };
        self.has_report = !text.trim().is_empty() && self.page != "lists";
        set(self.report, &text);
        self.edited_list = if self.page == "lists" {
            Some(get(self.report))
        } else {
            None
        };
    }
    pub(super) fn port_key(&self) -> &'static str {
        if self.list == 0 {
            "tcpPorts"
        } else {
            "udpPorts"
        }
    }
    pub(super) fn port_value(&self) -> &str {
        self.opts[self.port_key()].as_str().unwrap_or("")
    }
    pub(super) fn load_ports(&mut self) {
        self.original_ports = self.port_value().to_owned();
        set(self.field, &self.original_ports);
    }
    pub(super) fn editor_tabs(&self) -> usize {
        match self.page {
            "ports" => 2,
            "lists" => settings::LISTS.len(),
            _ => 0,
        }
    }
    pub(super) fn goto(&mut self, id: &'static str) {
        self.goto_view(id, 0, None);
    }
    pub(super) fn goto_view(
        &mut self,
        id: &'static str,
        tab: usize,
        filter: Option<(String, bool)>,
    ) {
        let restore = if id == "Tools" {
            self.tools_return.take()
        } else {
            None
        };
        if self.page == "Tools" && catalog::find(id).is_some() {
            self.tools_return = Some(self.selection());
        } else if catalog::module(id).is_none() {
            self.tools_return = None;
        }
        if catalog::module(self.page).is_some() {
            self.params.insert(self.page, get(self.field));
        }
        let compact = self.page == "compact";
        if self.page == "welcome" && id != "welcome" && !self.layout.welcomed {
            self.layout.welcomed = true;
            let _ = self.layout.save(&self.data);
        }
        self.page = id;
        if id == "notifications" {
            self.unread = 0;
        }
        self.wheel = 0;
        self.list = tab.min(self.editor_tabs().saturating_sub(1));
        // Only a history visit carries a filter. A fresh page must not inherit
        // "errors only" from the other report and silently hide new notices.
        (self.query, self.only_errors) = filter.unwrap_or_default();
        self.offset = 0;
        self.category = "";
        self.cursor = 0;
        self.focus = None;
        if id == "ports" {
            self.load_ports();
        } else if matches!(id, "Tools" | "Logs" | "notifications") {
            set(self.field, &self.query);
        } else {
            set(self.field, self.params.get(id).map_or("", String::as_str));
        }
        if compact != (id == "compact") {
            unsafe {
                self.resize_compact();
            }
        }
        if let Some(selection) = restore {
            self.restore_selection(selection);
        }
        self.output();
    }
}
