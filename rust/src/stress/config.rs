//! Translate a bounded TM5 text file into X2 steps. Nothing from this file is executed.
//! Function *families* and order are imported. Code, timings and memory policy are local.
use crate::maintenance::files;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Read, path::Path};
const MAX: usize = 128 * 1024;
type Fields<'a> = BTreeMap<String, &'a str>;
#[derive(Clone, Debug)]
pub struct Sequence {
    pub(crate) patterns: Vec<usize>,
    pub(crate) cycles: usize,
    pub(crate) code: String,
    skipped: usize,
    label: String,
}
impl Sequence {
    pub fn description(&self) -> String {
        let cycles = if self.cycles == 0 {
            "до лимита времени".into()
        } else {
            format!("лимит циклов {}", self.cycles)
        };
        format!(
            "CFG · {} · шагов в цикле {} · {cycles} · пропущено {}. Порядок перенесён на алгоритмы X2. Время, DLL и настройки памяти из файла не используются.",
            if self.label.trim().is_empty() {
                "Без названия"
            } else {
                self.label.as_str()
            },
            self.patterns.len(),
            self.skipped
        )
    }
    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("cfg"))
        {
            return Err("Выберите локальный файл .cfg.".into());
        }
        #[cfg(windows)]
        if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)))
        {
            return Err("Укажите файл на диске.".into());
        }
        files::check(path)?;
        let file = std::fs::File::open(path).map_err(|_| "Не удалось открыть профиль.")?;
        if !file
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= MAX as u64)
        {
            return Err("Предел профиля · 128 КиБ.".into());
        }
        let mut bytes = Vec::new();
        file.take(MAX as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Ошибка чтения профиля.")?;
        Self::parse(&bytes)
    }
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX || bytes.contains(&0) {
            return Err("Ожидался текстовый профиль до 128 КиБ.".into());
        }
        let text = String::from_utf8_lossy(bytes);
        let mut data = BTreeMap::<String, Fields>::new();
        let mut section = String::new();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.split(';').next().unwrap_or("").trim();
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                if section.len() > 64
                    || data.len() > 128
                    || data.insert(section.clone(), Fields::new()).is_some()
                {
                    return Err("Повтор или неверное имя секции.".into());
                }
            } else if let Some(fields) = data.get_mut(&section)
                && let Some((k, v)) = line.split_once('=')
            {
                let key = k.trim().to_ascii_lowercase();
                if key.len() > 96 || fields.len() > 96 || fields.insert(key, v.trim()).is_some() {
                    return Err("Повтор или неверное поле профиля.".into());
                }
            }
        }
        let main = data
            .get("main section")
            .ok_or("Нет [Main Section] в CFG.")?;
        let number = |key: &str, max: usize| {
            main.get(key)
                .and_then(|v| v.parse::<usize>().ok())
                .filter(|n| *n <= max)
                .ok_or("Проверьте Tests и Cycles в CFG.")
        };
        let count = number("tests", 64)?;
        let cycles = number("cycles", 1000)?;
        let mut patterns = Vec::new();
        let mut skipped = 0;
        for (index, token) in main
            .get("test sequence")
            .ok_or("Нет последовательности проверок.")?
            .split(',')
            .enumerate()
        {
            if index >= 512 {
                return Err("В профиле больше 512 шагов.".into());
            }
            let i = token
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|n| *n < 64)
                .ok_or("Некорректный номер теста.")?;
            // The original six-test preset also lists unused slots in the sequence.
            if i >= count {
                skipped += 1;
                continue;
            }
            let test = data
                .get(&format!("test{i}"))
                .ok_or_else(|| format!("Нет секции Test{i}."))?;
            match test.get("enable").copied() {
                Some("0") => {
                    skipped += 1;
                    continue;
                }
                Some("1") => (),
                _ => return Err(format!("Неверное поле Enable в Test{i}.")),
            }
            patterns.push(translate(test).ok_or_else(|| {
                format!("Проверьте функцию и параметры Test{i} или выберите встроенную программу проверки.")
            })?);
        }
        if patterns.is_empty() {
            return Err("Нет активных тестов в CFG.".into());
        }
        let label = ["config name", "config author"]
            .into_iter()
            .filter_map(|k| main.get(k))
            .map(|v| {
                v.chars()
                    .filter(|c| c.is_alphanumeric() || " -_.".contains(*c))
                    .take(32)
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join(" / ");
        let code = format!("{:x}", Sha256::digest(bytes))[..16].to_owned();
        Ok(Self {
            patterns,
            cycles,
            code,
            skipped,
            label,
        })
    }
}
fn pattern_number(text: &str) -> Option<u64> {
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        text.parse().ok()
    }
}
fn translate(test: &Fields<'_>) -> Option<usize> {
    // Missing selectors use the original defaults. A malformed selector must
    // not silently switch the active step to a different memory pattern.
    let number = |name, default| test.get(name).map_or(Some(default), |s| pattern_number(s));
    Some(match test.get("function")?.to_ascii_lowercase().as_str() {
        "refreshstable" => 18,
        "mirrormove" => {
            if number("parameter", 0)?.is_multiple_of(2) {
                10
            } else {
                9
            }
        }
        "mirrormove128" => 13,
        "simpletest" => match test.get("pattern mode").copied()? {
            "0" => {
                if number("parameter", 0)?.is_multiple_of(2) {
                    0
                } else {
                    1
                }
            }
            "1" => {
                if number("pattern param0", 1)? == 0 {
                    2
                } else {
                    6
                }
            }
            "2" => {
                if number("parameter", 0)?.is_multiple_of(2) {
                    7
                } else {
                    8
                }
            }
            _ => return None,
        },
        _ => return None,
    })
}
