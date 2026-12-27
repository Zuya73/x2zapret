//! Windows CI only. No raw Windows output, registry values, filenames or error details in logs.
use super::{Context, Report, actions, check, files, stamp};
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

type Checked = Result<(), String>;
type Invoke = fn(&str, &str, &str, &Context) -> Report;
const BUDGET: Duration = Duration::from_secs(60);

fn expect(ok: bool, problem: &str) -> Checked {
    if ok { Ok(()) } else { Err(problem.to_owned()) }
}

fn isolated(ctx: &Context, inspect: impl FnOnce(&Context) -> Report) -> Report {
    check(ctx)?;
    files::folder(&ctx.data, false).map_err(|_| "Нужна локальная папка проверки.")?;
    // Review indices are cached by data directory, even after on-disk cleanup.
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
    let data = ctx.data.join(format!(
        "system-ci-{}-{}-{sequence}",
        std::process::id(),
        stamp()
    ));
    // Use a newly created child only. Never clean the application data directory.
    fs::create_dir(&data).map_err(|_| "Не создана папка проверки.")?;
    let local = Context {
        data,
        bundle: ctx.bundle.clone(),
        confirmed: false,
        cancel: ctx.cancel.clone(),
    };
    let result = inspect(&local);
    files::folder(&local.data, false).map_err(|_| "Папка проверки изменилась.")?;
    fs::remove_dir_all(&local.data).map_err(|_| "Папку проверки не удалось убрать.")?;
    result
}

fn write(path: &Path, bytes: &[u8]) -> Checked {
    fs::write(path, bytes).map_err(|_| "Не записаны контрольные данные.".into())
}

fn fixture(ctx: &Context, invoke: Invoke) -> Checked {
    let dir = ctx.data.join("Файлы CI");
    let nested = dir.join("sub");
    fs::create_dir_all(&nested).map_err(|_| "Нет папки контрольных файлов.")?;
    let root = dir.to_str().ok_or("Недопустимый путь проверки.")?;
    let a = dir.join("a.bin");
    let b = nested.join("b.bin");
    let c = nested.join("c.bin");
    let top = dir.join("largest.bin");
    write(&a, b"same")?;
    write(&b, b"same")?;
    write(&c, b"diff")?;
    write(&top, b"big-file")?;

    let sizes = invoke("space", "space", root, ctx).map_err(|_| "Нет отчёта размеров.")?;
    expect(
        sizes.contains("Общий размер файлов: 20 Б")
            && sizes.contains("12 Б  ·  Файлы в корне папки")
            && sizes
                .lines()
                .any(|line| line.starts_with("8 Б  ·") && line.ends_with("sub")),
        "Неверные суммы по папкам.",
    )?;
    let largest =
        invoke("space", "largest", root, ctx).map_err(|_| "Нет отчёта крупных файлов.")?;
    expect(
        largest
            .lines()
            .find(|line| line.contains("  ·  "))
            .is_some_and(|line| line.ends_with("largest.bin")),
        "Нарушена сортировка по размеру.",
    )?;
    expect(
        invoke("space", "space", "relative/path", ctx).is_err(),
        "Принят относительный путь.",
    )?;

    let scan = |root: &str| -> Report {
        let listing =
            invoke("duplicates", "scan", root, ctx).map_err(|_| "Поиск дубликатов не завершён.")?;
        expect(
            listing.contains("Файлов: 2.")
                && listing.contains("Группа 1")
                && listing.contains("b.bin")
                && !listing.contains("c.bin"),
            "Неверная группа дубликатов.",
        )?;
        listing
            .lines()
            .find(|line| line.ends_with("a.bin"))
            .and_then(|line| line.split_whitespace().next())
            .filter(|n| matches!(*n, "1" | "2"))
            .map(str::to_owned)
            .ok_or_else(|| "Нет номера дубликата.".into())
    };
    let small =
        invoke("duplicates", "large", root, ctx).map_err(|_| "Не проверен фильтр дубликатов.")?;
    expect(small.contains("Файлов: 0."), "Фильтр от 1 МиБ не сработал.")?;
    let selected = scan(root)?;
    // The only confirmed operations concern the synthetic review held under this fresh data key.
    let synthetic = Context {
        data: ctx.data.clone(),
        bundle: ctx.bundle.clone(),
        confirmed: true,
        cancel: ctx.cancel.clone(),
    };
    let move_row = |n: &str| invoke("duplicates", "move", n, &synthetic);
    let restore = || invoke("duplicates", "restore", "1", &synthetic);
    for numbers in ["0", "abc", "3", "1,2"] {
        expect(
            move_row(numbers).is_err(),
            "Принят неверный выбор или вся группа дубликатов.",
        )?;
    }
    let result = move_row(&selected).map_err(|_| "Не перенесён тестовый дубликат.")?;
    expect(
        result.contains("перенесён") && !a.exists() && b.is_file(),
        "Неправильный результат карантина.",
    )?;
    let held = invoke("duplicates", "held", "", ctx).map_err(|_| "Недоступен карантин.")?;
    expect(
        held.contains("a.bin") && held.contains(".x2hold"),
        "В карантине нет выбранного файла.",
    )?;
    write(&a, b"keep")?;
    expect(
        restore().is_err() && fs::read(&a).ok().as_deref() == Some(b"keep"),
        "Перезаписан занятый путь.",
    )?;
    fs::remove_file(&a).map_err(|_| "Не освобождён путь контрольного файла.")?;
    restore().map_err(|_| "Возврат тестового дубликата не выполнен.")?;
    expect(
        restore().is_err()
            && fs::read(&a).ok().as_deref() == Some(b"same")
            && fs::read(&b).ok().as_deref() == Some(b"same")
            && fs::read(&c).ok().as_deref() == Some(b"diff"),
        "Контрольные данные после возврата не совпадают.",
    )?;
    // Separate root: a completed move leaves a journal, even after a successful restore.
    let other = ctx.data.join("stale");
    fs::create_dir(&other).map_err(|_| "Нет папки проверки устаревшего списка.")?;
    let a = other.join("a.bin");
    let b = other.join("b.bin");
    write(&a, b"same")?;
    write(&b, b"same")?;
    let selected = scan(other.to_str().ok_or("Недопустимый путь проверки.")?)?;
    write(&b, b"edit")?;
    expect(
        move_row(&selected).is_err_and(|e| e.contains("изменилось")) && a.is_file() && b.is_file(),
        "Использован устаревший список.",
    )?;
    write(&b, b"same")?;
    expect(
        move_row(&selected).is_err_and(|e| e.contains("Номер отсутствует")),
        "Список не сброшен после изменения файлов.",
    )
}

#[cfg(windows)]
fn validate_input(ctx: &Context, invoke: Invoke) -> Checked {
    expect(!ctx.confirmed, "Требуется режим без подтверждения.")?;
    for (id, key, input, reason) in [
        ("duplicates", "move", "1", "подтверждение"),
        ("sensors", "sample", "31", "число замеров"),
        ("software", "leftovers", "ab", "трёх символов"),
        ("space", "largest", "\n", "поле ввода"),
        ("pc", "unknown", "", "Неизвестное действие"),
    ] {
        expect(
            invoke(id, key, input, ctx).is_err_and(|e| e.contains(reason)),
            "Не пройдена проверка некорректного ввода.",
        )?;
    }
    Ok(())
}

// The cancellation token only affects this read-only query. Windows children are stopped by
// command::execute; neither a slow provider nor a cancelled CI run cancels unrelated app work.
fn query(
    ctx: &Context,
    id: &str,
    key: &str,
    budget: Duration,
    invoke: Invoke,
) -> Result<Option<String>, String> {
    use std::sync::{
        atomic::Ordering,
        mpsc::{RecvTimeoutError, sync_channel},
    };
    let local = Context {
        data: ctx.data.clone(),
        bundle: ctx.bundle.clone(),
        confirmed: false,
        cancel: Default::default(),
    };
    let result = std::thread::scope(|scope| {
        let (done, receiver) = sync_channel::<()>(1);
        let token = local.cancel.clone();
        let start = Instant::now();
        scope.spawn(move || {
            loop {
                let remaining = budget.saturating_sub(start.elapsed());
                if remaining.is_zero() || ctx.cancelled() {
                    token.store(true, Ordering::Relaxed);
                    return;
                }
                match receiver.recv_timeout(remaining.min(Duration::from_millis(100))) {
                    Err(RecvTimeoutError::Timeout) => continue,
                    _ => return,
                }
            }
        });
        let result = invoke(id, key, "", &local);
        let _ = done.send(());
        result
    });
    check(ctx)?;
    if local.cancelled() {
        return Ok(None);
    }
    result.map(Some)
}

fn classify(key: &str, result: Result<Option<String>, String>) -> Result<&'static str, ()> {
    let output = match result {
        Ok(None) => return Ok("недоступно в отведённое время"),
        Err(e) if key == "sensors" && e.contains("Windows не передала показания") =>
        {
            return Ok("нет поддерживаемых датчиков");
        }
        Err(e) if key == "status" && e.contains("Эта задача создана другой программой") =>
        {
            return Ok("чужая задача планировщика");
        }
        Err(e)
            if [
                "0x80070005",
                "Access is denied",
                "AccessDenied",
                "UnauthorizedAccess",
                "Отказано в доступе",
                "0x80041003",
            ]
            .iter()
            .any(|marker| e.contains(marker)) =>
        {
            return Ok("недостаточно прав");
        }
        Err(_) => return Err(()),
        Ok(Some(text)) => text,
    };
    let code = |s: &str, n: usize| s.len() == n && s.bytes().all(|c| c.is_ascii_hexdigit());
    let metric = || {
        output.lines().any(|line| {
            line.strip_prefix('[')
                .and_then(|v| v.split_once("] "))
                .is_some_and(|(id, value)| code(id, 8) && value.contains(" · "))
        })
    };
    match key {
        "sensors" if metric() && !output.contains("История недоступна") => {
            Ok("получены показания")
        }
        "trend" if metric() && output.contains("Пропущено серий: 0.") => {
            Ok("история прочитана")
        }
        "entries" if output.starts_with("Программы в автозагрузке не найдены.") => {
            Ok("пустой список")
        }
        "entries"
            if output.lines().any(|s| {
                s.split_once(" · ")
                    .is_some_and(|(id, row)| code(id, 12) && row.contains("HKEY_"))
            }) =>
        {
            Ok("список прочитан")
        }
        "software" if output == "Совпадений нет." => Ok("нет данных реестра"),
        "software"
            if output.contains("  ·  ")
                && (output.contains(" МиБ") || output.contains("Размер неизвестен")) =>
        {
            Ok("инвентаризация выполнена")
        }
        "status"
            if output.starts_with("Таймер не установлен.")
                || output.starts_with("Таймер неактивен.")
                || output.contains(" · осталось ") =>
        {
            Ok("планировщик доступен")
        }
        "bsod" | "bad" if output == "Совпадений нет." => Ok("совпадений нет"),
        "bsod" | "bad" if output.contains("  ·  ") => Ok("получены записи"),
        _ => Err(()),
    }
}

fn diagnostics(ctx: &Context, start: Instant, invoke: Invoke) -> Report {
    let mut notes = Vec::new();
    let mut sensors = false;
    for (id, key) in [
        ("sensors", "sensors"),
        ("sensors", "trend"),
        ("startup", "entries"),
        ("software", "software"),
        ("timer", "status"),
        ("recovery", "bsod"),
        ("drivers", "bad"),
    ] {
        check(ctx)?;
        expect(
            actions(id).iter().any(|a| a.0 == key && !a.2),
            "Нет безопасной операции для проверки.",
        )?;
        let left = BUDGET.saturating_sub(start.elapsed());
        let status = if key == "trend" && !sensors {
            "пропущено без замера"
        } else if left < Duration::from_secs(1) {
            "пропущено по общему лимиту"
        } else {
            let result = query(ctx, id, key, left.min(Duration::from_secs(12)), invoke);
            check(ctx)?;
            let status = classify(key, result)
                .map_err(|_| format!("{id}/{key} · неожиданный ответ Windows."))?;
            if key == "sensors" {
                sensors = status == "получены показания";
            }
            status
        };
        notes.push(format!("{id}/{key} · {status}"));
    }
    Ok(notes.join("\n"))
}

#[cfg(windows)]
pub fn smoke(ctx: &Context) -> Report {
    let start = Instant::now();
    isolated(ctx, |local| {
        validate_input(local, super::run)?;
        fixture(local, super::run)?;
        let integrity = super::integrity::probe(&local.data, 2, local)?;
        let diskspd = super::storage::smoke(local)?;
        let report = diagnostics(local, start, super::run)?;
        Ok(format!(
            "Контрольные файлы · размеры, дубликаты, устаревший выбор и возврат проверены.\nНекорректный ввод отклонён.\n{integrity}\n{diskspd}\n{report}"
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn context() -> Context {
        Context {
            bundle: Default::default(),
            data: std::env::temp_dir(),
            cancel: Default::default(),
            confirmed: true,
        }
    }
    #[test]
    fn synthetic_files_cover_stale_review_and_round_trip() {
        let ctx = context();
        let mut path = None;
        isolated(&ctx, |local| {
            path = Some(local.data.clone());
            assert!(!local.confirmed);
            // Bypass the app-wide UI lock during parallel unit tests only.
            fixture(local, files::run)?;
            Ok(String::new())
        })
        .unwrap();
        assert!(!path.unwrap().exists());
    }
    #[test]
    fn real_checks_are_readonly_and_redact_windows_output() {
        let ctx = context();
        let notes = diagnostics(&ctx, Instant::now(), |id, key, input, ctx| {
            assert!(!ctx.confirmed && input.is_empty());
            match (id, key) {
                ("sensors", "sensors") => Ok("[AABBCCDD] SECRET · 12 %".into()),
                ("sensors", "trend") => Ok("Пропущено серий: 0.\n[AABBCCDD] SECRET · 12 %".into()),
                ("startup", "entries") => Ok("1234567890AB · SECRET · HKEY_CURRENT_USER".into()),
                ("software", "software") => Ok("SECRET  ·  15 МиБ".into()),
                ("timer", "status") => Ok("Таймер не установлен.".into()),
                ("recovery", "bsod") => Ok("Совпадений нет.".into()),
                ("drivers", "bad") => Err("SECRET AccessDenied".into()),
                _ => panic!("unexpected command"),
            }
        })
        .unwrap();
        assert_eq!(notes.lines().count(), 7);
        assert!(notes.contains("недостаточно прав") && !notes.contains("SECRET"));
        let error =
            diagnostics(&ctx, Instant::now(), |_, _, _, _| Err("SECRET".into())).unwrap_err();
        assert!(!error.contains("SECRET"));
    }
    #[test]
    fn timeout_and_missing_sensors_are_reported() {
        let ctx = context();
        assert!(classify("software", Ok(Some(" ".into()))).is_err());
        let result = diagnostics(&ctx, Instant::now() - BUDGET, |_, _, _, _| {
            panic!("out of time")
        })
        .unwrap();
        assert!(result.contains("лимиту"));
        assert_eq!(
            classify(
                "sensors",
                Err("Windows не передала показания датчиков.".into())
            ),
            Ok("нет поддерживаемых датчиков")
        );
        assert_eq!(
            classify("trend", Ok(None)),
            Ok("недоступно в отведённое время")
        );
    }
}
