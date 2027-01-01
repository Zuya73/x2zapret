//! Opt-in flight recorder. Only numeric samples are persisted. Process names from
//! Windows events and PresentMon rows are joined locally at report time.
use crate::api::{Action, Context, Report};
use crate::maintenance::{clock, files};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

mod events;
mod frames;
mod history;
pub use history::summary;
#[cfg(windows)]
mod recorder;
#[cfg(test)]
mod tests;

pub fn actions(id: &str) -> Vec<Action> {
    if id != "timeline" {
        return vec![];
    }
    vec![
        ("record", "Запись · до 30 мин", true),
        ("last", "Последние 5 минут", false),
        ("frames", "Кадры + датчики", false),
        ("crashes", "Вылеты и сбои", false),
        ("whea", "Стабильность · WHEA", false),
        ("compare", "До и после", false),
        ("week", "За неделю", false),
        ("month", "За 30 дней", false),
        ("guide", "Как записывать", false),
    ]
}

pub fn hint(id: &str) -> &'static str {
    if id == "timeline" {
        "Запись без ввода. Для пинга укажите IP или домен. Стоп или Esc сохранит последние 5 минут. Для кадров укажите путь к CSV PresentMon, при необходимости добавьте |сдвиг в секундах."
    } else {
        ""
    }
}

const GUIDE: &str = "1. Запустите запись перед игрой. Пустое поле оставляет только локальные счётчики. Для пинга впишите один IP или домен сервера. Адрес не сохраняется.
2. Если интересуют кадры, параллельно запустите PresentMon. После фриза нажмите «Стоп» или Esc в клиенте. Первая точка и следующие примерно раз в 12 секунд сохраняются на диск, так что при перезагрузке часть данных останется.
3. Для «Кадры + датчики» укажите путь к CSV. Нужен столбец времени TimeInSeconds или CPUStartTime (мс) и FrameTime либо MsBetweenPresents. Если запись PresentMon началась на 5 секунд позже, добавьте |5 к пути. Если раньше — |-5. Без сдвига предполагается одновременный запуск.
4. «Вылеты и сбои» и WHEA читают журналы Windows и ищут ближайший замер перед событием. Доступность температур и частот зависит от датчиков LibreHardwareMonitor или OpenHardwareMonitor. Высокая нагрузка рядом с фризом сама по себе не устанавливает причину.
5. Для сравнения повторите тот же участок с тем же сервером. В истории учитываются последние пять минут каждой записи. В папке данных хранится timeline-v1.json с последней серией и максимум 120 сводками. При новой записи убираются сводки старше 30 дней.";

static STATUS: Mutex<Option<String>> = Mutex::new(None);
pub fn progress() -> Option<String> {
    STATUS.lock().ok()?.clone()
}

const WINDOW_MS: u64 = 300_000;
const DAY_MS: u64 = 86_400_000;
const MAX_RUNS: usize = 120;
const LABELS: [&str; 10] = [
    "CPU, %",
    "GPU 3D, %",
    "ОЗУ, %",
    "CPU, °C",
    "GPU, °C",
    "CPU, МГц",
    "GPU, МГц",
    "Диск, мс/операцию",
    "Сеть, Мбит/с",
    "Пинг, мс",
];
type Values = [Option<f64>; LABELS.len()];

#[derive(Serialize, Deserialize, Clone, Debug)]
struct Sample {
    at: u64,
    values: Values,
    timeout: bool,
    elapsed: u64,
}

impl Sample {
    fn usable_for_matching(&self) -> bool {
        // Keep gaps on the timeline, but never let one hide a nearby reading.
        self.elapsed <= 2500 && (self.timeout || self.values.iter().any(Option::is_some))
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Summary {
    start: u64,
    end: u64,
    count: usize,
    mean: Values,
    peak: Values,
    missed: usize,
}

#[derive(Default, Serialize, Deserialize)]
struct Archive {
    runs: VecDeque<Summary>,
    samples: VecDeque<Sample>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}
fn stamp(ms: u64) -> String {
    clock::format(ms / 1000)
        .replace('T', " ")
        .replace('Z', " UTC")
}

pub fn run(id: &str, action: &str, input: &str, ctx: &Context) -> Report {
    let (_, _, confirm) = actions(id)
        .into_iter()
        .find(|a| a.0 == action)
        .ok_or("Недоступная операция.")?;
    if confirm && !ctx.confirmed {
        return Err("Подтвердите локальную запись показаний.".into());
    }
    if ctx.cancelled() {
        return Err("Операция отменена.".into());
    }
    if action == "guide" {
        return Ok(GUIDE.into());
    }
    let archive = Archive::open(ctx)?;
    match action {
        "last" => archive.latest(),
        "frames" => frames::read(input.trim(), &archive, ctx),
        "week" => archive.history(now_ms(), 7),
        "month" => archive.history(now_ms(), 30),
        "compare" => archive.compare(),
        "crashes" | "whea" => events::read(action, &archive, ctx),
        "record" => {
            #[cfg(windows)]
            {
                let address = input.trim();
                if !address.is_empty() {
                    crate::live::metrics::host(address)?;
                }
                recorder::record(archive, address, ctx)
            }
            #[cfg(not(windows))]
            {
                Err("Запись доступна только в Windows.".into())
            }
        }
        _ => Err("Неизвестный режим.".into()),
    }
}

#[cfg(windows)]
pub fn smoke(ctx: &Context) -> Report {
    let mut archive = Archive::default();
    let start = now_ms();
    recorder::stream("", 1, ctx, |row| archive.push(start, row))?;
    if archive.samples.is_empty() {
        return Err("Нет данных от регистратора.".into());
    }
    archive.latest()?;
    events::read("whea", &archive, ctx)?;
    events::read("crashes", &archive, ctx)?;
    // Do not make alignment depend on how quickly the CI host starts WMI.
    // Slow live readings are deliberately excluded by the production matcher.
    let mut fixture = Archive::default();
    let mut synthetic = Sample {
        at: start + 1000,
        elapsed: 100,
        timeout: false,
        values: [None; LABELS.len()],
    };
    synthetic.values[0] = Some(96.);
    fixture.push(start, synthetic)?;
    let text = frames::analyze("CPUStartTime,FrameTime\n1000,92", 0, &fixture, ctx)?;
    if !text.contains("рядом с замером 1") || !text.contains("CPU ≥90% · 1") {
        return Err("Кадр не сопоставлен с замером.".into());
    }
    Ok("Регистратор · локальное чтение счётчиков Windows и проверка журналов, сопоставление тестового кадра с синтетическим замером. Без пинга и сохранения данных.".into())
}
