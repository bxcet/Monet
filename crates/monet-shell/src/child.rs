//! Processes of Monet that belong to the shell: they end with it, and are started again when they end by themselves.

use std::{
    process::{Child, Command},
    time::{Duration, Instant},
};

use monet_platform::Wake;
use windows::Win32::{
    Foundation::{CloseHandle, HWND, LPARAM, WPARAM},
    System::Threading::{INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE},
};

/// One that ends sooner than this has crashed.
const QUICK: Duration = Duration::from_secs(20);

/// Starts one process and looks after it.
pub struct Keeper {
    switch: &'static str,
    child: Option<Child>,
    started: Option<Instant>,
    /// It ended by itself, one time after the other.
    failures: u32,
    /// Called a while after it has ended.
    ended: Wake,
}

impl Keeper {
    /// The process gets the switch and the number of this process.
    pub fn new(switch: &'static str, ended: Wake) -> Self {
        Self { switch, child: None, started: None, failures: 0, ended }
    }

    pub fn runs(&mut self) -> bool {
        matches!(self.child.as_mut().map(Child::try_wait), Some(Ok(None)))
    }

    /// The number of the process.
    pub fn id(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    /// Whether it ended although it is wanted.
    pub fn has_ended(&mut self) -> bool {
        self.child.is_some() && !self.runs()
    }

    pub fn start(&mut self) {
        let quick = self.started.is_some_and(|t| t.elapsed() < QUICK);
        self.failures = if quick { self.failures + 1 } else { 0 };
        if self.failures > 3 {
            // Until something changes.
            self.child = None;
            return monet_recovery::log(&format!("{} ended too often and is left off", self.switch));
        }
        self.started = Some(Instant::now());
        let pid = std::process::id().to_string();
        match std::env::current_exe().and_then(|exe| Command::new(exe).args([self.switch, &pid]).spawn()) {
            Ok(child) => {
                watch(child.id(), self.ended.clone());
                self.child = Some(child);
            }
            Err(error) => monet_recovery::log(&format!("{}: {error}", self.switch)),
        }
    }

    /// For a process that has nothing to save. A message would not reach it while it starts.
    pub fn kill(&mut self) {
        if let Some(mut child) = self.release() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Looks after it no longer. It ends in its own time.
    pub fn release(&mut self) -> Option<Child> {
        self.retry();
        self.child.take()
    }

    /// Something is new, so what failed before may work now.
    pub fn retry(&mut self) {
        (self.started, self.failures) = (None, 0);
    }
}

/// Closes a window when a process has ended.
pub fn end_with(process: u32, window: isize) {
    std::thread::spawn(move || {
        wait_for_end(process);
        // SAFETY: posting to a window that is gone fails harmlessly.
        let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    });
}

/// Calls back two seconds after a process has ended, so that one that cannot start is not tried without a pause.
fn watch(process: u32, ended: Wake) {
    std::thread::spawn(move || {
        wait_for_end(process);
        std::thread::sleep(Duration::from_secs(2));
        ended();
    });
}

fn wait_for_end(process: u32) {
    // SAFETY: the handle is closed after use.
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) {
            WaitForSingleObject(process, INFINITE);
            let _ = CloseHandle(process);
        }
    }
}
