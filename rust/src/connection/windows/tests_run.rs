use super::super::ranking::*;
use super::*;
use std::sync::Mutex;
use std::time::Instant;

static PROGRESS: Mutex<Option<String>> = Mutex::new(None);
pub fn progress() -> Option<String> {
    PROGRESS.lock().ok()?.clone()
}
struct Clear;
impl Drop for Clear {
    fn drop(&mut self) {
        stage(None)
    }
}
fn stage(s: Option<String>) {
    if let Ok(mut p) = PROGRESS.lock() {
        *p = s
    }
}
fn measure<'a>(ctx: &Context, target: &'a Target, protocol: &'static str) -> Measurement<'a> {
    let start = Instant::now();
    let mut cmd = if target.ping_only {
        let mut p = tool("ping.exe");
        p.args(["-n", "1", "-w", "1000", &target.url]);
        p
    } else {
        let mut c = tool("curl.exe");
        c.args([
            "-q",
            "--silent",
            "--noproxy",
            "*",
            "--connect-timeout",
            "3",
            "--max-time",
            "6",
            "--max-filesize",
            "8388608",
            "--output",
            "NUL",
            "--range",
            "0-65535",
            "--write-out",
            "%{http_code}",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--location",
            "--max-redirs",
            "3",
        ]);
        match protocol {
            "TLS 1.2" => c.args(["--tlsv1.2", "--tls-max", "1.2"]),
            "TLS 1.3" => c.args(["--tlsv1.3", "--tls-max", "1.3"]),
            _ => c.arg("--http1.1"),
        };
        c.arg(&target.url);
        c
    };
    let mut run = || -> Fallible<(ResultKind, String)> {
        let mut child = cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .spawn()
            .map_err(err)?;
        loop {
            if ctx.cancelled() || start.elapsed() > Duration::from_secs(9) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Проверка прервана".into());
            }
            match child.try_wait() {
                Ok(Some(_)) => break,
                Ok(None) => thread::sleep(Duration::from_millis(35)),
                Err(e) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(err(e));
                }
            }
        }
        let o = child.wait_with_output().map_err(err)?;
        let raw = String::from_utf8_lossy(&o.stdout);
        if target.ping_only {
            return Ok(if o.status.success() && raw.contains("TTL=") {
                (ResultKind::Pass, "ответ".into())
            } else {
                (ResultKind::Unconfirmed, "нет ответа".into())
            });
        }
        Ok(classify(
            target,
            o.status.code().unwrap_or(-1),
            raw.trim().parse().unwrap_or_default(),
        ))
    };
    let (result, detail) = run().unwrap_or_else(|e| (ResultKind::Fail, e));
    Measurement {
        target,
        protocol,
        result,
        detail,
        ms: start.elapsed().as_millis() as u64,
    }
}
fn batch(ctx: &Context, all: &[Target], quick: bool, text: &mut Vec<String>) -> Fallible<Score> {
    let mut work = vec![];
    for target in all {
        if target.ping_only {
            work.push((target, "PING"));
            continue;
        }
        work.push((target, "HTTP/1.1"));
        if !quick {
            work.push((target, "TLS 1.2"));
            work.push((target, "TLS 1.3"))
        }
    }
    let mut rows = vec![];
    for part in work.chunks(8) {
        if ctx.cancelled() {
            return Err("Подбор отменён".into());
        }
        thread::scope(|s| {
            let jobs: Vec<_> = part
                .iter()
                .map(|&(t, proto)| s.spawn(move || measure(ctx, t, proto)))
                .collect();
            for j in jobs {
                rows.push(j.join().map_err(|_| "Ошибка сетевой проверки")?)
            }
            Ok::<(), String>(())
        })?;
    }
    if ctx.cancelled() {
        return Err("Подбор отменён".into());
    }
    let result = score(all, &rows);
    text.push(format!(
        "  {}/{} · {:.0}% · среднее {:.0} мс",
        result.pass,
        result.measured,
        result.rate() * 100.,
        result.avg()
    ));
    for m in rows {
        let mark = match m.result {
            ResultKind::Pass => "✓",
            ResultKind::Unsupported => "—",
            ResultKind::Fail => "×",
            ResultKind::Unconfirmed => "?",
        };
        text.push(format!(
            "  {mark}  {} · {} · {} · {} мс",
            m.target.name, m.protocol, m.detail, m.ms
        ))
    }
    Ok(result)
}
fn compare(engine: &mut Engine, ctx: &Context, opts: &Value, key: &str) -> Report {
    let quick = key == "quick";
    let all = targets(quick);
    let choices = plan(opts, key);
    let mut report = vec!["Без модуля".into()];
    stage(Some("Проверка без модуля".into()));
    batch(ctx, &all, quick, &mut report)?;
    let mut ranked = vec![];
    let mut test = |profile: &'static Profile, title: String| -> Fallible<Option<Score>> {
        if ctx.cancelled() {
            return Err("Подбор отменён".into());
        }
        stage(Some(title.clone()));
        report.push(format!("\n{title}"));
        if let Err(e) = engine.start(ctx, profile, opts) {
            report.push(e);
            return Ok(None);
        }
        let score = batch(ctx, &all, quick, &mut report);
        let alive = engine.active().is_some();
        engine.stop();
        if !alive {
            report.push("Модуль завершился".into());
            return Ok(None);
        }
        Ok(Some(score?))
    };
    for (index, p) in choices.iter().enumerate() {
        if let Some(s) = test(
            p,
            format!("{} из {} · {}", index + 1, choices.len(), p.name),
        )? {
            if s.eligible {
                ranked.push((*p, s))
            }
        }
    }
    ranked.sort_by(|(p, a), (q, b)| a.compare(b).then_with(|| p.id.cmp(&q.id)));
    let mut winner = None;
    for (p, _) in ranked.iter().take(3) {
        if test(p, format!("Повторно · {}", p.name))?.is_some_and(|s| s.eligible)
            && winner.is_none()
        {
            winner = Some(*p)
        }
    }
    if ctx.cancelled() {
        return Err("Подбор отменён".into());
    }
    report.insert(
        0,
        winner.map_or_else(
            || "Нет профиля с подтверждённым результатом.".to_owned(),
            |p| format!("Рекомендуемый профиль · {} ({})", p.name, p.id),
        ),
    );
    let text = report.join("\n");
    save(&ctx.data.join("last-test.txt"), text.as_bytes())?;
    if let Some(p) = winner {
        save(&ctx.data.join("recommendation.txt"), p.id.as_bytes())?
    }
    Ok(text)
}
pub(super) fn auto(engine: &mut Engine, ctx: &Context, opts: &Value, key: &str) -> Report {
    let _cleanup = Clear;
    let path = ctx.data.join("recommendation.txt");
    if path.exists() {
        fs::remove_file(&path).map_err(err)?;
    }
    let original = engine.active();
    if original.is_none() {
        check_running()?;
    }
    let test = Context {
        data: ctx.data.join("profile-check"),
        bundle: ctx.bundle.clone(),
        confirmed: true,
        cancel: ctx.cancel.clone(),
    };
    super::super::prepare_into(ctx, opts, &test.data)?;
    if ctx.cancelled() {
        return Err("Подбор отменён".into());
    }
    let tmp = test.data.join("recommendation.txt");
    if tmp.exists() {
        fs::remove_file(tmp).map_err(err)?;
    }
    let mut runner = Engine::default();
    let chosen = original
        .as_ref()
        .and_then(|id| profiles().iter().find(|p| &p.id == id));
    let recovery = ctx.data.join("restore-profile.txt");
    if let Some(p) = chosen {
        save(&recovery, p.id.as_bytes())?;
        engine.stop()
    }
    let mut result = compare(&mut runner, &test, opts, key);
    runner.stop();
    if let Some(p) = chosen {
        stage(Some("Восстановление исходного подключения".into()));
        let restore = Context {
            data: ctx.data.clone(),
            bundle: ctx.bundle.clone(),
            confirmed: true,
            cancel: Default::default(),
        };
        engine
            .start(&restore, p, opts)
            .map_err(|e| format!("Не удалось вернуть профиль {} · {e}", p.name))?;
        fs::remove_file(&recovery).map_err(err)?;
    }
    if let Ok(text) = &result {
        save(&ctx.data.join("last-test.txt"), text.as_bytes())?;
        let temp = test.data.join("recommendation.txt");
        if temp.exists() {
            save(&path, &fs::read(&temp).map_err(err)?)?;
            let _ = fs::remove_file(temp);
        }
    }
    if ctx.cancelled() {
        result = Err("Подбор отменён.".into())
    }
    result
}
pub(super) fn apply(engine: &mut Engine, ctx: &Context, opts: &Value) -> Report {
    let id = fs::read_to_string(ctx.data.join("recommendation.txt"))
        .map_err(|_| "Сначала завершите подбор и получите подтверждённую рекомендацию.")?;
    let next = profiles()
        .iter()
        .find(|p| p.id == id)
        .ok_or("Рекомендация устарела. Повторите подбор.")?;
    let current = engine.active();
    let old = current
        .as_ref()
        .and_then(|v| profiles().iter().find(|p| &p.id == v));
    if current.is_none() {
        check_running()?;
    }
    if ctx.cancelled() {
        return Err("Отменено".into());
    }
    if let Some(p) = old {
        save(&ctx.data.join("restore-profile.txt"), p.id.as_bytes())?;
        engine.stop()
    }
    let attempt = (|| -> Fallible<()> {
        if old.is_none() {
            prepare(ctx, opts)?;
        }
        engine.start(ctx, next, opts)?;
        if ctx.cancelled() {
            return Err("Отменено".into());
        }
        settings::change(&ctx.data, "strategyId", serde_json::json!(id))
    })();
    if let Err(e) = attempt {
        engine.stop();
        if let Some(p) = old {
            let restore = Context {
                data: ctx.data.clone(),
                bundle: ctx.bundle.clone(),
                confirmed: true,
                cancel: Default::default(),
            };
            engine
                .start(&restore, p, opts)
                .map_err(|reason| format!("{e} · Не удалось вернуть профиль: {reason}"))?;
        }
        if old.is_some() {
            let _ = fs::remove_file(ctx.data.join("restore-profile.txt"));
        }
        return Err(e);
    }
    let _ = fs::remove_file(ctx.data.join("restore-profile.txt"));
    Ok(format!("Включён рекомендуемый профиль «{}».", next.name))
}
