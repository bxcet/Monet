//! Monet Shell: a Material You desktop shell for Windows.
#![windows_subsystem = "windows"]

mod apart;
mod app;
mod appbar;
mod automation;
mod bar;
mod cards;
mod child;
mod clip;
mod config;
mod custom;
mod cx;
mod desk;
mod display;
mod emoji;
mod equaliser;
mod files;
mod keys;
mod lyrics;
mod notify;
mod packs;
mod panels;
mod places;
mod prayer;
mod preview;
mod profiles;
mod programs;
mod quick;
mod run_box;
mod settings;
mod setup;
mod shelf;
mod snip;
mod start;
mod switcher;
mod tasks;
mod time;
mod timers;
mod tint;
mod trace;
mod usage;
mod wallpaper;
mod weather;

use std::{
    cell::Cell,
    io::{Read, Write},
    os::windows::process::CommandExt,
    process::Command,
    rc::Rc,
};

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

const COMMANDS: [(&str, usize); 21] = [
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
    ("--usage", 15),
    ("--switcher", 16),
    ("--notifications", 17),
    ("--desktop-settings", 18),
    ("--wallpaper-settings", 19),
    ("--emoji", 20),
    ("--run", 21),
];

/// Not a switch: new numbers of Claude are there.
pub const USAGE_CHANGED: usize = 100;

/// Runs as the status line command of Claude Code: keeps the usage limits from the text on the standard input. What
/// follows the switch is the command that was the status line before. It gets the same text and says what is shown.
fn claude_status(command: &[String]) {
    let mut input = String::new();
    let _ = std::io::stdin().take(4 << 20).read_to_string(&mut input);
    let old = std::fs::read_to_string(monet_recovery::state_dir().join(usage::CLAUDE_FILE)).ok();
    let kept = monet_platform::usage::keep_claude(&input, old.as_deref());
    if let Some((text, _)) = &kept
        && config::write_atomic(usage::CLAUDE_FILE, text).is_ok()
    {
        send(USAGE_CHANGED);
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let child = command.split_first().and_then(|(program, args)| {
        Command::new(program).args(args).creation_flags(CREATE_NO_WINDOW).stdin(std::process::Stdio::piped()).spawn().ok()
    });
    if let Some(mut child) = child {
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(input.as_bytes());
        }
        let _ = child.wait();
    } else if let Some((_, line)) = kept {
        let _ = writeln!(std::io::stdout(), "{line}");
    }
}

/// Hands a command to the running shell. Returns whether there is one.
fn send(code: usize) -> bool {
    // SAFETY: plain calls; the strings are static.
    unsafe {
        let Ok(window) = FindWindowW(w!("MonetMain"), PCWSTR::null()) else { return false };
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        // This process was started by the user, so it may pass on the right to take the focus.
        if code != USAGE_CHANGED {
            let _ = AllowSetForegroundWindow(pid);
        }
        PostMessageW(Some(window), RegisterWindowMessageW(w!("MonetCommand")), WPARAM(code), LPARAM(0)).is_ok()
    }
}

/// Asks the running shell to end.
fn send_quit() {
    send(6);
}

/// The setup program has another name than the shell, and something at its end.
fn is_setup() -> bool {
    std::env::current_exe().is_ok_and(|exe| {
        let named = exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case("monet.exe"));
        !named && setup::engine::is_setup(&exe)
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|a| a == "--claude-status") {
        return claude_status(&args[1..]);
    }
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
    std::panic::set_hook(Box::new(|info| monet_recovery::log(&format!("crash: {info}"))));
    let remove = args.first().is_some_and(|a| a == "--uninstall");
    if remove || args.is_empty() && is_setup() {
        // SAFETY: once, before any window and any COM use.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }
        return setup::run(remove);
    }
    // Before the check for a running shell, because this is a program of its own.
    if args.first().is_some_and(|a| a == "--files") {
        // SAFETY: once, before any window and any COM use.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }
        return files::run(&args[1..]);
    }
    if let Some(program) = args.first().filter(|a| ["--tasks", "--snip"].contains(&a.as_str())) {
        // SAFETY: once, before any window and any COM use.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }
        return match program.as_str() {
            "--tasks" => tasks::run(),
            _ => snip::run(),
        };
    }
    if let [word, picture, file] = &args[..]
        && word == "--find-front"
    {
        if let Err(error) = wallpaper::depth::write_things(picture.as_ref(), file.as_ref()) {
            monet_recovery::log(&format!("people and things in the wallpaper: {error}"));
        }
        return;
    }
    if args.first().is_some_and(|a| a == "--live-wallpaper") {
        // SAFETY: once, before any window and any COM use.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }
        return wallpaper::live::run(args.get(1).and_then(|a| a.parse().ok()));
    }
    if args.first().is_some_and(|a| a == "--desktop") {
        // SAFETY: once, before any window and any COM use.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let _ = OleInitialize(None);
        }
        return files::run_desktop(args.get(1).and_then(|a| a.parse().ok()));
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
    // Settings have an entry in the Start menu, which works without a running shell too.
    if command.is_some_and(|c| c != 2) {
        return;
    }
    // SAFETY: once per thread, before any COM use.
    unsafe {
        // Also starts COM in the same way.
        let _ = OleInitialize(None);
    }
    let (crash, mode) = monet_recovery::CrashGuard::begin();
    let restart = Rc::new(Cell::new(false));
    match app::Shell::new(crash, mode, restart.clone()) {
        Ok(shell) => {
            if let Some(command) = command {
                send(command);
            }
            monet_ui::run(shell);
        }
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
