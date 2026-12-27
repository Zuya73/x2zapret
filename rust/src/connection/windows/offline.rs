//! Exercise the bundled parser only, with the same argument expansion as the client.
use super::*;

pub fn dry_run(ctx: &Context) -> Fallible<usize> {
    let root = ctx.data.join("offline profile checks");
    let bin = root.join("engine");
    let lists = root.join("runtime-lists");
    let mut opts = settings::load(&ctx.data)?;
    let mut count = 0;
    for (game, ip) in [("Disabled", "None"), ("TcpAndUdp", "Loaded")] {
        opts["gameFilter"] = game.into();
        opts["ipSet"] = ip.into();
        prepare_into(ctx, &opts, &root)?;
        for profile in profiles() {
            let args = arguments(profile, &bin, &lists, &opts)?;
            for attempt in 1..=3 {
                let path = root.join("parser.log");
                let log = fs::File::create(&path).map_err(err)?;
                let mut child = command(&bin.join("winws2.exe"))
                    .arg("--dry-run")
                    .args(&args)
                    .current_dir(&bin)
                    .stdin(Stdio::null())
                    .stdout(log.try_clone().map_err(err)?)
                    .stderr(log)
                    .spawn()
                    .map_err(err)?;
                let start = std::time::Instant::now();
                let status = loop {
                    if let Some(exit) = child.try_wait().map_err(err)? {
                        break exit;
                    }
                    if start.elapsed() >= Duration::from_secs(15) {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err(format!("Тайм-аут проверки {}", profile.id));
                    }
                    thread::sleep(Duration::from_millis(20));
                };
                if status.success() {
                    count += 1;
                    break;
                }
                let bytes = fs::read(&path).map_err(err)?;
                let diagnostic = String::from_utf8_lossy(&bytes);
                // Match the WPF harness: retry only if Windows failed before the banner.
                if attempt == 3 || !diagnostic.trim().is_empty() {
                    return Err(format!("{} / {game} / {status}: {diagnostic}", profile.id));
                }
                thread::sleep(Duration::from_millis(200));
            }
        }
    }
    Ok(count)
}
