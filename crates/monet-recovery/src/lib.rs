//! Hiding the native taskbar and the icons on the desktop, and every way of getting them back.

pub mod icons;

use std::fs;
use std::io::{self, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
use windows::Win32::UI::Shell::{ABM_GETSTATE, ABM_SETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetShellWindow, GetWindowThreadProcessId, IsWindowVisible, SHOW_WINDOW_CMD, SW_HIDE, SW_SHOWNA, ShowWindowAsync,
};
use windows::core::{HSTRING, PCWSTR, w};

const STATE_FILE: &str = "taskbar.state";
const CRASH_FILE: &str = "crash.marker";
const LOG_CAP: u64 = 64 * 1024;

/// `MONET_HOME` if set, else `%LOCALAPPDATA%\Monet`.
pub fn state_dir() -> PathBuf {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty());
    set("MONET_HOME").map(PathBuf::from).unwrap_or_else(|| set("LOCALAPPDATA").map_or_else(std::env::temp_dir, PathBuf::from).join("Monet"))
}

/// Appends to `recovery.log`; starts over once it passes the cap. Failures are ignored.
pub fn log(message: &str) {
    let dir = state_dir();
    let path = dir.join("recovery.log");
    let full = fs::metadata(&path).is_ok_and(|m| m.len() > LOG_CAP);
    let _ = fs::create_dir_all(&dir);
    let file = fs::OpenOptions::new().create(true).write(true).append(!full).truncate(full).open(path);
    if let Ok(mut file) = file {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = writeln!(file, "{secs} [{}] {message}", std::process::id());
    }
}

/// Writes the original flags once, durably. An existing file always wins: the
/// current state may already be the one Monet set.
fn save_state(dir: &Path, flags: u32) -> io::Result<()> {
    let path = dir.join(STATE_FILE);
    if path.exists() {
        return Ok(());
    }
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{STATE_FILE}.{}", std::process::id()));
    let mut file = fs::File::create(&tmp)?;
    write!(file, "{flags}")?;
    file.sync_all()?;
    drop(file);
    // Unlike fs::rename, this refuses to replace an existing file.
    let moved = unsafe { MoveFileExW(&HSTRING::from(tmp.as_os_str()), &HSTRING::from(path.as_os_str()), MOVEFILE_WRITE_THROUGH) };
    match moved {
        Err(e) if !path.exists() => Err(e.into()),
        Err(_) => fs::remove_file(tmp),
        Ok(()) => Ok(()),
    }
}

fn load_state(dir: &Path) -> Option<u32> {
    fs::read_to_string(dir.join(STATE_FILE)).ok()?.trim().parse().ok()
}

/// The `ABM_GETSTATE` flags saved before the taskbar was hidden.
pub fn saved_state() -> Option<u32> {
    load_state(&state_dir())
}

/// True while a hide has not been undone, even if the saved file is unreadable.
pub fn has_saved_state() -> bool {
    state_dir().join(STATE_FILE).exists()
}

fn windows_of(class: PCWSTR) -> impl Iterator<Item = HWND> {
    let next = move |after| unsafe { FindWindowExW(None, after, class, PCWSTR::null()).ok() };
    std::iter::successors(next(None), move |&hwnd| next(Some(hwnd)))
}

fn process_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Each taskbar and whether it is visible, the primary one first. Empty without Explorer.
pub fn taskbars() -> Vec<(HWND, bool)> {
    // Other tools create fake Shell_TrayWnd windows; the real one belongs to the shell process.
    let shell = process_of(unsafe { GetShellWindow() });
    let Some(primary) = windows_of(w!("Shell_TrayWnd")).find(|&h| shell != 0 && process_of(h) == shell) else {
        return Vec::new();
    };
    std::iter::once(primary)
        .chain(windows_of(w!("Shell_SecondaryTrayWnd")))
        .map(|hwnd| (hwnd, unsafe { IsWindowVisible(hwnd).as_bool() }))
        .collect()
}

fn appbar(message: u32, hwnd: HWND, flags: u32) -> u32 {
    let mut data = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, lParam: LPARAM(flags as isize), ..Default::default() };
    unsafe { SHAppBarMessage(message, &mut data) as u32 }
}

/// Current `ABM_GETSTATE` flags.
pub fn appbar_state() -> u32 {
    appbar(ABM_GETSTATE, HWND::default(), 0)
}

// Setting the state reflows the desktop icons, so only when it differs.
fn set_appbar_state(hwnd: HWND, flags: u32) -> bool {
    let differs = appbar_state() != flags;
    if differs {
        appbar(ABM_SETSTATE, hwnd, flags);
    }
    differs
}

// Async so that a hung Explorer cannot hang the caller.
fn show(hwnd: HWND, command: SHOW_WINDOW_CMD) {
    let _ = unsafe { ShowWindowAsync(hwnd, command) };
}

/// Idempotent, and changes nothing when the taskbar is already hidden.
fn apply_hide() -> io::Result<()> {
    let bars = taskbars();
    // Without Explorer ABM_GETSTATE answers 0, which must not be saved as the original.
    let Some(&(primary, _)) = bars.first() else {
        return Err(io::Error::new(io::ErrorKind::NotFound, "no taskbar"));
    };
    let current = appbar_state();
    save_state(&state_dir(), current)?;
    let mut changed = set_appbar_state(primary, current | ABS_AUTOHIDE);
    for (hwnd, visible) in bars {
        if visible {
            show(hwnd, SW_HIDE);
            changed = true;
        }
    }
    if changed {
        log("taskbar hidden");
    }
    Ok(())
}

/// Shows every taskbar and puts back the saved auto-hide flags, if any.
/// Returns false, keeping the saved state, when there is no taskbar to restore.
pub fn restore() -> bool {
    let bars = taskbars();
    let Some(&(primary, _)) = bars.first() else {
        log("restore: no taskbar (is Explorer running?)");
        return false;
    };
    for &(hwnd, _) in &bars {
        show(hwnd, SW_SHOWNA);
    }
    let saved = saved_state();
    if let Some(flags) = saved {
        set_appbar_state(primary, flags);
        if appbar_state() != flags {
            log("restore: auto-hide flags not accepted, state kept");
            return false;
        }
    }
    let removed = match fs::remove_file(state_dir().join(STATE_FILE)) {
        Ok(()) => true,
        Err(e) => e.kind() == io::ErrorKind::NotFound,
    };
    log(&format!("taskbar restored, saved flags {saved:?}"));
    removed
}

/// Keeps the taskbar hidden; restores it on drop.
pub struct TaskbarGuard(());

impl TaskbarGuard {
    pub fn hide() -> io::Result<Self> {
        // A leftover state means the last run died: undo it before saving anew.
        if has_saved_state() {
            restore();
        }
        apply_hide()?;
        Ok(Self(()))
    }

    /// Call on the `TaskbarCreated` broadcast, after which Explorer has forgotten everything.
    pub fn reapply(&self) {
        if let Err(e) = apply_hide() {
            log(&format!("reapply failed: {e}"));
        }
    }
}

impl TaskbarGuard {
    /// Hides taskbars that Explorer showed again, for example with its Start menu. Never waits for Explorer.
    /// Does nothing once somebody restored the taskbar by hand: without a saved state, the watchdog
    /// could not bring it back a second time.
    pub fn keep_hidden(&self) {
        for (hwnd, visible) in taskbars() {
            if visible && has_saved_state() {
                show(hwnd, SW_HIDE);
            }
        }
    }
}

impl Drop for TaskbarGuard {
    fn drop(&mut self) {
        restore();
    }
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub enum StartMode {
    Normal,
    Safe,
}

/// Crash-loop detection. The marker counts starts that neither exited cleanly
/// nor stayed up for 60 s.
pub struct CrashGuard(PathBuf);

impl CrashGuard {
    pub fn begin() -> (Self, StartMode) {
        Self::begin_in(&state_dir(), Duration::from_secs(60))
    }

    fn begin_in(dir: &Path, healthy_after: Duration) -> (Self, StartMode) {
        let path = dir.join(CRASH_FILE);
        let failed: u32 = fs::read_to_string(&path).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        let written = fs::create_dir_all(dir).and_then(|()| fs::write(&path, failed.saturating_add(1).to_string()));
        if let Err(e) = written {
            log(&format!("crash marker not written: {e}"));
        }
        let marker = path.clone();
        thread::spawn(move || {
            thread::sleep(healthy_after);
            let _ = fs::remove_file(marker);
        });
        let mode = if failed >= 3 { StartMode::Safe } else { StartMode::Normal };
        (Self(path), mode)
    }

    pub fn clean_exit(self) {
        let _ = fs::remove_file(self.0);
    }
}

/// Starts `monet-recovery.exe` from beside the current exe to watch this process.
pub fn spawn_watchdog() -> io::Result<()> {
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    let exe = std::env::current_exe()?.with_file_name("monet-recovery.exe");
    let mut command = Command::new(exe);
    command.args(["--watch", &std::process::id().to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    // Breakaway lets the watchdog outlive a job that kills Monet; not every job allows it.
    command.creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB).spawn().or_else(|_| command.creation_flags(flags).spawn())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("monet-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn saved_state_is_never_overwritten() {
        let dir = temp("state");
        assert_eq!(load_state(&dir), None);
        save_state(&dir, 2).unwrap();
        save_state(&dir, 3).unwrap();
        assert_eq!(load_state(&dir), Some(2));
        fs::write(dir.join(STATE_FILE), "junk").unwrap();
        assert_eq!(load_state(&dir), None);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn three_crashes_in_a_row_mean_safe_mode() {
        let dir = temp("crash");
        let long = Duration::from_secs(600);
        let start = || CrashGuard::begin_in(&dir, long);
        for _ in 0..3 {
            assert_eq!(start().1, StartMode::Normal);
        }
        let (guard, mode) = start();
        assert_eq!(mode, StartMode::Safe);
        guard.clean_exit();
        assert_eq!(start().1, StartMode::Normal);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn surviving_clears_the_count() {
        let dir = temp("healthy");
        let _guard = CrashGuard::begin_in(&dir, Duration::from_millis(20));
        thread::sleep(Duration::from_millis(500));
        assert!(!dir.join(CRASH_FILE).exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
