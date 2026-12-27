//! Test planning and scoring are independent of Windows and the bundled engine.
use super::*;
#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub(super) struct Target {
    pub id: String,
    pub name: String,
    pub url: String,
    pub required: bool,
    pub ping_only: bool,
    #[serde(skip)]
    pub resolve: Option<String>,
    pub accepted_codes: Option<Vec<u16>>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ResultKind {
    Pass,
    Fail,
    Unsupported,
    Unconfirmed,
}
#[derive(Debug)]
pub(super) struct Measurement<'a> {
    pub target: &'a Target,
    pub protocol: &'static str,
    pub result: ResultKind,
    pub ms: u64,
    pub detail: String,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Score {
    pub pass: usize,
    pub measured: usize,
    pub time: u64,
    pub eligible: bool,
}
impl Score {
    pub fn rate(&self) -> f64 {
        self.pass as f64 / self.measured.max(1) as f64
    }
    pub fn avg(&self) -> f64 {
        self.time as f64 / self.pass.max(1) as f64
    }
    pub fn compare(&self, other: &Self) -> std::cmp::Ordering {
        other
            .rate()
            .total_cmp(&self.rate())
            .then_with(|| other.pass.cmp(&self.pass))
            .then_with(|| self.avg().total_cmp(&other.avg()))
    }
}
pub(super) fn plan(opts: &Value, key: &str) -> Vec<&'static Profile> {
    let first = selected(opts);
    if matches!(key, "selected" | "dpi-selected") {
        return vec![first];
    }
    if key != "quick" {
        return profiles().iter().collect();
    }
    let priority = [
        "general",
        "general-alt",
        "general-alt2",
        "general-alt6",
        "general-fake-tls-auto",
    ];
    let mut choices = vec![first];
    for p in profiles()
        .iter()
        .filter(|p| priority.contains(&p.id.as_str()))
        .chain(profiles())
    {
        if choices.len() == 5 {
            break;
        }
        if !choices.iter().any(|e| e.id == p.id) {
            choices.push(p)
        }
    }
    choices
}
pub(super) fn targets(quick: bool) -> Vec<Target> {
    let mut t: Vec<Target> =
        serde_json::from_str(include_str!("../../../resources/catalogs/targets.json"))
            .expect("catalog");
    if quick {
        t.retain(|v| {
            matches!(
                v.id.as_str(),
                "DiscordMain"
                    | "DiscordGateway"
                    | "DiscordCDN"
                    | "YouTubeWeb"
                    | "YouTubeImage"
                    | "GoogleMain"
            )
        })
    }
    t
}
pub(super) fn score(all: &[Target], results: &[Measurement]) -> Score {
    let mut s = Score {
        pass: 0,
        measured: 0,
        time: 0,
        eligible: true,
    };
    for target in all.iter().filter(|t| !t.ping_only) {
        let mut coverage = false;
        let mut passed = false;
        for m in results
            .iter()
            .filter(|m| m.target.id == target.id && m.protocol != "PING")
        {
            coverage = true;
            if m.result == ResultKind::Unsupported {
                continue;
            }
            s.measured += 1;
            if m.result == ResultKind::Pass {
                s.pass += 1;
                s.time += m.ms;
                passed = true
            } else if target.required {
                s.eligible = false
            }
        }
        s.eligible &= coverage && (!target.required || passed)
    }
    s.eligible &= s.pass > 0 && s.pass * 5 >= s.measured * 4;
    s
}
pub(super) fn classify(t: &Target, exit: i32, code: u16) -> (ResultKind, String) {
    use ResultKind::*;
    match exit {
        2 | 4 => (Unsupported, "Недоступно в этой версии curl".into()),
        6 => (Fail, "Не удалось определить адрес DNS".into()),
        28 => (Fail, "Тайм-аут".into()),
        35 => (Fail, "Ошибка TLS".into()),
        60 => (Fail, "Сертификат не подтверждён".into()),
        0 => {
            let ok = t
                .accepted_codes
                .as_ref()
                .map_or_else(|| (200..400).contains(&code), |list| list.contains(&code));
            (if ok { Pass } else { Unconfirmed }, format!("HTTP {code}"))
        }
        _ => (Fail, format!("curl · ошибка {exit}")),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn perfect(t: &[Target]) -> Vec<Measurement<'_>> {
        t.iter()
            .map(|target| Measurement {
                target,
                protocol: if target.ping_only { "PING" } else { "HTTP/1.1" },
                result: ResultKind::Pass,
                ms: 25,
                detail: "ok".into(),
            })
            .collect()
    }
    #[test]
    fn quick_always_includes_current() {
        for p in profiles() {
            let v = serde_json::json!({"strategyId":p.id});
            let list = plan(&v, "quick");
            assert_eq!(list.len(), 5);
            assert_eq!(list[0].id, p.id);
            assert_eq!(plan(&v, "selected").len(), 1);
            assert_eq!(plan(&v, "dpi-selected").len(), 1);
            assert_eq!(plan(&v, "full").len(), 24);
        }
        let q = targets(true);
        assert_eq!(q.len(), 6);
        assert_eq!(targets(false).len(), 16);
        assert!(targets(false).iter().all(|t| t.resolve.is_none()));
    }
    #[test]
    fn remote_response_rules() {
        let t = targets(true);
        let cdn = t.iter().find(|t| t.id == "DiscordCDN").unwrap();
        assert_eq!(classify(cdn, 0, 403).0, ResultKind::Pass);
        assert_eq!(classify(&t[0], 0, 403).0, ResultKind::Unconfirmed);
        assert_eq!(classify(&t[0], 60, 200).0, ResultKind::Fail);
        assert_eq!(classify(&t[0], 4, 0).0, ResultKind::Unsupported);
        assert!(
            t.iter()
                .all(|v| v.url.starts_with("https://") && !v.name.is_empty())
        );
    }
    #[test]
    fn missing_targets_unavailable_protocols_ping() {
        let all = targets(false);
        let mut m = perfect(&all);
        let good = score(&all, &m);
        assert!(good.eligible);
        assert_eq!(good.measured, 12);
        assert_eq!(good.avg(), 25.);
        m[0].result = ResultKind::Unsupported;
        assert!(!score(&all, &m).eligible);
        m[0].result = ResultKind::Fail;
        assert!(!score(&all, &m).eligible);
        m[0].result = ResultKind::Pass;
        m[1].result = ResultKind::Unsupported;
        assert!(score(&all, &m).eligible);
        m.remove(1);
        assert!(!score(&all, &m).eligible);
    }
    #[test]
    fn threshold_and_tie_breaks() {
        let t = targets(true);
        let mut m = perfect(&t);
        let a = score(&t, &m);
        m[1].result = ResultKind::Fail;
        let b = score(&t, &m);
        assert!(b.eligible);
        assert!(a.compare(&b).is_lt());
        m[2].result = ResultKind::Fail;
        assert!(!score(&t, &m).eligible);
        let slow = Score {
            time: a.time + 1,
            ..a
        };
        assert!(a.compare(&slow).is_lt());
        assert!(!m[0].detail.is_empty());
    }
}
