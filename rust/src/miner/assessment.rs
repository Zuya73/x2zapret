use crate::api::Report;
use serde::Deserialize;
use std::collections::HashMap;
use std::fmt::Write;

#[derive(Default, Deserialize)]
pub(super) struct Data {
    antivirus: Option<bool>,
    realtime: Option<bool>,
    age: Option<u32>,
    history: Option<u32>,
    active: u32,
    related: u32,
    related_active: u32,
    startup: bool,
    #[serde(default)]
    services: bool,
    #[serde(default)]
    tasks: bool,
    cores: u32,
    gpu_samples: usize,
    unavailable: u32,
    samples: Vec<Snapshot>,
}
#[derive(Default, Deserialize)]
struct Snapshot {
    ms: u64,
    rows: Vec<Row>,
}

#[derive(Default, Deserialize)]
struct Row {
    pid: u32,
    born: u64,
    ticks: u64,
    gpu: Option<f64>,
    #[serde(default)]
    name: String,
    visible: Option<bool>,
    ram: Option<u64>,
    #[serde(default)]
    task: bool,
    #[serde(default)]
    service: bool,
    #[serde(default)]
    path_known: bool,
    #[serde(default)]
    autorun: bool,
    #[serde(default)]
    temporary: bool,
    #[serde(default)]
    games: bool,
    #[serde(default)]
    flagged: bool,
}

#[derive(Default)]
struct Load {
    samples: usize,
    busy: usize,
    time: u64,
    busy_time: u64,
    weighted: f64,
    peak: f64,
}
impl Load {
    fn add(&mut self, pct: f64, ms: u64, threshold: f64) {
        if !pct.is_finite() || !(0.0..=105.0).contains(&pct) {
            return;
        }
        let pct = pct.min(100.);
        self.samples += 1;
        self.time += ms;
        self.weighted += pct * ms as f64;
        self.peak = self.peak.max(pct);
        if pct >= threshold {
            self.busy += 1;
            self.busy_time += ms;
        }
    }
    fn sustained(&self, duration: u64) -> bool {
        // Require independent readings and coverage of the observation, not just one spike.
        self.busy >= 4
            && self.busy_time >= 18_000
            && self.busy_time * 3 >= duration * 2
            && self.busy * 3 >= self.samples * 2
    }
    fn mean(&self) -> f64 {
        self.weighted / self.time.max(1) as f64
    }
    fn text(&self) -> String {
        if self.samples == 0 {
            return "нет данных".into();
        }
        format!(
            "среднее {:.1}%, пик {:.1}%, высокая нагрузка {}/{}",
            self.mean(),
            self.peak,
            self.busy,
            self.samples
        )
    }
}
#[derive(Default)]
struct Stats {
    cpu: Load,
    gpu: Load,
}
struct Finding<'a> {
    row: &'a Row,
    stats: Stats,
    score: u8,
    notes: Vec<&'static str>,
}

fn clean_name(name: &str) -> &str {
    if name.chars().count() > 90
        || !name.to_ascii_lowercase().ends_with(".exe")
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || " ._()-+".contains(c))
    {
        "имя скрыто"
    } else {
        name
    }
}

fn evaluate(row: &Row, stats: Stats, duration: u64) -> Finding<'_> {
    let mut notes = Vec::new();
    let mut score = 0u8;
    let cpu = stats.cpu.sustained(duration);
    let gpu = stats.gpu.sustained(duration);
    let sustained = cpu || gpu;
    if sustained {
        score = 35;
        if cpu {
            notes.push("устойчивая нагрузка CPU");
        }
        if gpu {
            notes.push("устойчивая нагрузка GPU");
        }
        if cpu && gpu {
            score += 10;
        }
    }
    if row.autorun || row.task || row.service {
        if row.autorun {
            notes.push("точное совпадение пути с записью автозапуска");
        }
        if row.task {
            notes.push("путь совпал с задачей при входе или старте Windows");
        }
        if row.service {
            notes.push("путь совпал со службой с автоматическим запуском");
        }
        if sustained {
            score += 15
        }
    }
    if row.temporary {
        notes.push("запуск из временной папки");
        if sustained {
            score += 12
        }
    }
    if !row.path_known {
        notes.push("путь не получен")
    }
    if row.visible == Some(false) {
        notes.push("в конце замера нет основного окна");
        if sustained {
            score += 5
        }
    }
    let lower = row.name.to_ascii_lowercase();
    let known = matches!(
        lower.as_str(),
        "xmrig.exe"
            | "xmrig-proxy.exe"
            | "cpuminer.exe"
            | "minerd.exe"
            | "nbminer.exe"
            | "lolminer.exe"
            | "teamredminer.exe"
            | "phoenixminer.exe"
    );
    if known {
        notes.push("имя совпадает с программой для майнинга, возможен осознанный запуск");
        score += if sustained { 25 } else { 15 };
    }
    let context = match lower.as_str() {
        "chrome.exe" | "msedge.exe" | "firefox.exe" | "brave.exe" | "opera.exe" | "browser.exe"
        | "vivaldi.exe" | "webviewhost.exe" | "msedgewebview2.exe" => {
            Some("возможен браузер или веб-компонент, сравните после закрытия вкладок")
        }
        "blender.exe"
        | "obs64.exe"
        | "ffmpeg.exe"
        | "handbrake.exe"
        | "resolve.exe"
        | "adobe premiere pro.exe" => Some("возможны запись видео, рендеринг или кодирование"),
        "msmpeng.exe" | "tiworker.exe" | "searchindexer.exe" => {
            Some("возможна штатная проверка, индексация или обновление Windows")
        }
        _ if row.games => Some("каталог игровой библиотеки, повторите после выхода из игры"),
        _ if row.visible == Some(true) => {
            Some("есть окно приложения, проверьте выполняемую задачу")
        }
        _ => None,
    };
    if let Some(message) = context {
        notes.push(message);
        // Context explains load, but an app name never cancels independent indicators.
        if sustained
            && !known
            && !row.flagged
            && !row.temporary
            && !row.autorun
            && !row.task
            && !row.service
        {
            score = score.saturating_sub(15);
        }
    }
    if row.flagged {
        notes.push("путь совпал с активной записью Defender о возможном майнере");
        score = score.saturating_add(75);
    }
    Finding {
        row,
        stats,
        score: score.min(100),
        notes,
    }
}

fn rank(data: &Data) -> Result<Vec<Finding<'_>>, String> {
    rank_for(data, false)
}
fn rank_for(data: &Data, background: bool) -> Result<Vec<Finding<'_>>, String> {
    let samples = &data.samples;
    if samples.len() < 2 || samples.len() > 37 || data.cores == 0 || data.cores > 65_536 {
        return Err("Недостаточно данных Windows для сравнения нагрузки.".into());
    }
    let mut usage = HashMap::<(u32, u64), Stats>::new();
    let mut previous = HashMap::new();
    let mut last_time = None;
    let mut valid = false;
    for sample in samples {
        let elapsed = sample
            .ms
            .checked_sub(last_time.unwrap_or(sample.ms))
            .ok_or("Нарушена последовательность показаний.")?;
        if sample.rows.is_empty() || sample.ms > 300_000 {
            return Err("Пустая или некорректная серия измерений.".into());
        }
        let mut current = HashMap::new();
        for row in &sample.rows {
            let key = (row.pid, row.born);
            if current.insert(key, row.ticks).is_some() {
                return Err("Повторная запись процесса в замере.".into());
            }
            if !(250..=15_000).contains(&elapsed) {
                continue;
            }
            // PID alone is not unique. Never bridge a missing frame or a new process.
            let Some(before) = previous.get(&key) else {
                continue;
            };
            let Some(delta) = row.ticks.checked_sub(*before) else {
                continue;
            };
            let item = usage.entry(key).or_default();
            // CPU times are cumulative 100 ns units across all logical processors.
            let cpu = delta as f64 / (elapsed as f64 * 100. * data.cores as f64);
            item.cpu.add(cpu, elapsed, 25.);
            if let Some(gpu) = row.gpu {
                item.gpu.add(gpu, elapsed, 55.);
            }
            valid |= item.cpu.samples > 0;
        }
        last_time = Some(sample.ms);
        previous = current;
    }
    if !valid {
        return Err("Нет сопоставимых интервалов CPU. Повторите замер.".into());
    }
    let last = &samples[samples.len() - 1];
    let span = last.ms - samples[0].ms;
    let mut rows: Vec<_> = last
        .rows
        .iter()
        .map(|row| {
            let stats = usage.remove(&(row.pid, row.born)).unwrap_or_default();
            evaluate(row, stats, span)
        })
        .filter(|r| {
            if background {
                r.row.visible == Some(false) && (r.stats.cpu.samples > 0 || r.stats.gpu.samples > 0)
            } else {
                r.score > 0 || r.stats.cpu.peak >= 5. || r.stats.gpu.peak >= 10.
            }
        })
        .collect();
    rows.sort_unstable_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| {
                b.stats
                    .cpu
                    .mean()
                    .max(b.stats.gpu.mean())
                    .total_cmp(&a.stats.cpu.mean().max(a.stats.gpu.mean()))
            })
            .then_with(|| b.row.ram.cmp(&a.row.ram))
            .then_with(|| a.row.pid.cmp(&b.row.pid))
    });
    Ok(rows)
}

fn defender(d: &Data) -> String {
    let status = |value| match value {
        Some(true) => "включена",
        Some(false) => "выключена",
        None => "нет данных",
    };
    let mut out = format!(
        "Microsoft Defender\nАнтивирусная защита — {}. Защита в реальном времени — {}.\n",
        status(d.antivirus),
        status(d.realtime)
    );
    if let Some(days) = d.age.filter(|&n| n < 65535) {
        let _ = writeln!(out, "Возраст сигнатур в днях · {days}");
    }
    if let Some(total) = d.history {
        let _ = writeln!(
            out,
            "Записей в доступной истории · {total}, из них активных · {}. По названию связаны с майнингом · {}, активных среди них · {}.",
            d.active, d.related, d.related_active
        );
        if d.active > 0 {
            out.push_str("Есть активные предупреждения. Откройте «Безопасность Windows» → «Журнал защиты» и проверьте рекомендации.\n");
        }
        if d.related > d.related_active {
            out.push_str(
                "Неактивная запись в истории сама по себе не подтверждает текущий майнинг.\n",
            );
        }
    } else {
        out.push_str("История недоступна. Наличие угроз по ней оценить нельзя.\n");
    }
    if d.antivirus != Some(true) || d.realtime != Some(true) {
        out.push_str(
            "Уточните состояние защиты в Windows. Может использоваться другой антивирус.\n",
        );
    }
    out.push_str(
        "Читаются только имеющиеся сведения. Новая антивирусная проверка не запускается.\n",
    );
    out
}

#[cfg(test)]
fn report(d: &Data, seconds: u64) -> Report {
    analyze(d, seconds, false, None)
}

fn percentage(load: &Load) -> String {
    if load.samples > 0 {
        format!("{:.1}%", load.mean())
    } else {
        "—".into()
    }
}

pub(super) fn analyze(
    d: &Data,
    seconds: u64,
    background: bool,
    ctx: Option<&super::Context>,
) -> Report {
    if seconds == 0 {
        return Ok(defender(d));
    }
    let ranked = rank_for(d, background)?;
    let last = &d.samples[d.samples.len() - 1];
    let span = last.ms - d.samples[0].ms;
    let headline = if background {
        "Фоновые процессы без основного окна в конце замера. Сначала показаны совпадения, затем самые загруженные процессы."
    } else {
        match ranked.first().map_or(0, |r| r.score) {
            65.. => "Есть процессы с высоким приоритетом проверки.",
            35.. => "Стоит перепроверить нагрузку в простое.",
            _ => "Сильного сочетания признаков в этой серии не обнаружено.",
        }
    };
    let mut out = format!(
        "{headline}\nБаллы из 100 задают порядок проверки. По ним нельзя подтвердить или исключить заражение.\nДлительность {:.1} с · интервалов {} · процессов в конце {}\n",
        span as f64 / 1000.,
        d.samples.len() - 1,
        last.rows.len()
    );
    if seconds <= 30 {
        out.push_str(
            "Короткая серия. Для проверки устойчивости повторите в простое за три минуты.\n",
        );
    }
    if d.samples.len() < 5 || span < 20_000 {
        out.push_str("Недостаточно интервалов для надёжной оценки длительной нагрузки.\n");
    }
    out.push_str("CPU — доля всех логических процессоров. GPU — самый занятый движок процесса. Высокая нагрузка в таблице начинается с 25% CPU или 55% GPU.\n");
    if !d.startup {
        out.push_str("Автозапуск недоступен. Сведения о программах входа не оценивались.\n");
    }
    if !d.services {
        out.push_str("Список автоматически запускаемых служб недоступен.\n");
    }
    if !d.tasks {
        out.push_str("Задачи при входе или старте Windows недоступны.\n");
    }
    if d.gpu_samples == 0 {
        out.push_str("Счётчики GPU недоступны.\n");
    } else if d.gpu_samples < d.samples.len() - 1 {
        let _ = writeln!(
            out,
            "GPU доступен не во всех интервалах · {}.",
            d.gpu_samples
        );
    }
    let hidden = last.rows.iter().filter(|r| !r.path_known).count();
    let _ = writeln!(
        out,
        "Без пути · {hidden}. Без показаний CPU · {}. Завершившиеся до конца замера процессы не включены.",
        d.unavailable
    );
    if background {
        let unknown = last.rows.iter().filter(|r| r.visible.is_none()).count();
        if unknown > 0 {
            let _ = writeln!(
                out,
                "Не удалось определить наличие основного окна у {unknown} из {} процессов. Они пропущены.",
                last.rows.len()
            );
        }
    }
    out.push('\n');
    out.push_str(&defender(d));
    if ranked.is_empty() && background {
        out.push_str("\nНет сопоставимых показаний для процессов без основного окна.\n");
    } else if ranked.is_empty() {
        out.push_str("\nНет заметной нагрузки или прямых совпадений среди доступных процессов.\n");
    } else {
        let _ = writeln!(
            out,
            "\nПроцессы по приоритету · показано {} из {}",
            ranked.len().min(20),
            ranked.len()
        );
    }
    let mode = if background {
        "Фон"
    } else {
        "Общая нагрузка"
    };
    let mut summary = format!(
        "{mode} · {:.1} с · отобрано {}",
        span as f64 / 1000.,
        ranked.len()
    );
    if !ranked.is_empty() {
        out.push_str("Встроенные подписи проверяются локально, без проверки отзыва. Отдельная подпись каталога Windows не учитывается.\n");
    }
    for (index, r) in ranked.iter().take(20).enumerate() {
        if ctx.is_some_and(|c| c.cancelled()) {
            return Err("Проверка остановлена.".into());
        }
        if index < 5 {
            let _ = write!(
                summary,
                "\n{} · PID {} · CPU {} · GPU {}",
                clean_name(&r.row.name),
                r.row.pid,
                percentage(&r.stats.cpu),
                percentage(&r.stats.gpu)
            );
        }
        let _ = writeln!(
            out,
            "\n{} / 100 · {} · PID {}\nCPU · {}\nGPU · {}",
            r.score,
            clean_name(&r.row.name),
            r.row.pid,
            r.stats.cpu.text(),
            r.stats.gpu.text()
        );
        if let Some(bytes) = r.row.ram {
            let _ = writeln!(out, "Рабочий набор · {} МиБ", bytes / (1024 * 1024));
        }
        #[cfg(windows)]
        if ctx.is_some() {
            let _ = writeln!(
                out,
                "Подпись · {}",
                super::signature::status(r.row.pid, r.row.born)
            );
        }
        if r.notes.is_empty() && !background {
            out.push_str("Эпизодическая нагрузка, дополнительных признаков нет.\n");
        }
        for note in &r.notes {
            let _ = writeln!(out, "• {note}");
        }
    }
    if let Some(c) = ctx {
        if c.cancelled() {
            return Err("Проверка остановлена.".into());
        }
        super::history::remember(summary);
    }
    out.push_str("\nСравните с повторным замером после выхода из игр и завершения тяжёлых задач. Название и отсутствие окна сами по себе ничего не доказывают. Учитываются доступные записи автозапуска с прямым путём к программе. Подробности — «Как читать отчёт».");
    Ok(out)
}

pub(super) fn smoke_summary(data: &Data) -> Report {
    rank(data)?;
    let mut result = String::from("Проверены синтетические сценарии и чтение CPU.");
    for (name, available) in [
        ("GPU", data.gpu_samples > 0),
        ("Автозапуск", data.startup),
        ("Службы", data.services),
        ("Задачи при входе", data.tasks),
        ("Состояние Defender", data.antivirus.is_some()),
        ("История Defender", data.history.is_some()),
    ] {
        let _ = write!(
            result,
            "\n{name} · {}",
            if available {
                "прочитано"
            } else {
                "пропущено, источник недоступен"
            }
        );
    }
    #[cfg(windows)]
    if let Some(client) = data
        .samples
        .last()
        .and_then(|frame| frame.rows.iter().find(|row| row.pid == std::process::id()))
    {
        let _ = write!(
            result,
            "\nВстроенная подпись текущего клиента · {}",
            super::signature::status(client.pid, client.born)
        );
    }
    Ok(result)
}

fn simulation() -> Data {
    let mut d = Data {
        cores: 4,
        startup: true,
        gpu_samples: 6,
        history: Some(1),
        related: 1,
        ..Default::default()
    };
    for step in 0..=6 {
        let baseline = Row {
            pid: 1,
            born: 1,
            name: "background.exe".into(),
            ticks: step * 100_000_000,
            autorun: true,
            temporary: true,
            visible: Some(false),
            path_known: true,
            ..Default::default()
        };
        let game = Row {
            pid: 2,
            born: 2,
            name: "game.exe".into(),
            gpu: Some(95.),
            games: true,
            visible: Some(true),
            path_known: true,
            ..Default::default()
        };
        let spike = Row {
            pid: 3,
            born: 3,
            name: "burst.exe".into(),
            ticks: if step > 0 { 180_000_000 } else { 0 },
            ..Default::default()
        };
        d.samples.push(Snapshot {
            ms: step * 5000,
            rows: vec![baseline, game, spike],
        });
    }
    d
}

pub(super) fn self_check() -> Result<(), String> {
    let d = simulation();
    let scores = rank(&d)?;
    if scores.len() != 3
        || scores[0].row.pid != 1
        || scores[0].score < 65
        || scores[1].row.pid != 2
        || scores[1].score >= 35
        || scores[2].score != 0
        || scores[0].stats.cpu.mean() != 50.
    {
        return Err("Не пройдена проверка оценки нагрузки.".into());
    }
    let mut reused = simulation();
    reused.samples[6].rows[0].born = 99;
    if rank(&reused)?.iter().any(|r| r.row.pid == 1) {
        return Err("Ошибка сопоставления процессов.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_window_data_does_not_imply_low_background_load() {
        let mut d = simulation();
        for row in &mut d.samples[6].rows {
            row.visible = None;
        }
        let text = analyze(&d, 10, true, None).unwrap();
        assert!(text.contains("окна у 3 из 3") && text.contains("Нет сопоставимых показаний"));
        assert!(!text.contains("Нет заметной нагрузки"));
        d.samples[6].rows[0].visible = Some(false);
        let partial = analyze(&d, 10, true, None).unwrap();
        assert!(partial.contains("окна у 2 из 3") && partial.contains("background.exe"));
        assert!(!partial.contains("Нет сопоставимых показаний"));
    }

    #[test]
    fn background_only_and_startup_sources_do_not_stack() {
        let mut d = simulation();
        d.samples[6].rows[0].service = true;
        d.samples[6].rows[0].task = true;
        d.samples[6].rows[0].ram = Some(1024 * 1024 * 42);
        let text = analyze(&d, 10, true, None).unwrap();
        assert!(text.contains("службой") && text.contains("задачей") && text.contains("42 МиБ"));
        assert!(!text.contains("game.exe") && !text.contains("burst.exe"));
        assert_eq!(
            rank(&d).unwrap()[0].score,
            rank(&simulation()).unwrap()[0].score
        );
    }
    #[test]
    fn prioritizes_repeated_activity_and_handles_reused_pid() {
        self_check().unwrap()
    }
    #[test]
    fn dormant_history_does_not_accuse_a_process() {
        let mut d = simulation();
        d.samples[6].rows[0].temporary = false;
        let output = report(&d, 30).unwrap();
        assert!(output.contains("Неактивная запись") && !output.contains("высоким приоритетом"));
        assert!(!output.contains("путь совпал с активной"));
    }
    #[test]
    fn browser_context_does_not_suppress_matching_active_detection() {
        let mut d = simulation();
        let process = &mut d.samples[6].rows[1];
        process.name = "chrome.exe".into();
        process.games = false;
        let ordinary = rank(&d).unwrap();
        assert!(ordinary[1].score < 35 && ordinary[1].notes.iter().any(|s| s.contains("браузер")));
        d.samples[6].rows[1].flagged = true;
        d.active = 1;
        d.related_active = 1;
        let now = rank(&d).unwrap();
        assert_eq!(now[0].row.pid, 2);
        assert!(now[0].score >= 75 && report(&d, 30).unwrap().contains("Журнал защиты"));
    }
    #[test]
    fn missing_metrics_remain_unknown() {
        let mut d = simulation();
        d.startup = false;
        d.history = None;
        d.gpu_samples = 0;
        for frame in &mut d.samples {
            for row in &mut frame.rows {
                row.gpu = None;
                row.autorun = false;
            }
        }
        let text = report(&d, 30).unwrap();
        for marker in [
            "GPU недоступны",
            "Автозапуск недоступен",
            "История недоступна",
            "GPU · нет данных",
        ] {
            assert!(text.contains(marker));
        }
    }
    #[test]
    fn smoke_does_not_include_real_names_or_detections() {
        let d = simulation();
        let smoke = smoke_summary(&d).unwrap();
        assert!(!smoke.contains("background") && !smoke.contains("PID") && !smoke.contains("игр"));
        for malformed in [
            r"C:\secret\a.exe",
            "game.exe --token=secret",
            "x\n.exe",
            "a\u{202e}.exe",
        ] {
            assert_eq!(clean_name(malformed), "имя скрыто");
        }
    }
    #[test]
    fn reject_insufficient_or_non_monotonic_samples() {
        let mut d = simulation();
        d.samples[3].ms = 1;
        assert!(rank(&d).is_err());
        assert!(rank(&Data::default()).is_err());
        assert!(
            report(&Data::default(), 0)
                .unwrap()
                .contains("История недоступна")
        );
    }
    #[test]
    fn bridge_accepts_partial_windows_data() {
        let d:Data=serde_json::from_str(r#"{"cores":4,"gpu_samples":0,"unavailable":0,"startup":false,"active":0,"related":0,"related_active":0,"samples":[{"ms":300,"rows":[{"pid":1,"born":638523456700000000,"ticks":123400,"gpu":null}]},{"ms":2300,"rows":[{"pid":1,"born":638523456700000000,"ticks":134500,"gpu":null,"name":"sample.exe","visible":null,"autorun":false}]}]}"#).unwrap();
        assert!(smoke_summary(&d).is_ok());
    }
    #[test]
    fn missing_intervals_or_reset_counters_cannot_cause_a_spike() {
        let mut d = simulation();
        for i in [1, 3, 5] {
            d.samples[i].rows.remove(0);
        }
        assert!(!rank(&d).unwrap().iter().any(|r| r.row.pid == 1));
        let mut d = simulation();
        d.samples[5].rows[0].ticks = u64::MAX;
        assert!(rank(&d).unwrap()[0].stats.cpu.peak <= 100.);
    }
}
