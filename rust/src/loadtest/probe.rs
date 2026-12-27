//! A single read-only WMI query per run. Its lifetime is bounded even when WMI hangs.
use super::{Checked, Context, check, thermal::Frame};
use std::io::{BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

pub(super) struct Probe {
    child: Child,
    frames: Receiver<Frame>,
}
impl Drop for Probe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Probe {
    pub(super) fn start(ctx: &Context) -> Checked<(Self, Frame)> {
        check(ctx)?;
        let base = crate::system::command::system_dir()?.join(r"WindowsPowerShell\v1.0");
        let (send, frames) = mpsc::sync_channel(2);
        let child = Command::new(base.join("powershell.exe"))
            .current_dir(&base)
            .env("PSModulePath", base.join("Modules"))
            .creation_flags(0x0800_0000)
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                include_str!("thermal.ps1"),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Сбор датчиков Windows недоступен.")?;
        let mut probe = Self { child, frames };
        let stdout = probe
            .child
            .stdout
            .take()
            .ok_or("Сбор датчиков недоступен.")?;
        std::thread::Builder::new()
            .name("x2-sensor-reader".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut line = Vec::new();
                    if (&mut reader)
                        .take(256 * 1024)
                        .read_until(b'\n', &mut line)
                        .is_err()
                        || !line.ends_with(b"\n")
                    {
                        break;
                    }
                    let Ok(frame) = serde_json::from_slice(&line) else {
                        break;
                    };
                    if send.send(frame).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| "Нет потока для чтения датчиков.")?;
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            check(ctx)?;
            if let Some(frame) = probe.next()? {
                return Ok((probe, frame));
            }
        }
        Err("Истекло время ожидания датчиков.".into())
    }
    pub(super) fn next(&self) -> Checked<Option<Frame>> {
        match self.frames.recv_timeout(Duration::from_millis(25)) {
            Ok(data) => Ok(Some(data)),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
            Err(_) => Err("Потеряна связь с датчиками.".into()),
        }
    }
}
