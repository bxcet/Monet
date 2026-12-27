//! `monet-recovery`: the watchdog and the manual restore tool. No graphics, and COM only to bring back the desktop icons.
#![windows_subsystem = "windows"]

use std::io::Write;
use std::process::ExitCode;
use std::thread::sleep;
use std::time::Duration;

use monet_recovery::{appbar_state, has_saved_state, icons, log, restore, saved_state, state_dir, taskbars};
use windows::Win32::Foundation::{HANDLE, LPARAM, WAIT_OBJECT_0, WPARAM};
use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::System::Threading::{
    INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetWindowThreadProcessId, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostMessageW, QS_ALLINPUT,
    RegisterWindowMessageW, WM_HOTKEY,
};
use windows::core::{PCWSTR, w};

// `println!` panics without a console; a detached watchdog has none.
fn say(message: &str) {
    let _ = writeln!(std::io::stdout(), "{message}");
}

fn main() -> ExitCode {
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let ok = match args[..] {
        [] | ["--restore"] => {
            // The taskbar first: the icons need an answer of Explorer, which may hang.
            let ok = restore() & icons::restore();
            say(if ok { "Taskbar and desktop icons restored." } else { "Restore failed. Is Explorer running? See recovery.log." });
            ok
        }
        ["--status"] => {
            status();
            true
        }
        ["--watch", pid] => match pid.parse() {
            Ok(pid) => {
                watch(pid);
                true
            }
            Err(_) => false,
        },
        _ => {
            say("usage: monet-recovery [--restore | --status | --watch <pid>]");
            false
        }
    };
    if ok { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

fn status() {
    say(&format!("state dir: {}", state_dir().display()));
    say(&match saved_state() {
        Some(flags) => format!("saved state: flags {flags} (hidden, not yet restored)"),
        None if has_saved_state() => "saved state: unreadable".into(),
        None => "saved state: none".into(),
    });
    say(if icons::has_saved_state() { "desktop icons: hidden, not yet restored" } else { "desktop icons: not hidden by Monet" });
    say(&format!("appbar flags now: {}", appbar_state()));
    let bars = taskbars();
    if bars.is_empty() {
        say("no taskbar window (is Explorer running?)");
    }
    for (i, (_, visible)) in bars.iter().enumerate() {
        say(&format!("taskbar {i}: visible={visible}"));
    }
}

/// Restores if needed, waiting a little for an Explorer that is restarting.
fn restore_if_saved() {
    for _ in 0..20 {
        // Both are tried each time: one can work while the other does not. The taskbar first, because it never waits for Explorer.
        let taskbar = !has_saved_state() || restore();
        if icons::restore() && taskbar {
            return;
        }
        sleep(Duration::from_millis(500));
    }
}

fn watch(pid: u32) {
    let access = PROCESS_SYNCHRONIZE | PROCESS_TERMINATE;
    let Ok(process) = (unsafe { OpenProcess(access, false, pid) }) else {
        log(&format!("watch: cannot open {pid}"));
        return restore_if_saved();
    };
    let modifiers = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
    if let Err(e) = unsafe { RegisterHotKey(None, 1, modifiers, u32::from(b'R')) } {
        log(&format!("watch: Ctrl+Alt+Shift+R unavailable: {e}"));
    }
    log(&format!("watching {pid}"));
    loop {
        let woke = unsafe { MsgWaitForMultipleObjects(Some(&[process]), false, INFINITE, QS_ALLINPUT) };
        if woke.0 != WAIT_OBJECT_0.0 + 1 {
            log(&format!("watch: {pid} ended (wait {})", woke.0));
            break;
        }
        let mut msg = MSG::default();
        let mut hotkey = false;
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            hotkey |= msg.message == WM_HOTKEY;
        }
        if hotkey {
            emergency(process, pid);
            break;
        }
    }
    restore_if_saved();
}

/// The hotkey: give the taskbar back first, then make Monet go away.
fn emergency(process: HANDLE, pid: u32) {
    // The icons come back when Monet has gone, because they need an answer of Explorer.
    log("emergency hotkey");
    restore();
    let quit = unsafe { RegisterWindowMessageW(w!("MonetQuit")) };
    let mut after = None;
    while let Ok(hwnd) = unsafe { FindWindowExW(None, after, w!("MonetMain"), PCWSTR::null()) } {
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut owner)) };
        if owner == pid {
            let _ = unsafe { PostMessageW(Some(hwnd), quit, WPARAM(0), LPARAM(0)) };
        }
        after = Some(hwnd);
    }
    if unsafe { WaitForSingleObject(process, 3000) } != WAIT_OBJECT_0 {
        log(&format!("{pid} did not quit, terminating"));
        // The handle pins the process object, so this cannot hit a reused pid.
        if let Err(e) = unsafe { TerminateProcess(process, 1) } {
            log(&format!("terminate failed: {e}"));
        }
        unsafe { WaitForSingleObject(process, 3000) };
    }
}
