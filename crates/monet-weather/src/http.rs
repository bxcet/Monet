//! One HTTPS request with WinHTTP. All of Monet's network code goes through here.

use std::ffi::c_void;
use std::time::{Duration, Instant};

use windows::Win32::Networking::WinHttp::*;
use windows::core::{PCWSTR, w};

const LIMIT: usize = 8 * 1024 * 1024;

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

#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub method: &'a str,
    pub host: &'a str,
    pub path: &'a str,
    /// Names and values. Those with a line break are refused.
    pub headers: &'a [(&'a str, &'a str)],
    pub body: &'a [u8],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub status: u32,
    pub body: Vec<u8>,
    /// Where a redirect leads. It is not followed here.
    pub location: Option<String>,
}

/// The body of a 200 reply, or `None`.
pub fn get(host: &str, path: &str) -> Option<String> {
    let reply = send(&Request { method: "GET", host, path, headers: &[], body: &[] })?;
    if reply.status == 200 { String::from_utf8(reply.body).ok() } else { None }
}

/// Any reply of the server, or `None` without one. No cookies, credentials or redirects; the certificate check is WinHTTP's
/// default and is left alone.
pub fn send(r: &Request) -> Option<Reply> {
    if r.headers.iter().any(|h| h.0.contains(['\r', '\n', ':']) || h.1.contains(['\r', '\n'])) {
        return None;
    }
    let (host, path, method) = (wide(r.host), wide(r.path), wide(r.method));
    let headers: Vec<u16> = r.headers.iter().map(|h| format!("{}: {}\r\n", h.0, h.1)).collect::<String>().encode_utf16().collect();
    let deadline = Instant::now() + Duration::from_secs(30);
    // SAFETY: all strings are NUL terminated or passed with their length, and outlive the calls, buffers are passed with their
    // own length, and the handles close in reverse order when they drop.
    unsafe {
        let session = Handle::new(WinHttpOpen(w!("Monet/0.1"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 5_000, 5_000, 5_000, 10_000).ok()?;
        let connection = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), 443, 0))?;
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            PCWSTR(method.as_ptr()),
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
        let body = (!r.body.is_empty()).then_some(r.body.as_ptr().cast());
        let length = u32::try_from(r.body.len()).ok()?;
        WinHttpSendRequest(request.0, (!headers.is_empty()).then_some(&headers[..]), body, length, length, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;

        let mut status = 0u32;
        let mut length = size_of::<u32>() as u32;
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        WinHttpQueryHeaders(request.0, what, PCWSTR::null(), Some((&raw mut status).cast()), &mut length, std::ptr::null_mut()).ok()?;
        let mut words = [0u16; 2048];
        let mut length = size_of_val(&words) as u32;
        let words_at = Some(words.as_mut_ptr().cast());
        // Fails without such a header, and leaves one alone that is too long.
        let location = WinHttpQueryHeaders(request.0, WINHTTP_QUERY_LOCATION, PCWSTR::null(), words_at, &mut length, std::ptr::null_mut())
            .is_ok()
            .then(|| String::from_utf16_lossy(&words[..(length as usize / 2).min(words.len())]));

        let mut body = Vec::new();
        let mut chunk = [0u8; 16 * 1024];
        loop {
            let mut read = 0;
            WinHttpReadData(request.0, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read).ok()?;
            if read == 0 {
                return Some(Reply { status, body, location });
            }
            body.extend_from_slice(chunk.get(..read as usize)?);
            if body.len() > LIMIT || Instant::now() > deadline {
                return None;
            }
        }
    }
}

/// Text as a part of an address or of a form.
pub fn escape(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => char::from(b).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_in_addresses() {
        assert_eq!(escape("a b&ü/=~"), "a%20b%26%C3%BC%2F%3D~");
    }

    #[test]
    fn headers_cannot_be_smuggled_in() {
        let r = Request { method: "GET", host: "localhost", path: "/", headers: &[("A", "b\r\nC: d")], body: &[] };
        assert_eq!(send(&r), None);
    }
}
