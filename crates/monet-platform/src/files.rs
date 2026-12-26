//! Instant file search through the running voidtools "Everything" app, over its documented
//! `WM_COPYDATA` IPC (`everything_ipc.h`, QUERY2W). Without Everything, `available` is false.
// shortcut: no Windows Search index fallback (ISearchQueryHelper + OLE DB is large); add it if
// machines without Everything need file results.

use std::ffi::{OsString, c_void};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, w};

use crate::Wake;

#[derive(Clone, Debug, PartialEq)]
pub struct FileHit {
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
}

#[derive(Clone, Debug, Default)]
pub struct FileResults {
    /// The query these hits belong to.
    pub query: String,
    pub hits: Vec<FileHit>,
    /// A search backend exists.
    pub available: bool,
}

const WM_QUERY: u32 = WM_APP;
const REQUEST_NAME_AND_PATH: u32 = 0x1 | 0x2;
const SORT_DATE_MODIFIED_DESCENDING: u32 = 14;
const ITEM_FOLDER: u32 = 0x1;
const LIST_HEADER: usize = 20;

#[derive(Default)]
struct State {
    /// Sequence number of the newest query; a reply carrying any other is stale.
    seq: u32,
    text: String,
    limit: u32,
    results: Arc<FileResults>,
}

struct Shared {
    state: Mutex<State>,
    wake: Wake,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Publishes unless a newer query has arrived since `seq`.
    fn publish(&self, seq: u32, hits: Vec<FileHit>, available: bool) {
        {
            let mut state = self.lock();
            if state.seq != seq {
                return;
            }
            let query = state.text.clone();
            state.results = Arc::new(FileResults { query, hits, available });
        }
        (self.wake)();
    }
}

pub struct FileSearch {
    shared: Arc<Shared>,
    window: Option<isize>,
    thread: Option<JoinHandle<()>>,
}

impl FileSearch {
    pub fn start(wake: Wake) -> Self {
        let results = Arc::new(FileResults { available: everything().is_some(), ..Default::default() });
        let shared = Arc::new(Shared { state: Mutex::new(State { results, ..Default::default() }), wake });
        let (ready, window) = mpsc::channel();
        let worker = shared.clone();
        let thread = std::thread::Builder::new().name("monet-files".into()).spawn(move || run(&worker, &ready)).ok();
        Self { shared, window: window.recv().ok(), thread }
    }

    /// Never blocks. The newest query wins.
    pub fn query(&self, text: &str, limit: u32) {
        {
            let mut state = self.shared.lock();
            state.seq = state.seq.wrapping_add(1);
            state.text = text.to_owned();
            state.limit = limit;
        }
        if let Some(window) = self.window {
            let _ = unsafe { PostMessageW(Some(hwnd(window)), WM_QUERY, WPARAM(0), LPARAM(0)) };
        }
    }

    pub fn results(&self) -> Arc<FileResults> {
        self.shared.lock().results.clone()
    }
}

impl Drop for FileSearch {
    fn drop(&mut self) {
        // Joining without having posted the close would hang.
        let posted = self.window.is_some_and(|window| unsafe { PostMessageW(Some(hwnd(window)), WM_CLOSE, WPARAM(0), LPARAM(0)) }.is_ok());
        if let Some(thread) = self.thread.take().filter(|_| posted) {
            let _ = thread.join();
        }
    }
}

fn hwnd(raw: isize) -> HWND {
    HWND(raw as *mut c_void)
}

fn run(shared: &Shared, ready: &mpsc::Sender<isize>) {
    unsafe {
        let class = w!("MonetFileSearch");
        let Ok(module) = GetModuleHandleW(None) else {
            return;
        };
        // Fails harmlessly when an earlier instance already registered the class.
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(window_proc), hInstance: module.into(), lpszClassName: class, ..Default::default() });
        let Ok(window) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(module.into()),
            None,
        ) else {
            return;
        };
        SetWindowLongPtrW(window, GWLP_USERDATA, std::ptr::from_ref(shared) as isize);
        let _ = ready.send(window.0 as isize);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // Set right after creation to the `Shared` that `run` borrows for the window's whole life.
    let shared = (GetWindowLongPtrW(window, GWLP_USERDATA) as *const Shared).as_ref();
    match (message, shared) {
        (WM_QUERY, Some(shared)) => send_query(window, shared),
        (WM_COPYDATA, Some(shared)) => {
            if let Some(data) = (lparam.0 as *const COPYDATASTRUCT).as_ref() {
                receive(shared, data);
            }
            return LRESULT(1);
        }
        (WM_DESTROY, _) => PostQuitMessage(0),
        _ => return DefWindowProcW(window, message, wparam, lparam),
    }
    LRESULT(0)
}

unsafe fn send_query(window: HWND, shared: &Shared) {
    let (seq, text, limit) = {
        let mut state = shared.lock();
        // Several posts can queue up behind one slow send; only the newest text is sent.
        (state.seq, state.text.clone(), std::mem::take(&mut state.limit))
    };
    let Some(target) = everything() else {
        return shared.publish(seq, Vec::new(), false);
    };
    if text.trim().is_empty() {
        return shared.publish(seq, Vec::new(), true);
    }
    if limit == 0 {
        // Already sent by an earlier post, or nothing was asked for.
        return;
    }
    let query = encode_query(window.0 as u32, seq, limit, &text);
    let data = COPYDATASTRUCT {
        dwData: 18, // EVERYTHING_IPC_COPYDATA_QUERY2W
        cbData: query.len() as u32,
        lpData: query.as_ptr() as *mut c_void,
    };
    let mut accepted = 0usize;
    let sent = SendMessageTimeoutW(
        target,
        WM_COPYDATA,
        WPARAM(window.0 as usize),
        LPARAM(&raw const data as isize),
        SMTO_ABORTIFHUNG,
        2000,
        Some(&mut accepted),
    );
    if sent.0 == 0 || accepted == 0 {
        shared.publish(seq, Vec::new(), false);
    }
}

unsafe fn receive(shared: &Shared, data: &COPYDATASTRUCT) {
    let seq = data.dwData as u32;
    if data.lpData.is_null() || shared.lock().seq != seq {
        return;
    }
    let bytes = std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize);
    if let Some(hits) = parse_reply(bytes) {
        shared.publish(seq, hits, true);
    }
}

/// The Everything IPC window. 1.5a instances append a suffix to the class name.
fn everything() -> Option<HWND> {
    const CLASS: &str = "EVERYTHING_TASKBAR_NOTIFICATION";
    unsafe extern "system" fn visit(window: HWND, found: LPARAM) -> BOOL {
        let mut name = [0u16; 128];
        let len = GetClassNameW(window, &mut name).max(0) as usize;
        if String::from_utf16_lossy(&name[..len]).starts_with(CLASS) {
            *(found.0 as *mut Option<HWND>) = Some(window);
            return false.into();
        }
        true.into()
    }
    unsafe {
        if let Ok(window) = FindWindowW(w!("EVERYTHING_TASKBAR_NOTIFICATION"), PCWSTR::null()) {
            return Some(window);
        }
        let mut found: Option<HWND> = None;
        // Returns an error when the callback stops it early.
        let _ = EnumWindows(Some(visit), LPARAM(&raw mut found as isize));
        found
    }
}

/// `EVERYTHING_IPC_QUERY2`: seven DWORDs, then the null-terminated search string.
fn encode_query(reply_window: u32, reply_id: u32, limit: u32, text: &str) -> Vec<u8> {
    let header = [
        reply_window,
        reply_id,
        0, // search flags
        0, // offset
        limit,
        REQUEST_NAME_AND_PATH,
        SORT_DATE_MODIFIED_DESCENDING,
    ];
    let mut out: Vec<u8> = header.iter().flat_map(|v| v.to_le_bytes()).collect();
    // An embedded NUL would truncate the search inside Everything.
    out.extend(text.encode_utf16().filter(|&c| c != 0).chain([0]).flat_map(u16::to_le_bytes));
    out
}

fn dword(bytes: &[u8], at: usize) -> Option<u32> {
    let slice = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(slice.try_into().ok()?))
}

/// A DWORD length in UTF-16 units, that many units, then a NUL. Advances `at` past it.
fn string(bytes: &[u8], at: &mut usize) -> Option<Vec<u16>> {
    let len = dword(bytes, *at)? as usize;
    let start = at.checked_add(4)?;
    let end = start.checked_add(len.checked_mul(2)?)?;
    let units = bytes.get(start..end)?;
    *at = end.checked_add(2)?;
    Some(units.as_chunks().0.iter().map(|&c| u16::from_le_bytes(c)).collect())
}

/// `EVERYTHING_IPC_LIST2`. The reply is untrusted: anything out of bounds rejects it whole.
fn parse_reply(bytes: &[u8]) -> Option<Vec<FileHit>> {
    let count = dword(bytes, 4)? as usize;
    if dword(bytes, 12)? != REQUEST_NAME_AND_PATH {
        return None;
    }
    // Checked before allocating: every item needs 8 bytes of table.
    let table = bytes.get(LIST_HEADER..LIST_HEADER.checked_add(count.checked_mul(8)?)?)?;
    table
        .as_chunks::<8>()
        .0
        .iter()
        .map(|item| {
            let flags = dword(item, 0)?;
            let mut at = dword(item, 4)? as usize;
            let name = string(bytes, &mut at)?;
            let mut full = string(bytes, &mut at)?;
            // The parent of a drive root is empty; "C:" still needs its separator.
            if !full.is_empty() {
                full.push(u16::from(b'\\'));
            }
            full.extend_from_slice(&name);
            if full.last() == Some(&u16::from(b':')) {
                full.push(u16::from(b'\\'));
            }
            Some(FileHit {
                name: String::from_utf16_lossy(&name),
                path: OsString::from_wide(&full).into(),
                is_dir: flags & ITEM_FOLDER != 0,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(items: &[(u32, &str, &str)]) -> Vec<u8> {
        let n = items.len() as u32;
        let mut table = Vec::new();
        let mut data = Vec::new();
        for &(flags, name, parent) in items {
            let offset = (LIST_HEADER + items.len() * 8 + data.len()) as u32;
            table.extend(flags.to_le_bytes());
            table.extend(offset.to_le_bytes());
            for s in [name, parent] {
                data.extend((s.encode_utf16().count() as u32).to_le_bytes());
                data.extend(s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            }
        }
        let header = [n, n, 0, REQUEST_NAME_AND_PATH, SORT_DATE_MODIFIED_DESCENDING];
        let mut out: Vec<u8> = header.iter().flat_map(|v| v.to_le_bytes()).collect();
        out.extend(table);
        out.extend(data);
        out
    }

    #[test]
    fn query_layout() {
        let q = encode_query(7, 9, 50, "a\0é");
        let words: Vec<u32> = (0..7).map(|i| dword(&q, i * 4).unwrap()).collect();
        assert_eq!(words, [7, 9, 0, 0, 50, 3, 14]);
        assert_eq!(q[28..], [b'a', 0, 0xe9, 0, 0, 0]);
    }

    #[test]
    fn decodes_files_folders_and_drives() {
        let hits = parse_reply(&reply(&[(0, "né 😀.txt", r"C:\dir"), (ITEM_FOLDER, "Users", "C:"), (ITEM_FOLDER | 2, "D:", "")])).unwrap();
        let paths: Vec<_> = hits.iter().map(|h| h.path.to_str().unwrap()).collect();
        assert_eq!(paths, [r"C:\dir\né 😀.txt", r"C:\Users", r"D:\"]);
        assert_eq!(hits[0].name, "né 😀.txt");
        assert!(!hits[0].is_dir && hits[1].is_dir);
        assert_eq!(parse_reply(&reply(&[])), Some(Vec::new()));
    }

    #[test]
    fn rejects_truncated_and_hostile_replies() {
        let good = reply(&[(0, "a.txt", r"C:\x")]);
        // The final NUL is never read, so every shorter cut must fail.
        for len in 0..good.len() - 2 {
            assert_eq!(parse_reply(&good[..len]), None, "length {len}");
        }
        // Item count, request flags, data offset, name length.
        for at in [4, 12, 24, 28] {
            let mut bad = good.clone();
            bad[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            assert_eq!(parse_reply(&bad), None, "offset {at}");
        }
    }

    #[test]
    fn stale_sequence_is_not_published() {
        let shared = Shared { state: Mutex::default(), wake: Arc::new(|| {}) };
        shared.lock().seq = 2;
        shared.lock().text = "new".into();
        shared.publish(1, Vec::new(), true);
        assert_eq!(shared.lock().results.query, "");
        shared.publish(2, Vec::new(), true);
        assert_eq!(shared.lock().results.query, "new");
    }
}
