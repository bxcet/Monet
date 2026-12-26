//! `brightness_dump [--write]`: what each display supports, with timings. With `--write` it also moves
//! brightness and contrast by about 3 % and puts the exact original values back.

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    thread::sleep,
    time::{Duration, Instant},
};

use monet_platform::brightness::{BrightnessService, Control, Display};
use windows::Win32::{
    Devices::Display::*,
    Foundation::{FILETIME, HANDLE, LPARAM, RECT},
    Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR},
    System::Threading::{GetCurrentProcess, GetProcessTimes},
};
use windows::core::BOOL;

type Get = unsafe fn(HANDLE, *mut u32, *mut u32, *mut u32) -> i32;
type Set = unsafe fn(HANDLE, u32) -> i32;

/// (min, current, max), straight from the monitor.
fn read(h: HANDLE, get: Get) -> Option<(u32, u32, u32)> {
    let (mut min, mut current, mut max) = (0, 0, 0);
    for _ in 0..5 {
        // SAFETY: an open monitor handle and valid out pointers.
        if unsafe { get(h, &mut min, &mut current, &mut max) } != 0 {
            return Some((min, current, max));
        }
        sleep(Duration::from_millis(50));
    }
    None
}

/// Puts the original raw value back if it is not there, also when the test panics.
struct Restore {
    handle: HANDLE,
    get: Get,
    set: Set,
    original: u32,
    name: &'static str,
}

impl Drop for Restore {
    fn drop(&mut self) {
        for _ in 0..5 {
            sleep(Duration::from_millis(100));
            match read(self.handle, self.get) {
                Some((_, now, _)) if now == self.original => {
                    println!("  {} verified at the original {now}", self.name);
                    return;
                }
                _ => {
                    println!("  {} restoring directly", self.name);
                    // SAFETY: an open monitor handle.
                    unsafe { (self.set)(self.handle, self.original) };
                }
            }
        }
        println!("  !! {} NOT restored, original was {}", self.name, self.original);
    }
}

fn handles() -> Vec<HANDLE> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        let mut physical = [PHYSICAL_MONITOR::default(); 4];
        let mut count = 0;
        // SAFETY: `list` is the Vec below; the array is at least `count` long when used.
        unsafe {
            if GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).is_ok()
                && count <= 4
                && GetPhysicalMonitorsFromHMONITOR(monitor, &mut physical[..count as usize]).is_ok()
            {
                (*(list.0 as *mut Vec<HANDLE>)).extend(physical[..count as usize].iter().map(|p| p.hPhysicalMonitor));
            }
        }
        true.into()
    }
    let mut list: Vec<HANDLE> = Vec::new();
    // SAFETY: the callback's pointer outlives the call.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize)) };
    list
}

fn cpu_time() -> Duration {
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: the pseudo handle of this process and valid out pointers.
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), &mut created, &mut exited, &mut kernel, &mut user) };
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

/// Changes one value through the service and checks it on the monitor.
fn exercise(service: &BrightnessService, id: &str, handle: HANDLE, name: &'static str, get: Get, set: Set) {
    let Some((min, original, max)) = read(handle, get) else {
        return println!("  {name}: not supported");
    };
    let step = ((max - min) * 3 / 100).max(1);
    let other = if original >= min + step { original - step } else { original + step };
    let level = |raw: u32| (raw - min) as f32 / (max - min) as f32;
    let send = |raw: u32| {
        let start = Instant::now();
        match name {
            "brightness" => service.set_brightness(id, level(raw)),
            _ => service.set_contrast(id, level(raw)),
        }
        start.elapsed()
    };
    println!("  {name}: raw {original} in {min}..{max}, trying {other}");
    let _restore = Restore { handle, get, set, original, name };
    let call = send(other);
    sleep(Duration::from_millis(600));
    println!("  setter returned in {call:?}; monitor reads {:?}", read(handle, get).map(|r| r.1));

    // A slider drag: 144 calls per second for half a second, ending on the original value.
    let mut worst = Duration::ZERO;
    for i in 0..72u32 {
        let between = if original > other { other + i % (step + 1) } else { original + i % (step + 1) };
        worst = worst.max(send(between));
        sleep(Duration::from_micros(6944));
    }
    worst = worst.max(send(original));
    sleep(Duration::from_millis(600));
    println!("  drag of 73 calls: slowest setter {worst:?}; monitor reads {:?}", read(handle, get).map(|r| r.1));
}

fn main() {
    let write = std::env::args().any(|a| a == "--write");
    let wakes = Arc::new(AtomicU32::new(0));
    let count = wakes.clone();
    let start = Instant::now();
    let service = BrightnessService::start(Arc::new(move || {
        count.fetch_add(1, Ordering::Relaxed);
    }));
    println!("start returned in {:?}", start.elapsed());
    while !service.displays().ready && start.elapsed() < Duration::from_secs(20) {
        sleep(Duration::from_millis(1));
    }
    let found = service.displays();
    println!("detection {:?}", start.elapsed());
    for d in &found.list {
        println!("{} [{:?}] brightness {:.3} contrast {:?}\n  {}", d.name, d.control, d.brightness, d.contrast, d.id);
    }
    println!("unsupported: {:?}", found.unsupported);

    let cpu = cpu_time();
    sleep(Duration::from_secs(5));
    println!("idle CPU over 5 s: {:?}", cpu_time() - cpu);

    // shortcut: pairs monitors and handles by order, so writes are tested only with one DDC display.
    let ddc: Vec<&Display> = found.list.iter().filter(|d| d.control == Control::Ddc).collect();
    let handles = handles();
    if let ([d], [handle]) = (ddc.as_slice(), handles.as_slice()) {
        for (name, get) in [("brightness", GetMonitorBrightness as Get), ("contrast", GetMonitorContrast as Get)] {
            for _ in 0..3 {
                let start = Instant::now();
                // SAFETY: an open handle and valid out pointers.
                let ok = unsafe { get(*handle, &mut 0, &mut 0, &mut 0) } != 0;
                println!("read {name}: {:?} ok={ok}", start.elapsed());
            }
        }
        if write {
            exercise(&service, &d.id, *handle, "brightness", GetMonitorBrightness, SetMonitorBrightness);
            if d.contrast.is_some() {
                exercise(&service, &d.id, *handle, "contrast", GetMonitorContrast, SetMonitorContrast);
            }
            // Time one write on its own: one step down and back.
            if let Some((min, original, _)) = read(*handle, GetMonitorBrightness)
                && original > min
            {
                let _restore =
                    Restore { handle: *handle, get: GetMonitorBrightness, set: SetMonitorBrightness, original, name: "brightness" };
                for value in [original - 1, original] {
                    let start = Instant::now();
                    // SAFETY: an open handle.
                    let ok = unsafe { SetMonitorBrightness(*handle, value) } != 0;
                    println!("write brightness {value}: {:?} ok={ok}", start.elapsed());
                    sleep(Duration::from_millis(100));
                }
            }
        }
    }
    for handle in handles {
        // SAFETY: opened by `handles`, closed once.
        let _ = unsafe { DestroyPhysicalMonitor(handle) };
    }

    let start = Instant::now();
    service.refresh();
    sleep(Duration::from_secs(2));
    let again = service.displays();
    println!("after refresh: {:?}", again.list.iter().map(|d| (&d.name, d.brightness, d.contrast)).collect::<Vec<_>>());
    println!("{} wakes, total {:?}", wakes.load(Ordering::Relaxed), start.elapsed());
    let start = Instant::now();
    drop(service);
    println!("drop {:?}", start.elapsed());
}
