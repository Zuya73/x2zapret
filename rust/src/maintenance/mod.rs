mod archive;
mod backup;
pub(crate) mod clock;
pub(crate) mod files;
#[cfg(any(test, windows))]
mod smoke_checks;
mod transport;
#[cfg(windows)]
mod unpack;
mod updates;

use crate::api::{Action, Context, Report};
use std::sync::Mutex;

pub fn setup_downloads(data: &std::path::Path) -> std::path::PathBuf {
    data.join("updates").join("setup")
}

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
            ("download", "Скачать ZIP", true),
            ("installer", "Скачать установщик", true),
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
            "Укажите версию или оставьте поле пустым. Установщик запускается вручную. ZIP, откат и восстановление создают отдельную папку. Перед обновлением сохраняется резервная копия."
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

/// Exercise the distribution archive and backup flows offline, under a fresh smoke-only data directory.
#[cfg(windows)]
pub fn smoke(ctx: &Context, zip: &std::path::Path) -> Report {
    use sha2::{Digest, Sha256};
    use std::{fs, io::Read};
    fn digest(path: &std::path::Path) -> Report {
        files::check(path)?;
        let mut input = fs::File::open(path).map_err(files::error)?;
        if !(4096..=512 * 1024 * 1024).contains(&input.metadata().map_err(files::error)?.len()) {
            return Err("Unexpected test package size".into());
        }
        let mut hash = Sha256::new();
        let mut buffer = vec![0; 65536];
        loop {
            let count = input.read(&mut buffer).map_err(files::error)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
        }
        Ok(format!("{:X}", hash.finalize()))
    }
    cancelled(ctx)?;
    let checksum = digest(zip)?;
    let root = ctx.data.join(format!("maintenance-{}", files::nonce()));
    files::check(&root)?;
    fs::create_dir(&root).map_err(files::error)?;
    let result = (|| -> Report {
        let local = Context {
            data: root.join("data"),
            bundle: root.join("package"),
            cancel: ctx.cancel.clone(),
            confirmed: true,
        };
        fs::create_dir(&local.bundle).map_err(files::error)?;
        smoke_checks::package(&local, zip, &checksum, &root)?;
        unpack::extract(&local, zip, &checksum, &local.bundle)?;
        let exe = "x2zapret-rust.exe";
        if digest(&local.bundle.join(exe))? != digest(&ctx.bundle.join(exe))? {
            return Err("Extracted Rust executable differs from the one under test".into());
        }
        let settings = local.data.join("settings.json");
        files::write(
            &settings,
            br#"{"strategyId":"general","theme":"Dark","startup":"Disabled"}"#,
            false,
        )?;
        let lists = [
            ("list-general-user.txt", "# Проверка\nexample.org\n"),
            ("list-exclude-user.txt", "exclude.example.org"),
            ("ipset-exclude-user.txt", "192.0.2.1"),
            ("ipset-include-user.txt", "2001:db8::/32"),
        ];
        for (name, value) in lists {
            files::write(
                &local.data.join("lists").join(name),
                value.as_bytes(),
                false,
            )?;
        }
        let execute = |key: &str, arg: &str| run("backups", key, arg, &local);
        execute("create", "")?;
        let exported = root.join("export.json");
        let path = exported.to_str().ok_or("Non-UTF8 smoke path")?;
        execute("export", path)?;
        files::write(
            &settings,
            br#"{"strategyId":"general","theme":"Light","startup":"Disabled"}"#,
            true,
        )?;
        for (name, _) in lists {
            files::write(&local.data.join("lists").join(name), b"", true)?;
        }
        let imported = execute("import", path)?;
        let name = imported
            .lines()
            .last()
            .ok_or("Missing imported snapshot name")?;
        let diff = execute("compare", name)?;
        if !diff.contains("Dark")
            || !diff.contains("Light")
            || !diff.contains("example.org")
            || backup::settings(&local)?["theme"] != "Light"
        {
            return Err("Backup comparison or import isolation failed".into());
        }
        smoke_checks::backups(&local, &exported, name)?;
        for (file, _) in lists {
            if fs::metadata(local.data.join("lists").join(file))
                .map_err(files::error)?
                .len()
                != 0
            {
                return Err("Rejected restore replaced a user list".into());
            }
        }
        execute("restore", name)?;
        if backup::settings(&local)?["theme"] != "Dark"
            || !execute("history", "")?.contains("BeforeRestore")
        {
            return Err("Settings or safety snapshot not restored".into());
        }
        for (name, value) in lists {
            if fs::read(local.data.join("lists").join(name)).map_err(files::error)?
                != value.as_bytes()
            {
                return Err(format!("Restored list mismatch: {name}"));
            }
        }
        Ok(format!(
            "Portable ZIP verified, backup roundtrip passed. SHA256 {checksum}"
        ))
    })();
    let _ = fs::remove_dir_all(&root);
    result
}
#[cfg(any(windows, test))]
mod telegram;
#[cfg(windows)]
pub fn open_telegram(ctx: &Context) -> Report {
    let _guard = BUSY
        .try_lock()
        .map_err(|_| "Дождитесь окончания обслуживания.")?;
    let _reset = ResetProgress;
    telegram::launch(ctx)
}
