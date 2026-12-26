//! Prints the network state for some seconds, then the CPU time used while idle. Changes nothing.
//! `cargo run -p monet-platform --example network_dump -- [seconds]`

use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use monet_platform::network::NetworkService;
use windows::Win32::{
    Foundation::FILETIME,
    System::Threading::{GetCurrentProcess, GetProcessTimes},
};

fn cpu_time() -> Duration {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: four valid out pointers for the current process.
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) };
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

fn main() {
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(5);
    let (tx, rx) = mpsc::channel();
    let began = Instant::now();
    let service = NetworkService::start(Arc::new(move || _ = tx.send(())));
    eprintln!("start() returned in {:?}", began.elapsed());
    let show = || eprintln!("{:?}: {:#?}", began.elapsed(), service.state());

    if rx.recv_timeout(Duration::from_secs(10)).is_ok() {
        show();
    }
    // Read only: asks Wi-Fi adapters, if any, for nearby networks.
    service.scan();
    let listen = |length| {
        let end = Instant::now() + length;
        while rx.recv_timeout(end.saturating_duration_since(Instant::now())).is_ok() {
            show();
        }
    };
    listen(Duration::from_secs(1));
    let before = cpu_time();
    listen(Duration::from_secs(seconds));
    eprintln!("CPU time over {seconds} idle seconds: {:?}", cpu_time() - before);

    let stop = Instant::now();
    drop(service);
    eprintln!("drop took {:?}", stop.elapsed());
}
