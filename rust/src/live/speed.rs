//! Fixed HTTPS endpoint, no redirects, no proxy and no filesystem access.
use crate::api::{Context, Report};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows_sys::{
    Win32::{
        Networking::WinHttp::*,
        Security::Cryptography::{BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom},
    },
    core::w,
};

struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, String> {
        if raw.is_null() {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}
struct Client {
    connection: Handle,
    _session: Handle,
    deadline: Instant,
}
fn ok(code: i32) -> Result<(), String> {
    if code == 0 {
        Err(std::io::Error::last_os_error().to_string())
    } else {
        Ok(())
    }
}
impl Client {
    fn open(deadline: Instant) -> Result<Self, String> {
        unsafe {
            let session = Handle::new(WinHttpOpen(
                w!("x2zapret"),
                WINHTTP_ACCESS_TYPE_NO_PROXY,
                null(),
                null(),
                0,
            ))?;
            ok(WinHttpSetTimeouts(session.0, 5000, 5000, 7000, 7000))?;
            let connection = Handle::new(WinHttpConnect(
                session.0,
                w!("speed.cloudflare.com"),
                443,
                0,
            ))?;
            Ok(Self {
                connection,
                _session: session,
                deadline,
            })
        }
    }
    fn check(&self, ctx: &Context) -> Result<(), String> {
        if ctx.cancelled() {
            Err("Отменено.".into())
        } else if Instant::now() >= self.deadline {
            Err("Лимит времени — три минуты.".into())
        } else {
            Ok(())
        }
    }

    fn transfer(&self, upload: bool, size: u32, ctx: &Context) -> Result<f64, String> {
        self.check(ctx)?;
        let verb = if upload { w!("POST") } else { w!("GET") };
        let path = format!("/__{}?bytes={size}\0", if upload { "up" } else { "down" })
            .encode_utf16()
            .collect::<Vec<_>>();
        let mut block = vec![0u8; 65536];
        // All WinHTTP handles are synchronous. Buffers live through each call on this thread.
        unsafe {
            if upload
                && BCryptGenRandom(
                    null_mut(),
                    block.as_mut_ptr(),
                    block.len() as u32,
                    BCRYPT_USE_SYSTEM_PREFERRED_RNG,
                ) < 0
            {
                return Err("Не удалось создать тестовый блок.".into());
            }
            let req = Handle::new(WinHttpOpenRequest(
                self.connection.0,
                verb,
                path.as_ptr(),
                null(),
                null(),
                null(),
                WINHTTP_FLAG_SECURE,
            ))?;
            let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            ok(WinHttpSetOption(
                req.0,
                WINHTTP_OPTION_REDIRECT_POLICY,
                (&raw const never).cast(),
                4,
            ))?;
            let start = Instant::now();
            let mut remaining = if upload { size } else { 0 };
            ok(WinHttpSendRequest(
                req.0,
                null(),
                0,
                null(),
                0,
                remaining,
                0,
            ))?;
            while remaining > 0 {
                self.check(ctx)?;
                let n = remaining.min(block.len() as u32);
                let mut sent = 0;
                ok(WinHttpWriteData(req.0, block.as_ptr().cast(), n, &mut sent))?;
                if sent == 0 || sent > n {
                    return Err("Неполная отправка тестового блока.".into());
                }
                remaining -= sent;
            }
            ok(WinHttpReceiveResponse(req.0, null_mut()))?;
            let mut status = 0u32;
            ok(WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut 4,
                null_mut(),
            ))?;
            if !(200..300).contains(&status) {
                return Err(format!("Ответ Cloudflare · HTTP {status}"));
            }
            let mut received = 0u32;
            loop {
                self.check(ctx)?;
                let mut n = 0;
                ok(WinHttpReadData(
                    req.0,
                    block.as_mut_ptr().cast(),
                    block.len() as u32,
                    &mut n,
                ))?;
                if n == 0 {
                    break;
                }
                received += n;
                if received > if upload { 65536 } else { size } {
                    return Err("Размер ответа превышает ожидаемый.".into());
                }
            }
            if !upload && received != size {
                return Err("Получен неполный тестовый блок.".into());
            }
            Ok(start.elapsed().as_secs_f64())
        }
    }
}

pub(super) fn measure(full: bool, ctx: &Context) -> Report {
    let deadline = Instant::now() + Duration::from_secs(180);
    let client = Client::open(deadline)?;
    client.transfer(false, 0, ctx)?;
    let mut idle = 0.;
    for _ in 0..5 {
        idle += client.transfer(false, 0, ctx)? * 200.;
    }
    let mut report = format!("Cloudflare · без нагрузки {idle:.1} мс\n");
    let mut loaded = Vec::new();
    for upload in [false, true] {
        let mut elapsed = 0.;
        let mut bytes = 0u32;
        let done = AtomicBool::new(false);
        let sent = std::thread::scope(|scope| {
            let monitor = scope.spawn(|| {
                if let Ok(other) = Client::open(deadline) {
                    // Exclude the second connection's DNS/TLS setup, as with the idle probes.
                    if done.load(Ordering::Acquire) || other.transfer(false, 0, ctx).is_err() {
                        return;
                    }
                    while !ctx.cancelled() && !done.load(Ordering::Acquire) {
                        std::thread::park_timeout(Duration::from_millis(500));
                        if done.load(Ordering::Acquire) {
                            break;
                        }
                        let Ok(time) = other.transfer(false, 0, ctx) else {
                            break;
                        };
                        if !done.load(Ordering::Acquire) {
                            loaded.push(time * 1000.);
                        }
                    }
                }
            });
            let result = (|| -> Result<(), String> {
                for &n in super::metrics::transfer_blocks(full) {
                    let duration = client.transfer(upload, n, ctx)?;
                    bytes += n;
                    elapsed += duration;
                    if duration >= 3. {
                        break;
                    }
                }
                Ok(())
            })();
            done.store(true, Ordering::Release);
            monitor.thread().unpark();
            let _ = monitor.join();
            result
        });
        if bytes > 0 && elapsed > 0. {
            let name = if upload {
                "Отдача"
            } else {
                "Загрузка"
            };
            report.push_str(&format!(
                "{name} · {:.1} Мбит/с ({} МБ)\n",
                super::metrics::megabits_per_second(bytes, elapsed),
                bytes / 1_000_000
            ));
        }
        if let Err(e) = sent {
            return Ok(format!("{report}Измерение не завершено. {e}"));
        }
    }
    if !loaded.is_empty() {
        let ms = loaded.iter().sum::<f64>() / loaded.len() as f64;
        report.push_str(&format!(
            "Под нагрузкой {ms:.1} мс · изменение {:+.1} мс · проб {}",
            ms - idle,
            loaded.len()
        ));
        if ms - idle > 50. {
            report.push_str("\nБольшой рост задержки. Повторите замер по кабелю и проверьте настройки очередей роутера.");
        } else if ms - idle > 20. {
            report.push_str("\nЗадержка выросла. Сравните с подключением по кабелю.");
        } else {
            report.push_str("\nЗначительного роста задержки в этой серии нет.");
        }
    } else {
        report.push_str("Задержку под нагрузкой измерить не удалось. На быстрых линиях выберите подробный режим.");
    }
    Ok(report)
}
