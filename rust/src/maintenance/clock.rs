use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn days(y: u64, m: u64) -> u64 {
    match m {
        2 if y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400)) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}
pub fn format(seconds: u64) -> String {
    let mut n = seconds / 86400;
    let (mut y, mut m) = (1970, 1);
    while n >= days(y, m) {
        n -= days(y, m);
        m += 1;
        if m == 13 {
            y += 1;
            m = 1;
        }
    }
    format!(
        "{y:04}-{m:02}-{:02}T{:02}:{:02}:{:02}Z",
        n + 1,
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

pub fn parse(input: &str) -> Option<u64> {
    if !input.is_ascii() || input.len() < 20 {
        return None;
    }
    let n = |a: usize, b: usize| {
        let field = input.get(a..b)?;
        field
            .bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| field.parse::<u64>().ok())
            .flatten()
    };
    let (y, m, d, h, mi, s) = (
        n(0, 4)?,
        n(5, 7)?,
        n(8, 10)?,
        n(11, 13)?,
        n(14, 16)?,
        n(17, 19)?,
    );
    if !(1970..=9999).contains(&y)
        || !(1..=12).contains(&m)
        || d == 0
        || d > days(y, m)
        || h > 23
        || mi > 59
        || s > 59
        || [4, 7, 10, 13, 16].map(|i| input.as_bytes()[i]) != *b"--T::"
    {
        return None;
    }
    let mut zone = &input[19..];
    if let Some(frac) = zone.strip_prefix('.') {
        zone = frac.trim_start_matches(|c: char| c.is_ascii_digit());
        if !(1..=16).contains(&(frac.len() - zone.len())) {
            return None;
        }
    }
    let offset = if zone == "Z" {
        0
    } else {
        if zone.len() != 6 || &zone[3..4] != ":" {
            return None;
        }
        if !zone[1..3]
            .bytes()
            .chain(zone[4..].bytes())
            .all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let hour = zone[1..3].parse::<i64>().ok()?;
        let minute = zone[4..].parse::<i64>().ok()?;
        if !(0..=14).contains(&hour) || !(0..60).contains(&minute) || (hour == 14 && minute != 0) {
            return None;
        }
        (hour * 3600 + minute * 60)
            * match &zone[..1] {
                "+" => 1,
                "-" => -1,
                _ => return None,
            }
    };
    let years = (1970..y).map(|a| 337 + days(a, 2)).sum::<u64>();
    let months = (1..m).map(|a| days(y, a)).sum::<u64>();
    ((years + months + d - 1) * 86400 + h * 3600 + mi * 60 + s).checked_add_signed(-offset)
}
