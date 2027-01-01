use crate::api::Report;
use std::net::IpAddr;

pub(super) fn describe_dns(line: &str) -> String {
    let Some((adapter, addresses)) = line.rsplit_once(" · ") else {
        return line.to_owned();
    };
    let servers = addresses
        .split(", ")
        .map(|value| {
            let Ok(ip) = value.split('%').next().unwrap_or("").parse::<IpAddr>() else {
                return value.to_owned();
            };
            let name = match ip.to_canonical().to_string().as_str() {
                "1.1.1.1" | "1.0.0.1" | "2606:4700:4700::1111" | "2606:4700:4700::1001" => {
                    "Cloudflare"
                }
                "8.8.8.8" | "8.8.4.4" | "2001:4860:4860::8888" | "2001:4860:4860::8844" => "Google",
                "9.9.9.9" | "149.112.112.112" => "Quad9",
                "77.88.8.8" | "77.88.8.1" => "Яндекс",
                "94.140.14.14" | "94.140.15.15" => "AdGuard",
                _ if match ip.to_canonical() {
                    IpAddr::V4(v) => v.is_private() || v.is_link_local() || v.is_loopback(),
                    IpAddr::V6(v) => {
                        v.is_unique_local() || v.is_unicast_link_local() || v.is_loopback()
                    }
                } =>
                {
                    "локальный"
                }
                _ => "другой DNS",
            };
            format!("{value} ({name})")
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("{adapter} · {servers}")
}

pub(crate) fn host(value: &str) -> Result<&str, String> {
    let s = value.trim();
    if let Ok(addr) = s.parse::<IpAddr>() {
        let addr = addr.to_canonical();
        if addr.is_multicast()
            || addr.is_unspecified()
            || matches!(addr,IpAddr::V4(v) if v.is_broadcast())
        {
            return Err("Нужен адрес одного узла.".into());
        }
        return Ok(s);
    }
    if s.is_empty()
        || s.len() > 253
        || !s.contains('.')
        || !s.bytes().any(|b| b.is_ascii_alphabetic())
        || !s.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err("Укажите один IP или доменное имя без протокола и порта.".into());
    }
    Ok(s)
}
// A gateway selector is an adapter index, never a second arbitrary probe target.
pub(super) fn plan<'a>(action: &str, input: &'a str) -> Result<(&'a str, u32, &'a str), String> {
    let mut args = input.split_whitespace();
    let mut gateway = "";
    if let Some(token) = args.clone().next_back().and_then(|v| v.strip_prefix('@')) {
        if token
            .parse::<u32>()
            .ok()
            .filter(|n| *n <= i32::MAX as u32 && n.to_string() == token)
            .is_none()
        {
            return Err("Для шлюза нужен @индекс из списка или @0.".into());
        }
        args.next_back();
        gateway = token;
    }
    let target = host(args.next().unwrap_or("1.1.1.1"))?;
    let seconds = match action {
        "quality" => 30,
        "short" => 60,
        "watch" => 300,
        "quarter" => 900,
        "long" => 1800,
        "hour" => 3600,
        "custom" => {
            args.next()
                .and_then(|v| v.parse::<u32>().ok())
                .filter(|v| (1..=240).contains(v))
                .ok_or("Введите адрес и минуты от 1 до 240 через пробел.")?
                * 60
        }
        _ => return Err("Неизвестный режим.".into()),
    };
    if args.next().is_some() {
        return Err("Лишние параметры. Укажите один адрес.".into());
    }
    Ok((target, seconds, gateway))
}

#[derive(Default, Debug)]
struct Summary {
    sent: usize,
    received: usize,
    pairs: usize,
    total: f64,
    peak: f64,
    diff: f64,
    previous: Option<f64>,
}
impl Summary {
    fn add(&mut self, n: Option<f64>) {
        self.sent += 1;
        if let Some(v) = n {
            if let Some(p) = self.previous {
                self.diff += (p - v).abs();
                self.pairs += 1;
            }
            self.total += v;
            self.peak = self.peak.max(v);
            self.received += 1;
        }
        self.previous = n;
    }
    fn avg(&self) -> Option<f64> {
        if self.received == 0 {
            return None;
        }
        Some(self.total / self.received as f64)
    }
    fn jitter(&self) -> Option<f64> {
        if self.pairs == 0 {
            return None;
        }
        Some(self.diff / self.pairs as f64)
    }
    fn loss(&self) -> f64 {
        100. * (self.sent - self.received) as f64 / self.sent.max(1) as f64
    }
    fn text(&self) -> String {
        let ms = |v: Option<f64>| v.map(|n| format!("{n:.1} мс")).unwrap_or("—".into());
        let loss = self.loss();
        // Keep a single miss or reply visible even in a four-hour recording.
        let digits = if (loss > 0. && loss < 0.1) || (loss > 99.9 && loss < 100.) {
            3
        } else {
            1
        };
        format!(
            "ответы {}/{} · без ответа {loss:.digits$}% · среднее {} · пик {} · джиттер {}",
            self.received,
            self.sent,
            ms(self.avg()),
            ms((self.received > 0).then_some(self.peak)),
            ms(self.jitter())
        )
    }
}

pub(super) fn summarize(rows: &str, partial: bool) -> Report {
    let mut net = Summary::default();
    let mut local = Summary::default();
    let mut pc: [Summary; 7] = Default::default();
    let mut has_gateway = false;
    let mut missing = 0;
    let mut start = "";
    let mut start_ms = None;
    let mut high = [0; 3];
    let mut gaps = Vec::new();
    let mut last = "";
    let mut sample_table = String::new();
    let mut series = Vec::new();
    let mut first = "";
    for line in rows.lines() {
        let parts = line.split('|').collect::<Vec<_>>();
        if !(10..=11).contains(&parts.len()) || !parts[0].contains('T') {
            continue;
        }
        let parse = |s: &str| s.parse::<f64>().ok().filter(|n| n.is_finite() && *n >= 0.);
        let elapsed = parts.get(10).and_then(|v| v.parse::<u64>().ok());
        let remote = parse(parts[1]);
        net.add(remote);
        series.push(remote);
        if parts[2] != "none" {
            has_gateway = true;
            local.add(parse(parts[2]));
        }
        for (index, (summary, val)) in pc.iter_mut().zip(&parts[3..10]).enumerate() {
            let reading = parse(val);
            if index < 3 && reading.is_some_and(|v| v >= [90., 90., 95.][index]) {
                high[index] += 1;
            }
            summary.add(reading);
        }
        if first.is_empty() {
            first = parts[0];
        }
        last = parts[0];
        if remote.is_none() {
            if missing == 0 {
                start = last;
                start_ms = elapsed;
            }
            missing += 1;
        } else {
            if missing >= 2 {
                let duration = elapsed
                    .zip(start_ms)
                    .and_then(|(end, begin)| end.checked_sub(begin))
                    .map(|ms| format!(" · {:.1} с", ms as f64 / 1000.))
                    .unwrap_or_default();
                gaps.push(format!("{start} → {last}{duration} · {missing} подряд"));
            }
            missing = 0;
        }
        for (i, column) in parts[..10].iter().enumerate() {
            if i > 0 {
                sample_table.push_str(" | ");
            }
            sample_table.push_str(if *column == "none" { "—" } else { column });
        }
        sample_table.push('\n');
    }
    if net.sent == 0 {
        return Err("Замеры не получены. Проверьте адрес и подключение.".into());
    }
    if missing >= 2 {
        gaps.push(format!("{start} → конец записи · {missing} подряд"));
    }
    let state = if partial {
        "Замер остановлен, результаты неполные."
    } else {
        "Замер завершён."
    };
    let mut out = format!("{state}\n{first} → {last}\nСервер · {}\n", net.text());
    if has_gateway {
        out.push_str(&format!("Шлюз · {}\n", local.text()));
    }
    out.push_str(
        "Джиттер — средняя разница соседних ответов. Пропуски ICMP не всегда означают обрыв.\n",
    );
    if net.sent < 5 {
        out.push_str("Для оценки нужно хотя бы пять замеров.\n");
    } else {
        if net.received == 0 {
            out.push_str(
                "Нет ответов сервера. Попробуйте другой узел, ICMP может фильтроваться.\n",
            );
        } else if net.loss() > 2.
            || net.jitter().unwrap_or_default() > 20.
            || net.peak - net.avg().unwrap_or_default() > 80.
        {
            out.push_str("Есть потери или скачки. Сравните с другим сервером и повторите без фоновых загрузок.\n");
        } else if net.avg().unwrap_or_default() > 100. {
            out.push_str("Высокая средняя задержка. Проверьте сервер ближе к вашему региону.\n");
        } else {
            out.push_str("Серьёзных скачков задержки до сервера в этой серии нет.\n");
        }
        if has_gateway {
            if local.received == 0 {
                out.push_str("Участок до шлюза оценить не удалось.\n");
            } else if local.loss() > 2.
                || local.avg().unwrap_or_default() > 20.
                || local.jitter().unwrap_or_default() > 10.
            {
                out.push_str("Есть задержки до шлюза. Сравните Wi-Fi и кабель. Роутер может снижать приоритет ICMP.\n");
            } else {
                out.push_str("Шлюз отвечает стабильно.\n");
            }
        }
    }
    if series.len() > 60 {
        let mut recent = Summary::default();
        for &sample in &series[series.len() - 60..] {
            recent.add(sample);
        }
        out.push_str(&format!("Последние 60 · {}\n", recent.text()));
    }
    if net.sent > 0 {
        let graph = series
            .chunks(series.len().div_ceil(64))
            .map(|slice| {
                if slice.iter().any(Option::is_none) {
                    return '×';
                }
                let peak = slice.iter().flatten().copied().fold(0., f64::max);
                ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█']
                    [(peak / net.peak.max(1.) * 7.).round() as usize]
            })
            .collect::<String>();
        out.push_str(&format!(
            "\nПики задержки по времени · × означает пропуск в интервале\n{graph}\n"
        ));
    }
    let names = [
        "CPU, %",
        "ОЗУ, %",
        "GPU, %",
        "CPU, °C",
        "GPU, °C",
        "Приём, Мбит/с",
        "Отдача, Мбит/с",
    ];
    for (name, s) in names.iter().zip(&pc) {
        if let Some(avg) = s.avg() {
            out.push_str(&format!(
                "{name} · среднее {avg:.1} · максимум {:.1}\n",
                s.peak
            ));
        }
    }
    if pc[0].received > 0 && pc[3].received == 0 && pc[4].received == 0 {
        out.push_str("Температуры недоступны. Для чтения нужен работающий WMI-поставщик LibreHardwareMonitor или OpenHardwareMonitor.\n");
    }
    if high[0] >= 3 {
        out.push_str("Высокая загрузка CPU. Проверьте фоновые процессы.\n");
    }
    if high[1] >= 3 {
        out.push_str("Оперативная память почти занята. Закройте лишние программы.\n");
    }
    if high[2] >= 3 {
        out.push_str("Проверьте время кадра при меньшем разрешении.\n");
    }
    if pc[3].peak.max(pc[4].peak) >= 90. {
        out.push_str("Температура достигала 90 °C. Сверьте пределы для своей модели и проверьте охлаждение.\n");
    }
    out.push_str(&format!(
        "\nСерии из двух и более пропусков · {}\n",
        gaps.len()
    ));
    for g in gaps.iter().rev() {
        out.push_str(g);
        out.push('\n');
    }
    out.push_str("\nВсе замеры. Прочерк — нет данных или нет нового показания датчика.\nВремя | сервер мс | шлюз мс | CPU % | ОЗУ % | GPU % | CPU °C | GPU °C | приём | отдача (Мбит/с)\n");
    out.push_str(&sample_table);
    Ok(out)
}

pub(super) fn transfer_blocks(full: bool) -> &'static [u32] {
    const BLOCKS: [u32; 4] = [1_000_000, 5_000_000, 25_000_000, 100_000_000];
    if full { &BLOCKS } else { &BLOCKS[..3] }
}

pub(super) fn megabits_per_second(bytes: u32, seconds: f64) -> f64 {
    bytes as f64 * 8. / seconds / 1e6
}

pub(super) fn pcm_peak(samples: &[i16]) -> Option<u16> {
    samples.iter().map(|sample| sample.unsigned_abs()).max()
}

pub(super) fn tone(left: bool) -> Vec<u8> {
    let mut data = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
    data.extend(44100u32.to_le_bytes());
    data.extend(176400u32.to_le_bytes());
    data.extend(b"\x04\0\x10\0data");
    data.extend(88200u32.to_le_bytes());
    for i in 0usize..22050 {
        let gain = i.min(22049 - i).min(600) as f64 / 600.;
        let value =
            (3000. * gain * (std::f64::consts::TAU * 500. * i as f64 / 44100.).sin()) as i16;
        data.extend((if left { value } else { 0 }).to_le_bytes());
        data.extend((if left { 0 } else { value }).to_le_bytes());
    }
    data[4..8].copy_from_slice(&88236u32.to_le_bytes());
    data
}
pub(super) fn drift(x: i16, y: i16) -> f64 {
    let axis = |v: i16| v as f64 / if v < 0 { 32768. } else { 32767. };
    100. * axis(x).hypot(axis(y)).min(1.)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dns_labels_preserve_scope_and_unknown_resolvers() {
        let row = describe_dns(
            "Индекс 8 · VPN · 1.0.0.1, 2001:4860:4860::8888, fe80::1%8, 172.31.0.1, 172.32.0.1",
        );
        assert_eq!(
            row,
            "Индекс 8 · VPN · 1.0.0.1 (Cloudflare), 2001:4860:4860::8888 (Google), fe80::1%8 (локальный), 172.31.0.1 (локальный), 172.32.0.1 (другой DNS)"
        );
    }
    #[test]
    fn bounds_and_single_target() {
        assert_eq!(
            plan("custom", "example.org 240").unwrap(),
            ("example.org", 14400, "")
        );
        for s in [
            "1.1.1.1 0",
            "127.0.0.1 241",
            "host.com 3 other",
            "192.0.2.0/24 3",
            "-n 4",
            "a.b;ls 1",
            "http://host.com 2",
            "224.0.0.1 2",
            "0.0.0.0 2",
        ] {
            assert!(plan("custom", s).is_err());
        }
    }
    #[test]
    fn gateway_selector_is_an_index_only() {
        assert_eq!(plan("short", "@0").unwrap(), ("1.1.1.1", 60, "0"));
        assert_eq!(
            plan("custom", "example.org 15 @8").unwrap(),
            ("example.org", 900, "8")
        );
        assert_eq!(plan("quarter", "::1").unwrap(), ("::1", 900, ""));
        for bad in [
            "@127.0.0.1",
            "@-1",
            "@",
            "@3 @2",
            "@00",
            "::ffff:224.0.0.1",
            "@4294967295",
        ] {
            assert!(plan("watch", bad).is_err());
        }
    }
    #[test]
    fn skipped_gateway_is_distinct_from_unanswered_probes() {
        let report = |gateway: &str| {
            let rows = (0..5)
                .map(|i| format!("T{i}|0|{gateway}|50|40|—|—|—|—|—\n"))
                .collect::<String>();
            summarize(&rows, false).unwrap()
        };
        // sample.ps1 emits "none" for @0 and a dash for a failed probe.
        let skipped = report("none");
        assert!(skipped.contains("Сервер · ответы 5/5"));
        assert!(!skipped.contains("Шлюз ·") && !skipped.contains("до шлюза"));
        assert!(report("—").contains("Участок до шлюза оценить не удалось"));
        assert!(report("1").contains("Шлюз отвечает стабильно"));
    }
    #[test]
    fn long_recordings_distinguish_rare_losses_and_replies_from_exact_extremes() {
        let mut replies = Summary::default();
        let mut misses = Summary::default();
        for _ in 0..14_399 {
            replies.add(Some(10.));
            misses.add(None);
        }
        assert!(replies.text().contains("без ответа 0.0%"));
        assert!(misses.text().contains("без ответа 100.0%"));
        replies.add(None);
        misses.add(Some(10.));
        assert!(replies.text().contains("14399/14400 · без ответа 0.007%"));
        assert!(misses.text().contains("1/14400 · без ответа 99.993%"));
    }
    #[test]
    fn losses_break_jitter() {
        let mut s = Summary::default();
        for n in [Some(10.), Some(30.), None, Some(100.)] {
            s.add(n);
        }
        assert_eq!(s.jitter(), Some(20.));
        assert_eq!(s.loss(), 25.);
    }
    #[test]
    fn outage_history_omits_single_misses() {
        let rows = ["10", "-", "20", "-", "-", "25", "-", "-"]
            .iter()
            .enumerate()
            .map(|(i, x)| format!("T{i}|{x}|none|50|40|—|—|—|—|—\n"))
            .collect::<String>();
        let text = summarize(&rows, true).unwrap();
        assert!(
            text.contains("T3 → T5")
                && text.contains("T6 → конец записи")
                && !text.contains("Шлюз отвечает")
                && !text.contains("CPU, °C")
        );
    }
    #[test]
    fn graph_distinguishes_unanswered_and_instant_replies() {
        let text=summarize("T0|0|1|95|93|99|92|90|12|23\nT1|—|2|95|93|99|92|90|12|23\nT2|81|2|95|93|99|92|90|12|23",false).unwrap();
        assert!(
            text.contains("▁×█")
                && text.contains("Высокая загрузка CPU")
                && text.contains("охлаждение")
        );
        assert!(summarize("Ошибка", false).is_err());
    }
    #[test]
    fn all_rows_and_real_outage_duration_survive_export() {
        let data = (0..121)
            .map(|i| {
                let rtt = if matches!(i, 1 | 2) { "—" } else { "0" };
                let cpu = if i < 3 { 92 } else { 10 };
                format!("T{i}|{rtt}|none|{cpu}|22|—|—|—|—|—|{}\n", i * 1200)
            })
            .collect::<String>();
        let text = summarize(&data, false).unwrap();
        assert!(text.contains("T1 → T3 · 2.4 с"));
        assert!(text.contains("Последние 60 · ответы 60/60"));
        assert!(text.contains("Высокая загрузка CPU"));
        assert_eq!(text.lines().filter(|l| l.contains(" | ")).count(), 122);
        assert!(!text.contains("144000"));
    }
    #[test]
    fn controller_and_calibration() {
        assert_eq!(drift(-16384, 0), 50.);
        assert_eq!(drift(i16::MIN, i16::MAX), 100.);
        for left in [false, true] {
            let bytes = tone(left);
            assert_eq!(bytes.len(), 88244);
            for pair in bytes[44..].as_chunks::<4>().0 {
                assert_eq!(if left { &pair[2..] } else { &pair[..2] }, [0, 0]);
            }
        }
    }
}
