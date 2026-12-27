//! Choosing a file or a folder, in a window of Monet Files that runs for this only.

use std::{
    path::PathBuf,
    process::{Command, Stdio},
};

use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

/// Lets the user pick a file. Blocks until the window closes, so call it on a thread of its own.
/// `kinds` is a pattern such as `*.csv;*.txt`.
pub fn open_file(title: &str, kinds: &str) -> Option<PathBuf> {
    ask("file", title, kinds)
}

/// Lets the user pick a folder. Blocks as [`open_file`] does.
pub fn open_folder(title: &str) -> Option<PathBuf> {
    ask("folder", title, "")
}

fn ask(what: &str, title: &str, kinds: &str) -> Option<PathBuf> {
    // SAFETY: plain call. The window may come to the front.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
    let mut files = Command::new(std::env::current_exe().ok()?);
    let out = files.args(["--files", "--pick", what, title, kinds]).stdin(Stdio::null()).output().ok()?;
    let path = String::from_utf8(out.stdout).ok()?;
    // Nothing was chosen.
    (!path.is_empty()).then(|| PathBuf::from(path))
}
