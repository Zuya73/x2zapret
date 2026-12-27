use super::{Context, ResultOf};

#[cfg(not(windows))]
pub fn get(
    _ctx: &Context,
    _metadata: bool,
    _path: &str,
    _limit: u64,
    _receive: impl FnMut(&[u8]) -> ResultOf<()>,
) -> ResultOf<()> {
    Err("Для загрузки требуется Windows 10 или 11.".into())
}

#[cfg(windows)]
pub fn get(
    ctx: &Context,
    metadata: bool,
    path: &str,
    limit: u64,
    mut receive: impl FnMut(&[u8]) -> ResultOf<()>,
) -> ResultOf<()> {
    use std::{
        ffi::c_void,
        ptr::{null, null_mut},
        time::{Duration, Instant},
    };
    use windows_sys::Win32::Networking::WinHttp::*;

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: handles are uniquely owned and dropped in reverse acquisition order.
            unsafe {
                WinHttpCloseHandle(self.0);
            }
        }
    }
    fn error() -> String {
        format!(
            "Сбой WinHTTP при загрузке с GitHub: {}",
            std::io::Error::last_os_error()
        )
    }
    fn checked(handle: *mut c_void) -> ResultOf<Handle> {
        if handle.is_null() {
            Err(error())
        } else {
            Ok(Handle(handle))
        }
    }
    fn ok(result: i32) -> ResultOf<()> {
        if result == 0 { Err(error()) } else { Ok(()) }
    }
    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }
    let agent = wide(concat!("x2zapret-rust/", env!("CARGO_PKG_VERSION")));
    let host = wide(if metadata {
        "api.github.com"
    } else {
        "github.com"
    });
    let accept = wide(if metadata {
        "application/vnd.github+json"
    } else {
        "application/octet-stream"
    });
    let types = [accept.as_ptr(), null()];
    let path = wide(path);
    let began = Instant::now();
    let deadline = Duration::from_secs(if metadata { 30 } else { 600 });
    // SAFETY: synchronous calls only. All input strings are NUL-terminated and outlive their handles.
    // The status output is exactly one DWORD. The data buffer length matches WinHttpReadData's limit.
    unsafe {
        let session = checked(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        ok(WinHttpSetTimeouts(session.0, 5000, 10000, 10000, 15000))?;
        let connection = checked(WinHttpConnect(session.0, host.as_ptr(), 443, 0))?;
        let req = checked(WinHttpOpenRequest(
            connection.0,
            null(),
            path.as_ptr(),
            null(),
            null(),
            types.as_ptr(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let policy = if metadata {
            WINHTTP_OPTION_REDIRECT_POLICY_NEVER
        } else {
            WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP
        };
        ok(WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&raw const policy).cast(),
            4,
        ))?;
        super::cancelled(ctx)?;
        ok(WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0))?;
        ok(WinHttpReceiveResponse(req.0, null_mut()))?;
        let mut code = 0_u32;
        let mut len = 4;
        ok(WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut code).cast(),
            &mut len,
            null_mut(),
        ))?;
        if code != 200 {
            return Err(format!(
                "GitHub вернул HTTP {code}. Повторите попытку позже."
            ));
        }
        let mut buf = vec![0u8; 65536];
        let mut total = 0u64;
        loop {
            super::cancelled(ctx)?;
            if began.elapsed() > deadline {
                return Err("Истекло время загрузки.".into());
            }
            let mut count = 0_u32;
            ok(WinHttpReadData(
                req.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut count,
            ))?;
            if count == 0 {
                break;
            }
            total += count as u64;
            if total > limit {
                return Err("Размер ответа GitHub превышает допустимый.".into());
            }
            receive(&buf[..count as usize])?;
        }
    }
    super::cancelled(ctx)
}
