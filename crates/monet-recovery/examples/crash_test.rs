//! Manual end-to-end check: hides the real taskbar, then aborts after 2 s.
//! With `hang` it stays up so the emergency hotkey can be tried.
//! `monet-recovery.exe` must be copied next to this example's exe first.

use std::time::Duration;

fn main() -> std::io::Result<()> {
    monet_recovery::spawn_watchdog()?;
    let _guard = monet_recovery::TaskbarGuard::hide()?;
    let hang = std::env::args().any(|a| a == "hang");
    std::thread::sleep(Duration::from_secs(if hang { 30 } else { 2 }));
    std::process::abort();
}
