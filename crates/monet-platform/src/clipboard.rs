//! Clipboard history: what was copied while the service ran. Kept in memory only.
//!
//! Copies that a program marks as private are never read, and neither are those of excluded programs. The service
//! does not look at what was on the clipboard before it started.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, mpsc},
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{HGLOBAL, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            DataExchange::*,
            LibraryLoader::GetModuleHandleW,
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{CF_DIB, CF_HDROP, CF_UNICODETEXT},
        },
        UI::{
            Shell::{DragQueryFileW, HDROP},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

use crate::{
    Image, Wake, image,
    windows_list::{process_info, process_of},
};

/// Longer texts and larger pictures are not kept.
const TEXT_LIMIT: usize = 2 << 20;
const RICH_LIMIT: usize = 1 << 20;
const PICTURE_LIMIT: usize = 128 << 20;
/// All entries together. The oldest go first.
const TOTAL_LIMIT: usize = 48 << 20;
const PREVIEW: u32 = 480;
const MOST_FILES: u32 = 10_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    /// `html` and `rtf` are the formats of Windows as they came, for pasting with the original look.
    Text {
        text: Arc<str>,
        html: Option<Arc<[u8]>>,
        rtf: Option<Arc<[u8]>>,
    },
    Picture {
        png: Arc<[u8]>,
        width: u32,
        height: u32,
        preview: Arc<Image>,
    },
    Files(Arc<[PathBuf]>),
}

impl Content {
    fn bytes(&self) -> usize {
        match self {
            Content::Text { text, html, rtf } => text.len() + html.as_ref().map_or(0, |h| h.len()) + rtf.as_ref().map_or(0, |r| r.len()),
            Content::Picture { png, preview, .. } => png.len() + preview.bgra.len(),
            Content::Files(files) => files.iter().map(|f| f.as_os_str().len() * 2).sum(),
        }
    }

    /// The same thing copied again, no matter in which formats.
    fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Content::Text { text: a, .. }, Content::Text { text: b, .. }) => a == b,
            (Content::Picture { preview: a, .. }, Content::Picture { preview: b, .. }) => a == b,
            (Content::Files(a), Content::Files(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub content: Content,
    /// The program that copied it, when Windows knows.
    pub app: Option<PathBuf>,
    /// UTC in seconds.
    pub at: i64,
    pub pinned: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// Entries kept apart from pinned ones.
    pub size: usize,
    /// 0 keeps them until Monet quits.
    pub keep_hours: u32,
    pub paused: bool,
    /// File names such as `keepass.exe`.
    pub excluded: Vec<String>,
    /// Leave out texts that look like card numbers, private keys or access tokens.
    pub skip_secrets: bool,
}

struct State {
    entries: Arc<Vec<Entry>>,
    rules: Rules,
    next: u64,
}

impl State {
    /// `own` marks a copy that Monet made from the history itself.
    fn add(&mut self, content: Content, app: Option<PathBuf>, own: bool, now: i64) {
        let list = Arc::make_mut(&mut self.entries);
        let known = list.iter().position(|e| e.content.same(&content)).map(|i| list.remove(i));
        let new = match known {
            // Copying as plain text must not take the look away from the entry, nor its origin.
            Some(e) if own => Entry { at: now, ..e },
            Some(e) => Entry { content, app, at: now, ..e },
            None => Entry { id: self.next, content, app, at: now, pinned: false },
        };
        self.next += 1;
        list.insert(0, new);
        self.trim(now);
    }

    /// Applies age, number and size. Pinned entries stay, whatever their age and number.
    fn trim(&mut self, now: i64) {
        let (size, keep) = (self.rules.size, i64::from(self.rules.keep_hours) * 3600);
        let (mut count, mut bytes) = (0, 0);
        let mut stays = |e: &Entry| {
            bytes += e.content.bytes();
            count += usize::from(!e.pinned);
            e.pinned || (count <= size && bytes <= TOTAL_LIMIT && (keep == 0 || now - e.at < keep))
        };
        let kept: Vec<Entry> = self.entries.iter().filter(|e| stays(e)).cloned().collect();
        if kept.len() != self.entries.len() {
            self.entries = Arc::new(kept);
        }
    }

    /// Seconds until the next entry is too old.
    fn next_expiry(&self, now: i64) -> Option<i64> {
        let keep = i64::from(self.rules.keep_hours) * 3600;
        let oldest = self.entries.iter().filter(|e| !e.pinned).map(|e| e.at).min()?;
        (keep > 0).then(|| (oldest + keep - now).max(0))
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

struct Shared {
    state: Mutex<State>,
    wake: Wake,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct ClipboardService {
    shared: Arc<Shared>,
    window: isize,
}

impl ClipboardService {
    pub fn start(rules: Rules, wake: Wake) -> Self {
        let shared = Arc::new(Shared { state: Mutex::new(State { entries: Arc::default(), rules, next: 1 }), wake });
        let (tx, rx) = mpsc::channel();
        let own = shared.clone();
        std::thread::spawn(move || run(&own, &tx));
        // The window exists after a moment. Without it nothing is recorded.
        Self { shared, window: rx.recv().unwrap_or(0) }
    }

    /// The newest first.
    pub fn entries(&self) -> Arc<Vec<Entry>> {
        self.shared.state().entries.clone()
    }

    pub fn set_rules(&self, rules: Rules) {
        let mut state = self.shared.state();
        if state.rules != rules {
            state.rules = rules;
            state.trim(unix_now());
            drop(state);
            self.post(WM_RULES);
        }
    }

    pub fn remove(&self, id: u64) {
        Arc::make_mut(&mut self.shared.state().entries).retain(|e| e.id != id);
        self.post(WM_RULES);
    }

    pub fn set_pinned(&self, id: u64, pinned: bool) {
        Arc::make_mut(&mut self.shared.state().entries).iter_mut().filter(|e| e.id == id).for_each(|e| e.pinned = pinned);
        self.post(WM_RULES);
    }

    /// Forgets everything that is not pinned.
    pub fn clear(&self) {
        Arc::make_mut(&mut self.shared.state().entries).retain(|e| e.pinned);
        self.post(WM_RULES);
    }

    fn post(&self, message: u32) {
        if self.window != 0 {
            // SAFETY: posting to a window that is gone fails harmlessly.
            let _ = unsafe { PostMessageW(Some(HWND(self.window as _)), message, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Drop for ClipboardService {
    fn drop(&mut self) {
        // Not joined: the thread may be waiting for a program that does not answer.
        self.post(WM_CLOSE);
    }
}

/// Rules or entries were changed from outside: the time of the next expiry can be another one.
const WM_RULES: u32 = WM_APP;

fn run(shared: &Shared, ready: &mpsc::Sender<isize>) {
    // SAFETY: a message window of this thread; the loop ends when it is closed.
    unsafe {
        let instance = GetModuleHandleW(None).map(Into::into).ok();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.unwrap_or_default(),
            lpszClassName: w!("MonetClipboard"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let made = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            PCWSTR::null(),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            instance,
            None,
        );
        let Ok(window) = made else { return };
        if AddClipboardFormatListener(window).is_err() {
            return;
        }
        let _ = ready.send(window.0 as isize);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let changed = match msg.message {
                WM_CLIPBOARDUPDATE => record(window, shared),
                WM_TIMER => {
                    let mut state = shared.state();
                    let before = state.entries.len();
                    state.trim(unix_now());
                    state.entries.len() != before
                }
                WM_RULES => true,
                _ => {
                    DispatchMessageW(&msg);
                    continue;
                }
            };
            let next = shared.state().next_expiry(unix_now());
            let _ = KillTimer(Some(window), 1);
            if let Some(seconds) = next {
                SetTimer(Some(window), 1, (seconds.clamp(1, 86_400) * 1000) as u32, None);
            }
            if changed {
                (shared.wake)();
            }
        }
    }
}

extern "system" fn window_proc(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: default handling; destroying the window ends the loop of its thread.
    unsafe {
        if msg == WM_DESTROY {
            PostQuitMessage(0);
        }
        DefWindowProcW(window, msg, wparam, lparam)
    }
}

/// Reads the clipboard into the history. Returns whether something was added.
fn record(window: HWND, shared: &Shared) -> bool {
    let rules = shared.state().rules.clone();
    if rules.paused {
        return false;
    }
    let Some((raw, app)) = read(window, &rules) else { return false };
    let content = match raw {
        Raw::Text(text, html, rtf) => {
            if text.trim().is_empty() || (rules.skip_secrets && looks_secret(&text)) {
                return false;
            }
            Content::Text { text: text.into(), html: html.map(Into::into), rtf: rtf.map(Into::into) }
        }
        Raw::Files(files) => Content::Files(files.into()),
        Raw::Picture(bytes, is_png) => {
            let Some(content) = picture(bytes, is_png) else { return false };
            content
        }
    };
    // One that is larger than everything together would push out all the others and then not fit either.
    if content.bytes() > TOTAL_LIMIT {
        return false;
    }
    let own = app.is_some() && app == std::env::current_exe().ok();
    let mut state = shared.state();
    // Private mode may have been switched on while the clipboard was read.
    if state.rules.paused {
        return false;
    }
    state.add(content, app, own, unix_now());
    true
}

fn picture(bytes: Vec<u8>, is_png: bool) -> Option<Content> {
    let bytes = if is_png { bytes } else { bitmap_file(&bytes)? };
    let (width, height) = image::size(&bytes)?;
    let preview = Arc::new(image::load_memory(&bytes, PREVIEW)?);
    let png = if is_png { bytes } else { image::to_png(&bytes)? };
    Some(Content::Picture { png: png.into(), width, height, preview })
}

/// Puts the header of a `.bmp` file in front of a `CF_DIB` block.
fn bitmap_file(dib: &[u8]) -> Option<Vec<u8>> {
    let u32_at = |i: usize| Some(u32::from_le_bytes(dib.get(i..i + 4)?.try_into().ok()?));
    let header = u32_at(0)?;
    let bits = u16::from_le_bytes(dib.get(14..16)?.try_into().ok()?);
    let (compression, used) = (u32_at(16)?, u32_at(32)?);
    let palette = if used == 0 && bits <= 8 { 1 << bits } else { used };
    // Colour masks follow the oldest header and are part of the newer ones.
    let masks = if header == 40 && compression == 3 { 12 } else { 0 };
    let start = palette.checked_mul(4)?.checked_add(header)?.checked_add(masks + 14)?;
    let total = u32::try_from(dib.len()).ok()?.checked_add(14)?;
    if start > total {
        return None;
    }
    let mut file = Vec::with_capacity(total as usize);
    file.extend_from_slice(b"BM");
    file.extend_from_slice(&total.to_le_bytes());
    file.extend_from_slice(&[0; 4]);
    file.extend_from_slice(&start.to_le_bytes());
    file.extend_from_slice(dib);
    Some(file)
}

fn is_excluded(app: &Path, excluded: &[String]) -> bool {
    let name = app.file_name().unwrap_or_default().to_string_lossy();
    excluded.iter().any(|e| e.trim().eq_ignore_ascii_case(&name))
}

/// Only what can be told with certainty. Passwords look like any other word; password managers mark them.
fn looks_secret(text: &str) -> bool {
    let word = text.trim();
    if word.contains("-----BEGIN") && word.contains("PRIVATE KEY") {
        return true;
    }
    const TOKENS: [&str; 12] =
        ["sk-", "sk_live_", "rk_live_", "ghp_", "gho_", "ghs_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "AKIA", "AIza"];
    if word.len() >= 20 && !word.contains(char::is_whitespace) && TOKENS.iter().any(|t| word.starts_with(t)) {
        return true;
    }
    let digits: Vec<u32> = word.chars().filter_map(|c| c.to_digit(10)).collect();
    (13..=19).contains(&digits.len()) && word.chars().all(|c| c.is_ascii_digit() || c == ' ' || c == '-') && luhn(&digits)
}

/// The check digit of card numbers.
fn luhn(digits: &[u32]) -> bool {
    let double = |d: u32| if d > 4 { d * 2 - 9 } else { d * 2 };
    let sum: u32 = digits.iter().rev().enumerate().map(|(i, d)| if i % 2 == 1 { double(*d) } else { *d }).sum();
    sum.is_multiple_of(10) && digits.iter().collect::<HashSet<_>>().len() > 1
}

enum Raw {
    Text(String, Option<Vec<u8>>, Option<Vec<u8>>),
    Files(Vec<PathBuf>),
    /// Bytes, and whether they are a PNG file rather than a `CF_DIB` block.
    Picture(Vec<u8>, bool),
}

struct Open;

impl Open {
    /// Another program may be using the clipboard right after a copy.
    fn new(window: HWND) -> Option<Self> {
        for pause in [0, 10, 30, 80, 200] {
            std::thread::sleep(Duration::from_millis(pause));
            // SAFETY: paired with `CloseClipboard` in `Drop`.
            if unsafe { OpenClipboard(Some(window)) }.is_ok() {
                return Some(Self);
            }
        }
        None
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this value exists only while the clipboard is open.
        let _ = unsafe { CloseClipboard() };
    }
}

pub(crate) fn format(name: PCWSTR) -> u32 {
    // SAFETY: a null-terminated constant.
    unsafe { RegisterClipboardFormatW(name) }
}

fn has(format: u32) -> bool {
    // SAFETY: plain query.
    unsafe { IsClipboardFormatAvailable(format) }.is_ok()
}

/// Copies a block out of the open clipboard.
fn block(format: u32, limit: usize) -> Option<Vec<u8>> {
    if !has(format) {
        return None;
    }
    // SAFETY: the clipboard owns the memory, which stays valid while it is open. The size bounds the read.
    unsafe {
        let handle = HGLOBAL(GetClipboardData(format).ok()?.0);
        let size = GlobalSize(handle);
        if size == 0 || size > limit {
            return None;
        }
        let data = GlobalLock(handle) as *const u8;
        if data.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(data, size).to_vec();
        let _ = GlobalUnlock(handle);
        Some(bytes)
    }
}

/// The content and the program that copied it. Both are read while nobody else can change the clipboard.
fn read(window: HWND, rules: &Rules) -> Option<(Raw, Option<PathBuf>)> {
    // Password managers and private windows set these. Asking for the names does not touch the content.
    let private = [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("Clipboard Viewer Ignore")];
    if private.iter().any(|n| has(format(*n))) {
        return None;
    }
    let _open = Open::new(window)?;
    if private.iter().any(|n| has(format(*n)))
        || block(format(w!("CanIncludeInClipboardHistory")), 4096).is_some_and(|b| b.iter().take(4).all(|b| *b == 0))
    {
        return None;
    }
    // Some programs copy without naming a window. The one in front is the best guess then.
    // SAFETY: plain queries.
    let owner = unsafe { GetClipboardOwner().ok().or_else(|| Some(GetForegroundWindow())) };
    let app = owner.and_then(|w| process_info(process_of(w))).map(|i| i.0);
    if app.as_deref().is_some_and(|a| is_excluded(a, &rules.excluded)) {
        return None;
    }
    Some((content()?, app))
}

/// Reads the open clipboard.
fn content() -> Option<Raw> {
    if has(u32::from(CF_HDROP.0)) {
        let files = files()?;
        return (!files.is_empty()).then_some(Raw::Files(files));
    }
    if let Some(bytes) = block(u32::from(CF_UNICODETEXT.0), TEXT_LIMIT) {
        let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|u| *u != 0).collect();
        let rich = |name| block(format(name), RICH_LIMIT);
        return Some(Raw::Text(String::from_utf16_lossy(&units), rich(w!("HTML Format")), rich(w!("Rich Text Format"))));
    }
    if let Some(png) = block(format(w!("PNG")), PICTURE_LIMIT) {
        return Some(Raw::Picture(png, true));
    }
    block(u32::from(CF_DIB.0), PICTURE_LIMIT).map(|dib| Raw::Picture(dib, false))
}

/// The file list of the open clipboard.
fn files() -> Option<Vec<PathBuf>> {
    // SAFETY: the clipboard owns the list, which stays valid while it is open.
    unsafe { Some(dropped_files(HDROP(GetClipboardData(u32::from(CF_HDROP.0)).ok()?.0))) }
}

/// # Safety
/// `list` must be a valid file list.
pub(crate) unsafe fn dropped_files(list: HDROP) -> Vec<PathBuf> {
    // SAFETY: the function fills at most the buffer that it gets.
    unsafe {
        let count = DragQueryFileW(list, u32::MAX, None);
        // A part of the files would be worse than none, because nobody would notice.
        if count > MOST_FILES {
            return vec![];
        }
        let name = |i| {
            let mut buffer = vec![0u16; DragQueryFileW(list, i, None) as usize + 1];
            let len = DragQueryFileW(list, i, Some(&mut buffer)) as usize;
            PathBuf::from(<std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&buffer[..len]))
        };
        (0..count).map(name).filter(|p| !p.as_os_str().is_empty()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(t: &str) -> Content {
        Content::Text { text: t.into(), html: None, rtf: None }
    }

    fn state(size: usize, keep_hours: u32) -> State {
        let rules = Rules { size, keep_hours, paused: false, excluded: vec![], skip_secrets: true };
        State { entries: Arc::default(), rules, next: 1 }
    }

    fn texts(s: &State) -> Vec<String> {
        let name = |e: &Entry| if let Content::Text { text, .. } = &e.content { text.to_string() } else { String::new() };
        s.entries.iter().map(name).collect()
    }

    #[test]
    fn the_newest_is_first_and_a_repeat_moves_up() {
        let mut s = state(3, 0);
        for (i, t) in ["a", "b", "c"].iter().enumerate() {
            s.add(text(t), None, false, i as i64);
        }
        let id = s.entries[2].id;
        Arc::make_mut(&mut s.entries)[2].pinned = true;
        s.add(text("a"), None, false, 9);
        assert_eq!(texts(&s), ["a", "c", "b"]);
        assert!(s.entries[0].pinned && s.entries[0].id == id && s.entries[0].at == 9);
        let rich = Content::Text { text: "b".into(), html: Some([1].into()), rtf: None };
        s.add(rich.clone(), Some("word.exe".into()), false, 9);
        s.add(text("b"), Some("monet.exe".into()), true, 9);
        assert_eq!((&s.entries[0].content, s.entries[0].app.as_deref()), (&rich, Some(Path::new("word.exe"))));
        assert_eq!(texts(&s), ["b", "a", "c"]);
        // The pinned one does not take a place of the others.
        s.add(text("d"), None, false, 10);
        s.add(text("e"), None, false, 11);
        assert_eq!(texts(&s), ["e", "d", "b", "a"]);
    }

    #[test]
    fn old_and_heavy_entries_go_and_pinned_ones_stay() {
        let mut s = state(9, 1);
        s.add(text("old"), None, false, 0);
        s.add(text("kept"), None, false, 0);
        Arc::make_mut(&mut s.entries)[0].pinned = true;
        s.add(text("new"), None, false, 3000);
        assert_eq!(s.next_expiry(3000), Some(600));
        s.trim(3600);
        assert_eq!(texts(&s), ["new", "kept"]);
        s.rules.keep_hours = 0;
        assert_eq!(s.next_expiry(3000), None);
        let big = Content::Picture {
            png: vec![0; TOTAL_LIMIT].into(),
            width: 1,
            height: 1,
            preview: Arc::new(Image { width: 0, height: 0, bgra: vec![] }),
        };
        s.add(big, None, false, 3700);
        assert_eq!(s.entries.len(), 2, "only the picture and the pinned text fit");
    }

    #[test]
    fn secrets_are_recognised_and_ordinary_text_is_not() {
        for t in [
            "4111 1111 1111 1111",
            "5500-0000-0000-0004",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nabc",
            "ghp_abcdefghijklmnopqrstuvwxyz0123",
            " sk-abcdefghijklmnopqrstuv\n",
        ] {
            assert!(looks_secret(t), "{t}");
        }
        for t in [
            "4111 1111 1111 1112",
            "0000 0000 0000 0000",
            "+49 170 1234567",
            "sk-short",
            "ask-me about the long sentence here",
            "2026-12-27",
            "",
        ] {
            assert!(!looks_secret(t), "{t}");
        }
        assert!(is_excluded(Path::new(r"C:\Apps\KeePass.exe"), &["other.exe".into(), " keepass.EXE ".into()]));
        assert!(!is_excluded(Path::new(r"C:\keepass.exe\note.exe"), &["keepass.exe".into()]));
    }

    #[test]
    fn a_bitmap_block_becomes_a_picture() {
        // 2 x 1 pixels of 32 bits, blue and red.
        let mut dib = vec![0u8; 40];
        dib[0] = 40;
        (dib[4], dib[8], dib[12], dib[14]) = (2, 1, 1, 32);
        dib.extend_from_slice(&[255, 0, 0, 0, 0, 0, 255, 0]);
        let Some(Content::Picture { png, width, height, preview }) = picture(dib.clone(), false) else { panic!("not read") };
        assert_eq!((width, height, &png[1..4]), (2, 1, &b"PNG"[..]));
        assert_eq!(preview.bgra, [255, 0, 0, 255, 0, 0, 255, 255]);
        assert_eq!(image::size(&png), Some((2, 1)));
        // Damaged blocks: too short, and a palette larger than the block.
        assert!(bitmap_file(&dib[..20]).is_none());
        dib[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(bitmap_file(&dib).is_none());
        assert!(picture(vec![1, 2, 3], true).is_none());
    }
}
