//! One HTTPS GET with WinHTTP.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::Networking::WinHttp::*;
use windows::core::{PCWSTR, w};

const LIMIT: usize = 1024 * 1024;

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then_some(Self(raw))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is non-null, owned by this value and closed once.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The body of a 200 reply, or `None`. No cookies, credentials or redirects; the certificate check
/// is WinHTTP's default and is left alone.
pub fn get(host: &str, path: &str) -> Option<String> {
    let (host, path) = (wide(host), wide(path));
    let deadline = Instant::now() + Duration::from_secs(30);
    // SAFETY: all strings are NUL terminated and outlive the calls, buffers are passed with their
    // own length, and the handles close in reverse order when they drop.
    unsafe {
        let session = Handle::new(WinHttpOpen(w!("Monet"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 5_000, 5_000, 5_000, 10_000).ok()?;
        let connection = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let option = |id: u32, value: u32| WinHttpSetOption(Some(request.0), id, Some(&value.to_ne_bytes())).ok();
        option(WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER)?;
        // Without the last flag Windows keeps the connection open for minutes after every fetch.
        option(WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_KEEP_ALIVE)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;

        let mut status = 0u32;
        let mut length = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut length,
            std::ptr::null_mut(),
        )
        .ok()?;
        if status != 200 {
            return None;
        }

        let mut body = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read).ok()?;
            if read == 0 {
                return String::from_utf8(body).ok();
            }
            body.extend_from_slice(chunk.get(..read as usize)?);
            if body.len() > LIMIT || Instant::now() > deadline {
                return None;
            }
        }
    }
}
