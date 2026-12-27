//! Local read-only triage. No automatic remediation or remote queries.
use crate::api::{Action, Context, Report};
use std::sync::Mutex;
use std::time::Instant;

mod assessment;
mod history;
#[cfg(windows)]
mod signature;
#[cfg(windows)]
mod windows;

pub fn actions(id: &str) -> Vec<Action> {
    if id != "miner" {
        return vec![];
    }
    vec![
        ("quick", "Нагрузка за 30 с", false),
        ("watch", "Наблюдать 3 минуты", false),
        ("background", "Фоновые процессы", false),
        ("history", "История нагрузки", false),
        ("defender", "Состояние Defender", false),
        ("guide", "Как читать отчёт", false),
    ]
}

pub fn hint(id: &str) -> &'static str {
    if id == "miner" {
        "Сравните замеры во время работы и в простое. Фоновые процессы за 10 с, подписи и автозапуск проверяются локально. История хранится до выхода."
    } else {
        ""
    }
}

const GUIDE:&str="Как проверить необычную нагрузку

1. Сделайте короткий замер. Затем завершите обычную игровую сессию, дождитесь окончания обновлений и повторите трёхминутное наблюдение в простое.
2. Сравните по имени программы и PID в диспетчере задач. Проверьте происхождение программы и её издателя. Путь и аргументы запуска в отчёт не включаются.
3. Откройте «Безопасность Windows» → «Защита от вирусов и угроз» → «Журнал защиты». При активной угрозе следуйте рекомендациям средства защиты. При сомнениях запустите полную проверку в своём антивирусе.

Как понимать оценку
Приоритет из 100 баллов помогает упорядочить процессы. Это не вероятность заражения. Сначала учитывается повторяющаяся нагрузка CPU или отдельного движка GPU. Дополнительными признаками служат совпадение пути с автозапуском, временный каталог, отсутствие видимого окна и характерное имя. Активная запись Defender о майнере учитывается для процесса только при точном совпадении пути.

Игры, вкладки браузера, рендеринг, компиляция и видеосвязь тоже нагружают ПК. Название программы не подтверждает её подлинность. Автозапуск показывает наличие записи, а не факт запуска из неё. Проверяются также автоматически запускаемые службы и задачи при включении или входе с прямым путём к программе. Сценарии могут быть вне охвата. Защищённые, короткоживущие и спящие процессы могут не попасть в оценку. Эта диагностика не заменяет антивирус.\n\nПодписи проверяются по локальной цепочке доверия Windows для доступных файлов до 128 МиБ на фиксированных дисках. Сеть и проверка отзыва отключены для этой операции. Учитывается файл на диске в момент замера. Подпись не доказывает безопасность. У некоторых компонентов Windows подпись размещена во внешнем каталоге.";

struct Status {
    seconds: u64,
    started: Option<Instant>,
}
static STATUS: Mutex<Option<Status>> = Mutex::new(None);
struct Busy;
impl Busy {
    fn begin(seconds: u64) -> Result<Self, String> {
        let mut slot = STATUS
            .lock()
            .map_err(|_| "Состояние проверки недоступно.")?;
        if slot.is_some() {
            return Err("Дождитесь завершения проверки нагрузки.".into());
        }
        *slot = Some(Status {
            seconds,
            started: None,
        });
        Ok(Self)
    }
}
impl Drop for Busy {
    fn drop(&mut self) {
        if let Ok(mut slot) = STATUS.lock() {
            *slot = None;
        }
    }
}

pub fn progress() -> Option<String> {
    let slot = STATUS.lock().ok()?;
    let status = slot.as_ref()?;
    Some(match (status.seconds, status.started) {
        (0, _) => "Читаю сведения Defender…".into(),
        (_, None) => "Проверяю доступные счётчики и автозапуск…".into(),
        (total, Some(start)) if start.elapsed().as_secs() < total => format!(
            "Наблюдаю нагрузку · {} из {total} с",
            start.elapsed().as_secs()
        ),
        _ => "Сопоставляю показания…".into(),
    })
}

fn collect(seconds: u64, anonymous: bool, ctx: &Context) -> Result<assessment::Data, String> {
    if ctx.cancelled() {
        return Err("Проверка остановлена.".into());
    }
    let _guard = Busy::begin(seconds)?;
    #[cfg(windows)]
    {
        windows::read(seconds, anonymous, ctx)
    }
    #[cfg(not(windows))]
    {
        let _ = anonymous;
        Err("Чтение локальных счётчиков доступно в Windows.".into())
    }
}

pub fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    if id != "miner" || !actions(id).iter().any(|a| a.0 == action) {
        return Err("Неизвестная проверка.".into());
    }
    if ctx.cancelled() {
        return Err("Проверка остановлена.".into());
    }
    if !input.trim().is_empty() {
        return Err("Для этой проверки оставьте поле пустым.".into());
    }
    let seconds = match action {
        "history" => return Ok(history::show()),
        "background" => 10,
        "quick" => 30,
        "watch" => 180,
        "defender" => 0,
        _ => return Ok(GUIDE.into()),
    };
    let data = collect(seconds, false, ctx)?;
    if ctx.cancelled() {
        return Err("Проверка остановлена.".into());
    }
    assessment::analyze(&data, seconds, action == "background", Some(ctx))
}

pub fn smoke(ctx: &Context) -> Report {
    if ctx.cancelled() {
        return Err("Проверка остановлена.".into());
    }
    assessment::self_check()?;
    let data = collect(2, true, ctx)?;
    assessment::smoke_summary(&data)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn context() -> Context {
        Context {
            bundle: Default::default(),
            data: Default::default(),
            cancel: Default::default(),
            confirmed: false,
        }
    }
    #[test]
    fn read_only_and_no_untrusted_inputs() {
        let ctx = context();
        assert_eq!(actions("miner").len(), 6);
        for (key, label, confirm) in actions("miner") {
            assert!(!confirm && label.chars().count() <= 26);
            assert!(run("miner", key, "untrusted & text", &ctx).is_err());
        }
        assert!(
            run("miner", "guide", "", &ctx)
                .unwrap()
                .contains("не вероятность")
        );
        assert!(run("miner", "stop", "", &ctx).is_err());
        assert!(run("other", "quick", "", &ctx).is_err());
        ctx.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        assert!(smoke(&ctx).is_err());
        assert!(run("miner", "watch", "", &ctx).is_err());
    }
    #[test]
    fn progress_resets_and_blocks_overlap() {
        let guard = Busy::begin(30).unwrap();
        assert!(progress().is_some() && Busy::begin(30).is_err());
        drop(guard);
        assert!(progress().is_none());
    }
}
