use super::*;
use sha2::{Digest, Sha256};

#[derive(Serialize, Deserialize, Clone)]
pub(super) struct Limit {
    name: String,
    unit: String,
    above: bool,
    value: f64,
}
impl Limit {
    pub(super) fn triggered(&self, value: f64) -> bool {
        if self.above {
            value > self.value
        } else {
            value < self.value
        }
    }
    pub(super) fn label(&self) -> String {
        format!(
            "{} {} {}",
            if self.above { ">" } else { "<" },
            self.value,
            self.unit
        )
    }
}
pub(super) type Limits = BTreeMap<String, Limit>;

pub(super) fn code(name: &str, unit: &str) -> String {
    let id = Sha256::digest(format!("{name}\0{unit}").as_bytes());
    format!("{:02X}{:02X}{:02X}{:02X}", id[0], id[1], id[2], id[3])
}
pub(super) fn load(ctx: &Context) -> Result<Limits, String> {
    let path = reports(ctx)?.join("sensor-limits.json");
    if !path.try_exists().map_err(io)? {
        return Ok(Limits::new());
    }
    files::verified_path(&path)?;
    if path.metadata().map_err(io)?.len() > 128 * 1024 {
        return Err("Слишком большой файл порогов.".into());
    }
    let limits: Limits = json(&fs::read_to_string(path).map_err(io)?)?;
    if limits.len() > 64
        || limits
            .iter()
            .any(|(id, rule)| *id != code(&rule.name, &rule.unit) || !rule.value.is_finite())
    {
        return Err("Повреждён файл порогов датчиков.".into());
    }
    Ok(limits)
}
fn store(limits: &Limits, ctx: &Context) -> Result<(), String> {
    let dir = reports(ctx)?;
    let dest = dir.join("sensor-limits.json");
    let temp = dir.join(format!("sensor-limits-{}.tmp", stamp()));
    let data = serde_json::to_vec(limits).map_err(|e| e.to_string())?;
    if data.len() > 128 * 1024 || limits.len() > 64 {
        return Err("Слишком много порогов. Удалите ненужные.".into());
    }
    let mut file = File::create_new(&temp).map_err(io)?;
    let result = file.write_all(&data).and_then(|_| file.sync_all());
    drop(file);
    if let Err(e) = result.and_then(|_| fs::rename(&temp, &dest)) {
        let _ = fs::remove_file(temp);
        return Err(io(e));
    }
    Ok(())
}

fn parse(input: &str, series: &[Metric]) -> Result<Limit, String> {
    let Some(operator) = input.rfind(['>', '<']) else {
        return Err("Пример порога: Загрузка CPU > 85. Можно указать код вместо названия.".into());
    };
    let above = input.as_bytes()[operator] == b'>';
    let value = input[operator + 1..]
        .trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() <= 1e9)
        .ok_or("Введите конечное число без единиц.")?;
    let key = input[..operator].trim();
    if key.is_empty() {
        return Err("Укажите код или название датчика.".into());
    }
    // Brackets delimit a displayed code but can also be part of a sensor name.
    let code_key = key
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(key);
    let name = key.to_lowercase();
    let mut found = BTreeMap::new();
    for m in series {
        let id = code(&m.name, &m.unit);
        if code_key.eq_ignore_ascii_case(&id) || name == m.name.to_lowercase() {
            found.insert((&m.name, &m.unit), m);
        }
    }
    if found.len() != 1 {
        return Err("Выберите единственный датчик по коду из последнего замера.".into());
    }
    let m = found.into_values().next().ok_or("Датчик не найден.")?;
    if (m.unit == "%" && !(0.0..=100.0).contains(&value))
        || (m.unit == "°C" && !(-273.15..=1000.0).contains(&value))
    {
        return Err("Порог вне диапазона выбранной единицы измерения.".into());
    }
    Ok(Limit {
        name: m.name.clone(),
        unit: m.unit.clone(),
        value,
        above,
    })
}

pub(super) fn configure(action: &str, input: &str, ctx: &Context) -> Report {
    let mut limits = load(ctx)?;
    if action != "limits" {
        if !ctx.confirmed {
            return Err("Подтвердите изменение.".into());
        }
        match action {
            "set-limit" => {
                let file = history_files("sensors", ctx)?
                    .into_iter()
                    .next()
                    .ok_or("Сначала выполните замер.")?;
                let series = read_series(&file)?;
                let limit = parse(input, &series)?;
                limits.insert(code(&limit.name, &limit.unit), limit);
            }
            "unset-limit" => {
                let id = input.trim_matches(['[', ']']).to_ascii_uppercase();
                limits
                    .remove(&id)
                    .ok_or("Введите код из раздела «Мои пороги».")?;
            }
            _ => return Err("Неизвестное действие.".into()),
        }
        check(ctx)?;
        store(&limits, ctx)?;
    }
    if limits.is_empty() {
        return Ok(
            "Нет пользовательских порогов. После замера введите, например, Загрузка CPU > 85."
                .into(),
        );
    }
    let mut lines = vec!["Текущие пороги. Для истории применяется эта же настройка.".to_string()];
    for (id, rule) in limits {
        lines.push(format!("[{id}] {} {}", rule.name, rule.label()))
    }
    Ok(lines.join("\n"))
}

pub(super) fn read_series(path: &std::path::Path) -> Result<Vec<Metric>, String> {
    parse_series(&read_snapshot(path)?)
}
pub(super) fn trends(search: &str, ctx: &Context) -> Report {
    let mut all = Vec::new();
    let mut skipped = 0;
    for file in history_files("sensors", ctx)?.iter().take(30).rev() {
        check(ctx)?;
        match read_series(file) {
            Ok(mut series) if !series.is_empty() => all.append(&mut series),
            _ => skipped += 1,
        }
    }
    if all.is_empty() {
        if skipped > 0 {
            return Err("Не удалось прочитать показания ни из одной серии.".into());
        }
        return Err("Сначала запишите серию или сделайте несколько замеров.".into());
    }
    let (limits, warning) = report_limits(ctx);
    let report = metrics(&all, &limits);
    let matched = history_match(&report, &time_range(&all), &search.to_lowercase());
    let list = filtered(matched.as_deref().unwrap_or_default(), "");
    Ok(format!(
        "{warning}От старых показаний к новым. У каждого графика своя шкала. Пропущено серий: {skipped}.\n{list}"
    ))
}
// A failure to load thresholds applies to the whole report, outside any search filter.
pub(super) fn report_limits(ctx: &Context) -> (Limits, String) {
    match load(ctx) {
        Ok(limits) => (limits, String::new()),
        Err(e) => (
            Limits::new(),
            format!("Пользовательские пороги недоступны: {e}\n"),
        ),
    }
}

pub(super) fn export<T: AsRef<[Metric]>>(
    series: impl Iterator<Item = Result<T, String>>,
    ctx: &Context,
) -> Report {
    if !ctx.confirmed {
        return Err("Подтвердите экспорт.".into());
    }
    check(ctx)?;
    let limits = load(ctx)?;
    let dir = reports(ctx)?;
    let name = format!("sensors-{}", stamp());
    let path = dir.join(format!("{name}.csv"));
    let temp = dir.join(format!("{name}.tmp"));
    let mut f = std::io::BufWriter::new(File::create_new(&temp).map_err(io)?);
    let saved = (|| -> Report {
        writeln!(
            f,
            "\u{feff}Время;Код;Датчик;Значение;Единица;Текущий порог;Нарушение"
        )
        .map_err(io)?;
        let mut count = 0;
        for batch in series {
            let data = batch?;
            for m in data.as_ref() {
                check(ctx)?;
                let id = code(&m.name, &m.unit);
                let limit = limits.get(&id);
                let status = limit.map_or("", |l| {
                    if l.triggered(m.value) {
                        "Да"
                    } else {
                        "Нет"
                    }
                });
                let threshold = limit.map(Limit::label).unwrap_or_default();
                writeln!(
                    f,
                    "{};{};{};{};{};{};{}",
                    field(&m.time),
                    id,
                    field(&m.name),
                    m.value,
                    field(&m.unit),
                    field(&threshold),
                    status
                )
                .map_err(io)?;
                count += 1;
            }
        }
        if count == 0 {
            return Err("Нет записей для экспорта.".into());
        }
        f.flush().map_err(io)?;
        drop(f);
        check(ctx)?;
        files::move_new(&temp, &path)?;
        Ok(format!("Сохранено строк: {count}\n{}", path.display()))
    })();
    if saved.is_err() {
        let _ = fs::remove_file(temp);
    }
    saved
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(value: f64) -> Metric {
        Metric {
            name: "Загрузка CPU".into(),
            unit: "%".into(),
            value,
            time: "14:05".into(),
        }
    }
    #[test]
    fn upper_lower_and_validation() {
        let series = [sample(75.0)];
        let limit = parse("Загрузка CPU > 74,5", &series).unwrap();
        assert!(limit.triggered(75.0) && !limit.triggered(74.5));
        let id = code("Загрузка CPU", "%");
        let low = parse(&format!("{id}<10"), &series).unwrap();
        assert!(low.triggered(9.0) && !low.triggered(10.0));
        for bad in [
            "Загрузка CPU > NaN",
            "Загрузка CPU > 105",
            "Нет < 1",
            "> 20",
            "Загрузка CPU",
        ] {
            assert!(parse(bad, &series).is_err())
        }
    }
    #[test]
    fn thresholds_preserve_brackets_and_arrows_in_sensor_names() {
        let mut metric = sample(45.0);
        metric.name = "Батарея BAT [1]".into();
        let id = code(&metric.name, &metric.unit);
        let series = [metric];
        for key in ["Батарея BAT [1]", &format!("[{id}]")] {
            let limit = parse(&format!("{key} < 50"), &series).unwrap();
            assert_eq!(limit.name, series[0].name);
            assert!(limit.triggered(45.0));
        }
        let mut sensor = sample(45.0);
        sensor.name = "CPU -> FAN".into();
        assert!(parse("CPU -> FAN < 50", &[sensor]).unwrap().triggered(45.0));
    }

    #[test]
    fn history_export_is_ordered_and_does_not_publish_partial_data() {
        let dir =
            std::env::temp_dir().join(format!("x2-export-{}-{}", std::process::id(), stamp()));
        let ctx = Context {
            data: dir.clone(),
            bundle: dir.clone(),
            cancel: Default::default(),
            confirmed: true,
        };
        let folder = reports(&ctx).unwrap();
        for n in 1..=2 {
            fs::write(
                folder.join(format!("sensors-100000000000{n}.json")),
                serde_json::to_string(&[sample(n as f64)]).unwrap(),
            )
            .unwrap();
        }
        let output = history("sensors", true, "", &ctx).unwrap();
        let data = fs::read_to_string(output.lines().last().unwrap()).unwrap();
        assert!(data.lines().nth(1).unwrap().contains(";1;"));
        assert!(data.lines().nth(2).unwrap().contains(";2;"));
        fs::write(folder.join("sensors-1000000000003.json"), "invalid").unwrap();
        assert!(history("sensors", true, "", &ctx).is_err());
        assert_eq!(fs::read_dir(folder).unwrap().count(), 4);
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn persists_displays_and_exports_limits() {
        let dir =
            std::env::temp_dir().join(format!("x2-monitor-{}-{}", std::process::id(), stamp()));
        let mut ctx = Context {
            data: dir.clone(),
            bundle: dir.clone(),
            cancel: Default::default(),
            confirmed: true,
        };
        let series = [sample(51.0), sample(92.0), sample(62.0)];
        save("sensors", &series, &ctx).unwrap();
        configure("set-limit", "Загрузка CPU > 85", &ctx).unwrap();
        assert!(trends("", &ctx).unwrap().contains("нарушений: 1/3"));
        let report = export(std::iter::once(Ok(&series)), &ctx).unwrap();
        let data = fs::read_to_string(report.lines().last().unwrap()).unwrap();
        assert_eq!(data.lines().filter(|line| line.ends_with(";Да")).count(), 1);
        let id = code("Загрузка CPU", "%");
        ctx.confirmed = false;
        assert!(export(std::iter::once(Ok(&series)), &ctx).is_err());
        assert!(configure("unset-limit", &id, &ctx).is_err());
        ctx.confirmed = true;
        configure("unset-limit", &id, &ctx).unwrap();
        assert!(load(&ctx).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
