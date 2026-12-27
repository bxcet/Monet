//! Signing in with OAuth 2.0 in the browser of the user, with PKCE and an answer to this computer (RFC 8252). Monet never sees a
//! password. What lasts is kept in the Credential Manager of Windows, and the short-lived key only in memory.

use std::{
    io::{Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::FILETIME,
        Security::{Credentials::*, Cryptography::*},
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

use monet_weather::http::{Request, escape, send};

use crate::{Error, Result, Service, read, text};

/// The user enters this address at the service, so it is always the same.
pub const PORT: u16 = 43217;
pub const REDIRECT: &str = "http://127.0.0.1:43217/callback";

struct Place {
    authorize: &'static str,
    host: &'static str,
    path: &'static str,
    scope: &'static str,
    /// Google gives a key that lasts only when it is asked for one.
    extra: &'static str,
}

fn place(service: Service) -> Place {
    match service {
        Service::Spotify => Place {
            authorize: "https://accounts.spotify.com/authorize",
            host: "accounts.spotify.com",
            path: "/api/token",
            scope: "playlist-read-private playlist-read-collaborative playlist-modify-private playlist-modify-public \
                    user-library-read user-library-modify user-read-playback-state user-modify-playback-state \
                    user-read-recently-played user-top-read",
            extra: "",
        },
        Service::YouTube => Place {
            authorize: "https://accounts.google.com/o/oauth2/v2/auth",
            host: "oauth2.googleapis.com",
            path: "/token",
            scope: "https://www.googleapis.com/auth/youtube",
            extra: "&access_type=offline&prompt=consent",
        },
    }
}

/// What lasts of a sign-in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub client: String,
    /// Google gives one to programs on a computer too, and says itself that it is no secret there.
    pub secret: String,
    pub refresh: String,
}

/// An account that is signed in. It can be used from several threads at once.
pub struct Account {
    pub service: Service,
    keys: Mutex<Keys>,
}

struct Keys {
    kept: Kept,
    access: String,
    until: Option<Instant>,
}

impl Account {
    /// From the last sign-in, if there was one.
    pub fn load(service: Service) -> Option<Self> {
        let kept = load(service)?;
        (!kept.refresh.is_empty()).then(|| Self::new(service, kept))
    }

    fn new(service: Service, kept: Kept) -> Self {
        Self { service, keys: Mutex::new(Keys { kept, access: String::new(), until: None }) }
    }

    fn keys(&self) -> MutexGuard<'_, Keys> {
        self.keys.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A key for the next call. The lock stays while a new one is fetched, since a key for that may work only once.
    pub fn key(&self) -> Result<String> {
        let mut keys = self.keys();
        if keys.until.is_none_or(|t| t <= Instant::now()) {
            let (refresh, client) = (keys.kept.refresh.clone(), keys.kept.client.clone());
            keys.exchange(self.service, &[("grant_type", "refresh_token"), ("refresh_token", &refresh), ("client_id", &client)])?;
        }
        Ok(keys.access.clone())
    }

    /// The service has refused this key before its time.
    pub fn forget_key(&self, refused: &str) {
        let mut keys = self.keys();
        if keys.access == refused {
            keys.until = None;
        }
    }
}

impl Keys {
    fn exchange(&mut self, service: Service, form: &[(&str, &str)]) -> Result<()> {
        let place = place(service);
        let mut body: Vec<String> = form.iter().map(|(k, v)| format!("{k}={}", escape(v))).collect();
        if !self.kept.secret.is_empty() {
            body.push(format!("client_secret={}", escape(&self.kept.secret)));
        }
        let headers = [("Content-Type", "application/x-www-form-urlencoded")];
        let reply =
            send(&Request { method: "POST", host: place.host, path: place.path, headers: &headers, body: body.join("&").as_bytes() });
        if let Some(reply) = &reply
            && matches!(reply.status, 400 | 401)
        {
            let value: serde_json::Value = serde_json::from_slice(&reply.body).unwrap_or_default();
            if value["error"] == "invalid_grant" {
                // The user has taken the permission back, or it is too old.
                self.kept.refresh.clear();
                save(service, &self.kept);
                return Err(Error::SignedOut);
            }
            let why = text(&value["error_description"]);
            return Err(Error::Refused(if why.is_empty() { "The service does not accept the client ID.".into() } else { why }));
        }
        let value = read(reply)?;
        self.access = text(&value["access_token"]);
        if self.access.is_empty() {
            return Err(Error::Refused("The service gave no key.".into()));
        }
        let seconds = value["expires_in"].as_u64().unwrap_or(3600);
        self.until = Some(Instant::now() + Duration::from_secs(seconds.saturating_sub(60)));
        // Some services give a new one each time, and the old one ends with that.
        if let Some(new) = value["refresh_token"].as_str() {
            self.kept.refresh = new.to_owned();
            save(service, &self.kept);
        }
        Ok(())
    }
}

/// Signs in. `open` shows an address in the browser, and `stop` says when the user has given up.
pub fn sign_in(service: Service, client: &str, secret: &str, open: impl FnOnce(&str), stop: impl Fn() -> bool) -> Result<Account> {
    let refuse = |why: &str| Error::Refused(why.to_owned());
    let place = place(service);
    // First, so that the answer cannot come before somebody listens. Only this computer can reach it.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, PORT)).map_err(|_| refuse("Port 43217 is in use by another program."))?;
    listener.set_nonblocking(true).map_err(|_| Error::Offline)?;
    let (verifier, state) = (random(), random());
    let challenge = base64(&sha256(verifier.as_bytes()));
    open(&format!(
        "{}?client_id={}&response_type=code&redirect_uri={}&code_challenge_method=S256&code_challenge={challenge}&state={state}&scope={}{}",
        place.authorize,
        escape(client),
        escape(REDIRECT),
        escape(place.scope),
        place.extra,
    ));
    let end = Instant::now() + Duration::from_secs(300);
    let code = loop {
        if stop() || Instant::now() > end {
            return Err(refuse("The sign-in was not finished."));
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(answer) = answer(stream, &state) {
                    break answer.map_err(|why| refuse(if why == "access_denied" { "The sign-in was refused." } else { &why }))?;
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    let kept = Kept { client: client.into(), secret: secret.into(), refresh: String::new() };
    let account = Account::new(service, kept);
    let mut keys = account.keys();
    keys.exchange(
        service,
        &[
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", REDIRECT),
            ("client_id", client),
            ("code_verifier", &verifier),
        ],
    )?;
    if keys.kept.refresh.is_empty() {
        return Err(refuse("The service gave no permission that lasts."));
    }
    drop(keys);
    Ok(account)
}

/// Reads one request of the browser. `None` when it is not the answer that is waited for.
fn answer(mut stream: TcpStream, state: &str) -> Option<std::result::Result<String, String>> {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buffer = vec![0; 8192];
    let mut length = 0;
    while length < buffer.len() && !buffer[..length].windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buffer[length..]) {
            Ok(n) if n > 0 => length += n,
            _ => break,
        }
    }
    let request = String::from_utf8_lossy(&buffer[..length]).into_owned();
    let result = parse_answer(&request, state);
    let words = match &result {
        Some(Ok(_)) => "Monet Music is signed in. You can close this page.",
        Some(Err(_)) => "The sign-in did not work. You can close this page.",
        None => "There is nothing here.",
    };
    let page = format!(
        "<!doctype html><meta charset=utf-8><title>Monet Music</title><style>:root{{color-scheme:light dark}}body{{font:18px system-ui;\
         display:grid;place-items:center;height:90vh}}</style><p>{words}"
    );
    let status = if result.is_some() { "200 OK" } else { "404 Not Found" };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    result
}

fn parse_answer(request: &str, state: &str) -> Option<std::result::Result<String, String>> {
    let query = request.lines().next()?.strip_prefix("GET /callback?")?.split(' ').next()?;
    let value = |name: &str| query.split('&').find_map(|p| p.strip_prefix(name)?.strip_prefix('=')).map(unescape);
    // Somebody else could send an answer of their own.
    if value("state")? != state {
        return None;
    }
    match value("code") {
        Some(code) => Some(Ok(code)),
        None => Some(Err(value("error").unwrap_or_default())),
    }
}

fn unescape(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%').then(|| text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(code.unwrap_or(if bytes[i] == b'+' { b' ' } else { bytes[i] }));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn random() -> String {
    let mut bytes = [0u8; 48];
    // SAFETY: plain call; the buffer has its own length.
    let status = unsafe { BCryptGenRandom(None, &mut bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    // Never goes on with something that can be guessed.
    assert!(status.is_ok(), "Windows gives no random numbers");
    base64(&bytes)
}

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut hash = [0u8; 32];
    // SAFETY: the handle is a constant of Windows, and the output has the length of this hash.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut hash) };
    assert!(status.is_ok(), "Windows cannot hash");
    hash
}

/// As it is used in addresses, without padding.
fn base64(data: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for part in data.chunks(3) {
        let n = u32::from(part[0]) << 16 | u32::from(*part.get(1).unwrap_or(&0)) << 8 | u32::from(*part.get(2).unwrap_or(&0));
        for i in 0..=part.len() {
            out.push(char::from(LETTERS[(n >> (18 - 6 * i)) as usize & 63]));
        }
    }
    out
}

// ---- the Credential Manager ----------------------------------------------------------------------

fn target(service: Service) -> HSTRING {
    // Tests must not touch the sign-in of the user.
    let test = if std::env::var_os("MONET_HOME").is_some() || cfg!(test) { " (test)" } else { "" };
    HSTRING::from(format!("Monet Music: {}{test}", service.name()))
}

pub fn load(service: Service) -> Option<Kept> {
    let name = target(service);
    // SAFETY: what Windows returns is copied and freed.
    unsafe {
        let mut found = std::ptr::null_mut();
        CredReadW(&name, CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let c = &*found;
        let kept = serde_json::from_slice(std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize)).ok();
        CredFree(found.cast());
        kept
    }
}

/// Windows encrypts it for this user.
pub fn save(service: Service, kept: &Kept) -> bool {
    let (name, user) = (target(service), HSTRING::from(&kept.client));
    let Ok(mut blob) = serde_json::to_vec(kept) else { return false };
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_ptr().cast_mut()),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        UserName: PWSTR(user.as_ptr().cast_mut()),
        ..Default::default()
    };
    // SAFETY: the strings and the blob outlive the call, which changes none of them.
    unsafe { CredWriteW(&credential, 0) }.is_ok()
}

/// Signs out on this computer. The key becomes invalid at Google; Spotify offers this only on its website.
pub fn sign_out(service: Service) {
    if let Some(mut kept) = load(service) {
        if service == Service::YouTube && !kept.refresh.is_empty() {
            let body = format!("token={}", escape(&kept.refresh));
            let headers = [("Content-Type", "application/x-www-form-urlencoded")];
            send(&Request { method: "POST", host: "oauth2.googleapis.com", path: "/revoke", headers: &headers, body: body.as_bytes() });
        }
        kept.refresh.clear();
        save(service, &kept);
    }
}

/// Removes everything about a service, also its client ID.
pub fn forget(service: Service) {
    // SAFETY: the string outlives the call.
    let _ = unsafe { CredDeleteW(PCWSTR(target(service).as_ptr()), CRED_TYPE_GENERIC, None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_of_the_standard() {
        // The example in RFC 7636, appendix B.
        assert_eq!(base64(&sha256(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk")), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!((base64(b"a"), base64(b"ab")), ("YQ".into(), "YWI".into()));
        assert!(random() != random() && random().len() == 64);
    }

    #[test]
    fn only_the_answer_with_the_right_state_counts() {
        let get = |q: &str| parse_answer(&format!("GET /callback?{q} HTTP/1.1\r\nHost: x\r\n\r\n"), "s1");
        assert_eq!(get("code=4%2F0A&state=s1"), Some(Ok("4/0A".into())));
        assert_eq!(get("state=s1&error=access_denied"), Some(Err("access_denied".into())));
        assert_eq!((get("code=a&state=s2"), get("code=a"), parse_answer("GET /favicon.ico HTTP/1.1", "s1")), (None, None, None));
        assert_eq!(unescape("a%2"), "a%2");
    }

    #[test]
    fn the_browser_can_answer() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let at = listener.local_addr().unwrap();
        let browser = std::thread::spawn(move || {
            let mut s = TcpStream::connect(at).unwrap();
            // In two parts, as it can happen.
            s.write_all(b"GET /callback?code=abc&sta").unwrap();
            std::thread::sleep(Duration::from_millis(50));
            s.write_all(b"te=xyz HTTP/1.1\r\n\r\n").unwrap();
            let mut page = String::new();
            s.read_to_string(&mut page).unwrap();
            page
        });
        assert_eq!(answer(listener.accept().unwrap().0, "xyz"), Some(Ok("abc".into())));
        let page = browser.join().unwrap();
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("signed in"));
    }

    #[test]
    fn windows_keeps_and_forgets_it() {
        let kept = Kept { client: "id".into(), secret: "s".into(), refresh: "ü-long".into() };
        assert!(save(Service::Spotify, &kept));
        assert_eq!(load(Service::Spotify), Some(kept));
        forget(Service::Spotify);
        assert_eq!(load(Service::Spotify), None);
    }
}
