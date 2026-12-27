mod archive;
mod backup;
mod clock;
mod files;
mod transport;
#[cfg(windows)]
mod unpack;
mod updates;

use crate::api::{Action, Context, Report};
use std::sync::Mutex;

const VERSION: &str = env!("CARGO_PKG_VERSION");
type ResultOf<T> = Result<T, String>;
static BUSY: Mutex<()> = Mutex::new(());
static STATUS: Mutex<Option<String>> = Mutex::new(None);

pub fn progress() -> Option<String> {
    STATUS.lock().ok()?.clone()
}
fn stage(text: impl Into<String>) {
    if let Ok(mut value) = STATUS.lock() {
        *value = Some(text.into());
    }
}
struct ResetProgress;
impl Drop for ResetProgress {
    fn drop(&mut self) {
        if let Ok(mut value) = STATUS.lock() {
            *value = None;
        }
    }
}

pub fn actions(id: &str) -> Vec<Action> {
    match id {
        "updates" => vec![
            ("check", "Проверить сейчас", false),
            ("status", "Настройки обновлений", false),
            ("download", "Скачать обновление", true),
            ("repair", "Восстановить версию", true),
            ("rollback", "Откатить версию", true),
            ("stable", "Стабильный канал", true),
            ("beta", "Бета-канал", true),
            ("pause", "Отложить на сутки", true),
            ("resume", "Снять отсрочку", true),
            ("toggle", "Вкл. / выкл. автопроверку", true),
        ],
        "backups" => vec![
            ("history", "Мои копии", false),
            ("create", "Создать копию", true),
            ("compare", "Сравнить", false),
            ("export", "Экспорт JSON", true),
            ("import", "Импорт JSON", true),
            ("restore", "Восстановить", true),
        ],
        _ => vec![],
    }
}

pub fn hint(id: &str) -> &'static str {
    match id {
        "updates" => {
            "Поле можно оставить пустым. При желании укажите версию, например 0.4.1. Обновление, откат и восстановление создают отдельную папку Rust и копию данных. Текущая программа остаётся на месте."
        }
        "backups" => {
            "Для сравнения и восстановления введите имя копии из истории. Для импорта укажите полный путь к JSON, для экспорта — путь к новому JSON (последняя копия) или имя копии | путь. Перед восстановлением отключите обход. Копии не зашифрованы."
        }
        _ => "",
    }
}

pub fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    let scheduled = id == "updates" && action == "scheduled";
    if !scheduled {
        let (_, _, write) = actions(id)
            .into_iter()
            .find(|x| x.0 == action)
            .ok_or("Неизвестная операция обслуживания.")?;
        if write && !ctx.confirmed {
            return Err("Подтвердите действие.".into());
        }
    }
    cancelled(ctx)?;
    let _guard = BUSY
        .try_lock()
        .map_err(|_| "Дождитесь окончания обслуживания.")?;
    let _reset = ResetProgress;
    match id {
        "updates" => updates::run(action, input.trim(), ctx),
        "backups" => backup::run(action, input.trim(), ctx),
        _ => Err("Неизвестный раздел.".into()),
    }
}

fn cancelled(ctx: &Context) -> ResultOf<()> {
    if ctx.cancelled() {
        Err("Операция отменена.".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
