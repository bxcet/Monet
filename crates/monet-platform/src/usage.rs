//! Usage limits of Claude and Codex, as their own programs report them on this computer.
//!
//! - Claude Code hands its status line command a JSON text with `rate_limits`. `monet --claude-status` is such a command
//!   and keeps those numbers in a file. This is the documented way.
//! - Codex writes the limits that the server sent into its session files. Those files hold conversations too: only the
//!   last line with limits is parsed, everything else is skipped as bytes and never kept.
//!
//! No login data is read and nothing is asked over the network, so a number is as old as the last use of the program.

use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde_json::Value;
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
        Storage::FileSystem::{
            FILE_NOTIFY_CHANGE_FILE_NAME, FILE_NOTIFY_CHANGE_LAST_WRITE, FILE_NOTIFY_CHANGE_SIZE, FindCloseChangeNotification,
            FindFirstChangeNotificationW, FindNextChangeNotification,
        },
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects},
    },
    core::HSTRING,
};

use crate::Wake;

#[derive(Clone, Debug, PartialEq)]
pub struct Limit {
    pub name: String,
    /// 0 to 1.
    pub used: f32,
    /// UTC in seconds.
    pub resets_at: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub limits: Vec<Limit>,
    pub plan: Option<String>,
    /// When the program reported this, UTC in seconds.
    pub at: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct UsageState {
    pub claude: Option<Report>,
    pub codex: Option<Report>,
}

struct Shared {
    state: Mutex<Arc<UsageState>>,
    /// Signalled to look again, or to stop when `stop` is set.
    event: HANDLE,
    stop: AtomicBool,
}

// SAFETY: an event handle can be used from every thread.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: closed once, after the thread and the service are gone.
        let _ = unsafe { CloseHandle(self.event) };
    }
}

pub struct UsageService(Arc<Shared>);

impl UsageService {
    /// `claude` is the file that [`keep_claude`] writes.
    pub fn start(claude: PathBuf, wake: Wake) -> Option<Self> {
        // SAFETY: an unnamed event that resets itself.
        let event = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        let shared = Arc::new(Shared { state: Mutex::default(), event, stop: AtomicBool::new(false) });
        let own = shared.clone();
        std::thread::spawn(move || run(&own, &claude, &wake));
        Some(Self(shared))
    }

    pub fn state(&self) -> Arc<UsageState> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn refresh(&self) {
        // SAFETY: the handle lives as long as `self`.
        let _ = unsafe { SetEvent(self.0.event) };
    }
}

impl Drop for UsageService {
    fn drop(&mut self) {
        // Not joined: the thread may be reading a large file.
        self.0.stop.store(true, Ordering::Release);
        self.refresh();
    }
}

fn run(shared: &Shared, claude: &Path, wake: &Wake) {
    let sessions = codex_home().map(|h| h.join("sessions"));
    let kinds = FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE;
    // SAFETY: the name outlives the call. The handle is closed below.
    let watch = sessions.as_ref().and_then(|s| unsafe { FindFirstChangeNotificationW(&HSTRING::from(s.as_path()), true, kinds) }.ok());
    let handles: Vec<HANDLE> = [Some(shared.event), watch].into_iter().flatten().collect();
    let mut seen = Seen::new();
    while !shared.stop.load(Ordering::Acquire) {
        let new = Arc::new(UsageState {
            claude: fs::read_to_string(claude).ok().and_then(|t| read_claude(&t)),
            codex: sessions.as_deref().and_then(|s| newest_codex(s, &mut seen)),
        });
        let mut state = shared.state.lock().unwrap_or_else(|e| e.into_inner());
        if *state != new {
            *state = new;
            drop(state);
            wake();
        } else {
            drop(state);
        }
        // SAFETY: both handles stay open during the wait.
        let woken = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        if woken.0 == WAIT_OBJECT_0.0 + 1 {
            // Codex writes many lines while it works. One look is enough for all of them.
            // SAFETY: as above.
            unsafe { WaitForMultipleObjects(&handles[..1], false, 5000) };
            let Some(watch) = watch else { break };
            // SAFETY: the handle is open.
            if unsafe { FindNextChangeNotification(watch) }.is_err() {
                break;
            }
        } else if woken.0 != WAIT_OBJECT_0.0 {
            break;
        }
    }
    if let Some(watch) = watch {
        // SAFETY: closed once.
        let _ = unsafe { FindCloseChangeNotification(watch) };
    }
}

fn unix_now() -> i64 {
    unix(SystemTime::now())
}

fn unix(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH).map_or(0, |d: Duration| d.as_secs() as i64)
}

fn percent(v: &Value) -> Option<f32> {
    let v = v.as_f64().filter(|v| v.is_finite())?;
    Some((v / 100.0).clamp(0.0, 1.0) as f32)
}

// ---- Claude ----------------------------------------------------------------------------------

const CLAUDE: [(&str, &str); 3] = [("five_hour", "5 hours"), ("seven_day", "Week"), ("spend_limit", "Spending limit")];

/// Takes the limits out of the text that Claude Code gives a status line command. `old` is what was kept before. Returns
/// the new text to keep, and one line to show. `None` when there are no limits in it, as with an API key.
pub fn keep_claude(input: &str, old: Option<&str>) -> Option<(String, String)> {
    let all: Value = serde_json::from_str(input).ok()?;
    let given = all.get("rate_limits")?;
    let old: Value = old.and_then(|o| serde_json::from_str(o).ok()).unwrap_or_default();
    let mut kept = serde_json::Map::new();
    let mut line = vec![];
    for (key, name) in CLAUDE {
        let read = |v: &Value| Some((v.get("used_percentage")?.as_f64()?, v.get("resets_at").and_then(Value::as_i64)));
        let Some((mut used, resets)) = given.get(key).and_then(read) else { continue };
        // Several sessions report, and one that waited for hours reports old numbers. Within a window the number only grows.
        if let Some((before, end)) = old.get(key).and_then(read)
            && end == resets
        {
            used = used.max(before);
        } else if let Some((before, end)) = old.get(key).and_then(read)
            && end > resets
        {
            kept.insert(key.into(), serde_json::json!({ "used_percentage": before, "resets_at": end }));
            continue;
        }
        kept.insert(key.into(), serde_json::json!({ "used_percentage": used, "resets_at": resets }));
        line.push(format!("{name} {used:.0}%"));
    }
    if kept.is_empty() {
        return None;
    }
    kept.insert("at".into(), unix_now().into());
    Some((Value::Object(kept).to_string(), line.join(" · ")))
}

fn read_claude(text: &str) -> Option<Report> {
    let all: Value = serde_json::from_str(text).ok()?;
    let limit = |(key, name): (&str, &str)| {
        let v = all.get(key)?;
        Some(Limit { name: name.into(), used: percent(v.get("used_percentage")?)?, resets_at: v.get("resets_at").and_then(Value::as_i64) })
    };
    let limits: Vec<Limit> = CLAUDE.into_iter().filter_map(limit).collect();
    (!limits.is_empty()).then(|| Report { limits, plan: None, at: all.get("at").and_then(Value::as_i64).unwrap_or(0) })
}

// ---- Codex -----------------------------------------------------------------------------------

fn codex_home() -> Option<PathBuf> {
    let set = std::env::var_os("CODEX_HOME").filter(|h| !h.is_empty()).map(PathBuf::from);
    set.or_else(|| Some(PathBuf::from(std::env::var_os("USERPROFILE")?).join(".codex")))
}

/// What was found in each session file, with the time of its last change. Most of them never change again.
type Seen = HashMap<PathBuf, (SystemTime, Option<Report>)>;

/// The newest report in the session files that were written last. Not every session has one.
fn newest_codex(sessions: &Path, seen: &mut Seen) -> Option<Report> {
    let mut files = vec![];
    collect(sessions, 0, &mut files);
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    files.truncate(40);
    seen.retain(|path, _| files.iter().any(|f| f.1 == *path));
    let mut look = |(time, path): &(SystemTime, PathBuf)| {
        if seen.get(path).is_none_or(|s| s.0 != *time) {
            seen.insert(path.clone(), (*time, last_report(path)));
        }
        seen[path].1.clone()
    };
    // A session that was changed last does not have to hold the newest report, so a few more are compared.
    files.iter().filter_map(&mut look).take(3).max_by_key(|r| r.at)
}

/// Session files with the time of their last change. The folders are year, month and day.
fn collect(folder: &Path, depth: u32, files: &mut Vec<(SystemTime, PathBuf)>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && depth < 4 {
            collect(&entry.path(), depth + 1, files);
        } else if kind.is_file()
            && files.len() < 20_000
            && entry.path().extension().is_some_and(|e| e == "jsonl")
            && let Ok(time) = entry.metadata().and_then(|m| m.modified())
        {
            files.push((time, entry.path()));
        }
    }
}

const PIECE: u64 = 1 << 20;
const DEEPEST: u64 = 8 << 20;
const MARK: &[u8] = b"\"rate_limits\":{";

/// Searches from the end, because sessions can have many megabytes and the last lines count.
fn last_report(path: &Path) -> Option<Report> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut start = size;
    let mut tail: Vec<u8> = vec![];
    while start > 0 && size - start < DEEPEST {
        let from = start.saturating_sub(PIECE);
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut piece = vec![];
        file.by_ref().take(start - from).read_to_end(&mut piece).ok()?;
        piece.extend_from_slice(&tail);
        tail = piece;
        start = from;
        // The first line may be cut off, unless this is the start of the file.
        let whole = if start == 0 { 0 } else { tail.iter().position(|b| *b == b'\n').map_or(tail.len(), |i| i + 1) };
        if let Some(report) = tail[whole..].rsplit(|b| *b == b'\n').filter(|l| contains(l, MARK)).find_map(read_codex) {
            return Some(report);
        }
        tail.truncate(whole);
    }
    None
}

fn contains(line: &[u8], mark: &[u8]) -> bool {
    line.windows(mark.len()).any(|w| w == mark)
}

fn read_codex(line: &[u8]) -> Option<Report> {
    let all: Value = serde_json::from_slice(line).ok()?;
    let payload = all.get("payload")?;
    if payload.get("type")?.as_str()? != "token_count" {
        return None;
    }
    let given = payload.get("rate_limits")?;
    let limit = |key| {
        let v = given.get(key)?;
        let name = match v.get("window_minutes").and_then(Value::as_i64) {
            Some(300) => "5 hours".to_owned(),
            Some(10_080) => "Week".to_owned(),
            Some(m) if m % 1440 == 0 => format!("{} days", m / 1440),
            Some(m) if m % 60 == 0 => format!("{} hours", m / 60),
            Some(m) => format!("{m} minutes"),
            None => "Limit".to_owned(),
        };
        Some(Limit { name, used: percent(v.get("used_percent")?)?, resets_at: v.get("resets_at").and_then(Value::as_i64) })
    };
    let limits: Vec<Limit> = ["primary", "secondary"].into_iter().filter_map(limit).collect();
    if limits.is_empty() {
        return None;
    }
    let plan = given.get("plan_type").and_then(Value::as_str).map(str::to_owned);
    Some(Report { limits, plan, at: all.get("timestamp").and_then(Value::as_str).and_then(utc)? })
}

/// `2026-12-24T08:27:59.123Z` in seconds.
fn utc(text: &str) -> Option<i64> {
    let number = |from: usize, len: usize| text.get(from..from + len)?.parse::<i64>().ok();
    let (y, m, d) = (number(0, 4)?, number(5, 2)?, number(8, 2)?);
    if !text.ends_with('Z') || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Days since 1970 in the Gregorian calendar, with years that begin in March.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (m * 153 + 2) / 5 + d - 1 - 719_468;
    Some(days * 86_400 + number(11, 2)? * 3600 + number(14, 2)? * 60 + number(17, 2)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        assert_eq!(utc("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(utc("2024-02-29T12:30:15.5Z"), Some(1_709_209_815));
        assert_eq!(utc("2026-12-27T00:00:00.000Z"), Some(1_798_329_600));
        for bad in ["", "2026-13-01T00:00:00Z", "2026-12-27T00:00:00+01:00", "2026-12-27", "äöüäöüäöüäöüäöüZ"] {
            assert_eq!(utc(bad), None, "{bad}");
        }
    }

    #[test]
    fn claude_limits_and_nothing_else_are_kept() {
        let input = r#"{"session_id":"private","workspace":{"current_dir":"C:\\secret"},
            "rate_limits":{"five_hour":{"used_percentage":42.4,"resets_at":2000},"seven_day":{"used_percentage":7,"resets_at":9000}}}"#;
        let (kept, line) = keep_claude(input, None).unwrap();
        assert!(!kept.contains("secret") && !kept.contains("private"));
        assert_eq!(line, "5 hours 42% · Week 7%");
        let report = read_claude(&kept).unwrap();
        assert_eq!(report.limits[0], Limit { name: "5 hours".into(), used: 0.424, resets_at: Some(2000) });
        assert!(report.at > 1_700_000_000);

        // An idle session with older numbers, in the same window and in the one before.
        let window = |used: i32, end: i64| format!(r#"{{"rate_limits":{{"five_hour":{{"used_percentage":{used},"resets_at":{end}}}}}}}"#);
        let used = |kept: &str| read_claude(kept).unwrap().limits[0].clone();
        assert_eq!(used(&keep_claude(&window(10, 2000), Some(&kept)).unwrap().0).used, 0.424);
        assert_eq!(used(&keep_claude(&window(99, 1000), Some(&kept)).unwrap().0).resets_at, Some(2000));
        assert_eq!(used(&keep_claude(&window(1, 3000), Some(&kept)).unwrap().0).used, 0.01);
        assert_eq!(used(&keep_claude(&window(50, 2000), Some("damaged")).unwrap().0).used, 0.5);

        for none in ["", "[]", "{}", r#"{"rate_limits":null}"#, r#"{"rate_limits":{"five_hour":{"used_percentage":"x"}}}"#] {
            assert!(keep_claude(none, None).is_none(), "{none}");
        }
    }

    fn record(minute: u32, used: f32) -> String {
        format!(
            r#"{{"timestamp":"2026-12-24T08:{minute:02}:00.000Z","type":"event_msg","payload":{{"type":"token_count","info":null,"rate_limits":{{"primary":{{"used_percent":{used},"window_minutes":300,"resets_at":5}},"secondary":{{"used_percent":46.0,"window_minutes":10080,"resets_at":6}},"plan_type":"plus"}}}}}}"#
        )
    }

    #[test]
    fn the_last_codex_report_is_found_in_long_files() {
        let folder = std::env::temp_dir().join(format!("monet usage test {}", std::process::id()));
        let day = folder.join("2026").join("12").join("24");
        fs::create_dir_all(&day).unwrap();
        let filler = format!("{{\"type\":\"message\",\"text\":\"{}\"}}\n", "x".repeat(700_000));
        // Three pieces after the last report, whose line lies across the border of two pieces somewhere.
        let long = [record(1, 10.0), "\n".into(), filler.clone(), record(2, 63.0), "\n".into(), filler.repeat(4)].concat();
        fs::write(day.join("a.jsonl"), long).unwrap();
        // A user can write the same words in a conversation.
        let quoted =
            serde_json::json!({ "timestamp": "2026-12-24T09:00:00Z", "payload": { "type": "message", "rate_limits": { "primary": 1 } } });
        fs::write(day.join("b.jsonl"), format!("{}\n{quoted}\n{{\"rate_limits\":{{ cut", record(1, 5.0))).unwrap();
        fs::write(day.join("notes.txt"), record(59, 99.0)).unwrap();
        let mut seen = Seen::new();
        let report = newest_codex(&folder, &mut seen).unwrap();
        assert_eq!(seen.len(), 2);
        fs::remove_dir_all(&folder).unwrap();
        assert_eq!((report.limits[0].used, report.limits[1].name.as_str()), (0.63, "Week"));
        assert_eq!((report.plan.as_deref(), report.at), (Some("plus"), utc("2026-12-24T08:02:00Z").unwrap()));
        assert!(newest_codex(&folder, &mut seen).is_none() && seen.is_empty(), "no folder, no report");
    }
}
