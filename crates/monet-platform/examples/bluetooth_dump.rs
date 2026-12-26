//! Prints the Bluetooth state and its changes for a few seconds, then start, idle CPU and drop times.
//! Read only. `cargo run -p monet-platform --example bluetooth_dump [seconds]`

use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use monet_platform::bluetooth::BluetoothService;
use windows::Win32::{
    Foundation::FILETIME,
    System::Threading::{GetCurrentProcess, GetProcessTimes},
};

fn cpu() -> Duration {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: four valid out pointers for this process.
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) };
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

fn main() {
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(10);
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    let service = BluetoothService::start(Arc::new(move || {
        let _ = tx.send(());
    }));
    println!("start() returned in {:?}", start.elapsed());

    let end = start + Duration::from_secs(seconds);
    let mut idle: Option<(Instant, Duration)> = None;
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        if rx.recv_timeout(left.min(Duration::from_secs(1))).is_ok() {
            println!("\n+{:?} {:#?}", start.elapsed(), service.state());
        } else if idle.is_none() && start.elapsed() > Duration::from_secs(3) {
            idle = Some((Instant::now(), cpu()));
        }
    }
    if let Some((since, used)) = idle {
        println!("\nidle: {:?} CPU in {:?}", cpu() - used, since.elapsed());
    }
    let refresh = Instant::now();
    let before = cpu();
    service.refresh();
    let woke = rx.recv_timeout(Duration::from_secs(1)).is_ok();
    println!("refresh: changed={woke}, {:?} CPU in {:?}", cpu() - before, refresh.elapsed());
    let dropping = Instant::now();
    drop(service);
    println!("drop in {:?}", dropping.elapsed());
}
