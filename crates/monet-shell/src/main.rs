//! Monet Shell: a Material You desktop shell for Windows.
#![windows_subsystem = "windows"]

mod app;
mod appbar;
mod bar;
mod clip;
mod config;
mod custom;
mod cx;
mod display;
mod panels;
mod places;
mod prayer;
mod preview;
mod quick;
mod settings;
mod shelf;
mod start;
mod time;
mod timers;
mod tint;
mod trace;
mod weather;
mod winkey;

use std::{cell::Cell, os::windows::process::CommandExt, process::Command, rc::Rc};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM},
        System::{
            Ole::OleInitialize,
            Threading::{CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW, RegisterWindowMessageW},
        },
    },
    core::{PCWSTR, w},
};

const COMMANDS: [(&str, usize); 14] = [
    ("--start", 1),
    ("--settings", 2),
    ("--volume", 3),
    ("--media", 4),
    ("--calendar", 5),
    ("--quit", 6),
    ("--tray", 7),
    ("--weather", 8),
    ("--prayer", 9),
    ("--brightness", 10),
    ("--quick", 11),
    ("--timer", 12),
    ("--clipboard", 13),
    ("--shelf", 14),
];

/// Hands a command to the running shell. Returns whether there is one.
fn send(code: usize) -> bool {
    // SAFETY: plain calls; the strings are static.
    unsafe {
        let Ok(window) = FindWindowW(w!("MonetMain"), PCWSTR::null()) else { return false };
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        // This process was started by the user, so it may pass on the right to take the focus.
        let _ = AllowSetForegroundWindow(pid);
        PostMessageW(Some(window), RegisterWindowMessageW(w!("MonetCommand")), WPARAM(code), LPARAM(0)).is_ok()
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A restarted shell waits for the old one, which restores the Windows taskbar first.
    if let Some(pid) = args.iter().position(|a| a == "--wait").and_then(|i| args.get(i + 1)?.parse().ok()) {
        // SAFETY: the handle is closed after use.
        unsafe {
            if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
                WaitForSingleObject(process, 5000);
                let _ = CloseHandle(process);
            }
        }
    }
    let command = COMMANDS.iter().find(|c| args.iter().any(|a| a == c.0)).map(|c| c.1);
    // SAFETY: the mutex handle is kept until the process ends, which is its purpose.
    let running = unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mutex = CreateMutexW(None, false, w!("Local\\MonetShell"));
        mutex.is_ok() && GetLastError() == ERROR_ALREADY_EXISTS
    };
    if running {
        send(command.unwrap_or(1));
        return;
    }
    if command.is_some() {
        return;
    }
    std::panic::set_hook(Box::new(|info| monet_recovery::log(&format!("crash: {info}"))));
    // SAFETY: once per thread, before any COM use.
    unsafe {
        // Also starts COM in the same way.
        let _ = OleInitialize(None);
    }
    let (crash, mode) = monet_recovery::CrashGuard::begin();
    let restart = Rc::new(Cell::new(false));
    match app::Shell::new(crash, mode, restart.clone()) {
        Ok(shell) => monet_ui::run(shell),
        Err(error) => monet_recovery::log(&format!("could not start: {error}")),
    }
    if restart.get()
        && let Ok(exe) = std::env::current_exe()
    {
        const DETACHED_PROCESS: u32 = 8;
        let pid = std::process::id().to_string();
        let _ = Command::new(exe).args(["--wait", &pid]).creation_flags(DETACHED_PROCESS).spawn();
    }
}
