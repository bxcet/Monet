//! Read-only check of apps, pins, icons and window tracking against this machine.
//! activate/minimise/close are only used on windows the example creates itself (`--uwp` adds a
//! Calculator).

use std::sync::Arc;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use monet_platform::apps;
use monet_platform::icons::{IconLoader, IconSource, load};
use monet_platform::windows_list::{self, WindowList, WindowTracker, resolve_app_id};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

const WM_APP_TITLE: u32 = WM_APP + 1;

unsafe extern "system" fn helper_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_APP => {
            let info = FLASHWINFO { cbSize: size_of::<FLASHWINFO>() as u32, hwnd: window, dwFlags: FLASHW_TRAY, uCount: 3, dwTimeout: 0 };
            let _ = unsafe { FlashWindowEx(&info) };
            LRESULT(0)
        }
        WM_APP_TITLE => {
            let _ = unsafe { SetWindowTextW(window, w!("Monet helper renamed")) };
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// A small window on its own thread, shown without taking focus.
fn helper() -> (isize, std::thread::JoinHandle<()>) {
    let (send, receive) = mpsc::channel();
    let thread = std::thread::spawn(move || unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(helper_proc), lpszClassName: w!("MonetDumpHelper"), ..Default::default() };
        RegisterClassW(&class);
        let window = CreateWindowExW(
            WS_EX_APPWINDOW,
            class.lpszClassName,
            w!("Monet helper"),
            WS_OVERLAPPEDWINDOW,
            40,
            40,
            320,
            200,
            None,
            None,
            None,
            None,
        )
        .expect("helper window");
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
        send.send(window.0 as isize).unwrap();
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    });
    (receive.recv().unwrap(), thread)
}

/// Longest side of the visible area of a square icon.
fn span(bgra: &[u8], size: usize) -> usize {
    let (mut min, mut max, mut top, mut bottom) = (size, 0, size, 0);
    for (i, _) in bgra.as_chunks::<4>().0.iter().enumerate().filter(|(_, p)| p[3] >= 8) {
        (min, max) = (min.min(i % size), max.max(i % size + 1));
        (top, bottom) = (top.min(i / size), bottom.max(i / size + 1));
    }
    max.saturating_sub(min).max(bottom.saturating_sub(top))
}

fn main() {
    let start = Instant::now();
    let installed = apps::installed();
    let targets = installed.iter().filter(|a| a.target.is_some()).count();
    println!("apps: {} ({targets} with target) in {:?}", installed.len(), start.elapsed());
    for app in installed.iter().take(5) {
        println!("  {} | {} | {:?}", app.name, app.id, app.target);
    }
    let start = Instant::now();
    let pins = apps::taskbar_pins(&installed);
    println!("pins in {:?}: {pins:?}", start.elapsed());

    let (mut failed, mut times, mut fill) = (Vec::new(), Vec::new(), [0usize; 3]);
    for app in &installed {
        let start = Instant::now();
        let image = load(&IconSource::App(app.id.clone()), 48);
        times.push(start.elapsed());
        match image {
            Some(image) => {
                assert!(image.bgra.as_chunks::<4>().0.iter().all(|p| p[..3].iter().all(|&c| c <= p[3])), "{}", app.name);
                let span = span(&image.bgra, 48);
                fill[if span >= 44 {
                    0
                } else if span >= 32 {
                    1
                } else {
                    2
                }] += 1;
            }
            None => failed.push(app.name.clone()),
        }
    }
    times.sort();
    println!(
        "icons 48px: {}/{} loaded, median {:?}, p95 {:?}, worst {:?}; span >=44px {}, 32-43px {}, <32px {}; failed {failed:?}",
        installed.len() - failed.len(),
        installed.len(),
        times.get(times.len() / 2),
        times.get(times.len() * 95 / 100),
        times.last(),
        fill[0],
        fill[1],
        fill[2]
    );

    let (woke, wakes) = mpsc::channel();
    let loader = IconLoader::start(Arc::new(move || {
        let _ = woke.send(());
    }));
    for app in installed.iter().take(20).chain(installed.iter().take(20)) {
        loader.request(IconSource::App(app.id.clone()), 32);
    }
    let start = Instant::now();
    let mut ready = 0;
    while ready < 20 && wakes.recv_timeout(Duration::from_secs(5)).is_ok() {
        ready += loader.take_ready().len();
    }
    std::thread::sleep(Duration::from_millis(200));
    ready += loader.take_ready().len();
    println!("loader: {ready} results for 40 requests of 20 icons in {:?}", start.elapsed());
    drop(loader);

    let (woke, wakes) = mpsc::channel();
    let start = Instant::now();
    let tracker = WindowTracker::start(Arc::new(move || {
        let _ = woke.send(Instant::now());
    }));
    println!("tracker started in {:?}", start.elapsed());
    let list = tracker.snapshot();
    let mut resolved = 0;
    for window in &list.windows {
        let id = resolve_app_id(window, &installed);
        resolved += id.is_some() as usize;
        let start = Instant::now();
        let icon = load(&IconSource::Window(window.hwnd), 32).is_some();
        println!(
            "  {} | {:.40} | {} -> {:?} | min={} icon={icon} {:?}",
            window.exe.file_name().unwrap_or_default().to_string_lossy(),
            window.title,
            window.app_id,
            id,
            window.minimized,
            start.elapsed()
        );
    }
    println!(
        "windows: {} ({resolved} resolved), foreground {:?}, fullscreen {:?}",
        list.windows.len(),
        list.foreground,
        list.fullscreen_monitor
    );

    // Latency from an action on the helper to the wake that reports it.
    let expect = |what: &str, action: &dyn Fn(), seen: &dyn Fn(&WindowList) -> bool| {
        while wakes.try_recv().is_ok() {}
        let start = Instant::now();
        action();
        while let Ok(at) = wakes.recv_timeout(Duration::from_millis(600)) {
            if seen(&tracker.snapshot()) {
                println!("  {what}: {:?}", at.saturating_duration_since(start));
                return;
            }
        }
        println!("  {what}: NOT SEEN");
    };
    while wakes.try_recv().is_ok() {}
    let start = Instant::now();
    let (hwnd, thread) = helper();
    let find = |l: &WindowList| l.windows.iter().find(|w| w.hwnd == hwnd).cloned();
    while find(&tracker.snapshot()).is_none() && wakes.recv_timeout(Duration::from_millis(600)).is_ok() {}
    println!("  created (seen={}): {:?}", find(&tracker.snapshot()).is_some(), start.elapsed());
    let post = |message| {
        let _ = unsafe { PostMessageW(Some(HWND(hwnd as *mut _)), message, WPARAM(0), LPARAM(0)) };
    };
    expect("title change", &|| post(WM_APP_TITLE), &|l| find(l).is_some_and(|w| w.title.ends_with("renamed")));
    expect("flash -> attention", &|| post(WM_APP), &|l| find(l).is_some_and(|w| w.attention));
    expect("minimize", &|| windows_list::minimize(hwnd), &|l| find(l).is_some_and(|w| w.minimized));
    expect("activate (restore)", &|| windows_list::activate(hwnd), &|l| find(l).is_some_and(|w| !w.minimized));
    println!("  foreground is helper: {}", tracker.snapshot().foreground == Some(hwnd));
    expect("close", &|| windows_list::close(hwnd), &|l| find(l).is_none());
    let _ = thread.join();
    // Opt-in because it opens a window: a UWP round trip on a Calculator this run starts itself.
    let calc = installed.iter().find(|a| a.name == "Calculator" && !list.windows.iter().any(|w| w.app_id == a.id));
    if std::env::args().any(|a| a == "--uwp")
        && let Some(calc) = calc
    {
        while wakes.try_recv().is_ok() {}
        let is = |w: &windows_list::OpenWindow| w.app_id == calc.id;
        let start = Instant::now();
        apps::launch(&calc.id).unwrap();
        while !tracker.snapshot().windows.iter().any(is) && wakes.recv_timeout(Duration::from_secs(5)).is_ok() {}
        println!("calc launched -> seen {:?}", start.elapsed());
        std::thread::sleep(Duration::from_millis(1500));
        let get = || tracker.snapshot().windows.iter().find(|w| is(w)).cloned();
        if let Some(w) = get() {
            println!("  {w:?}\n  icon={}", load(&IconSource::Window(w.hwnd), 32).is_some());
            windows_list::minimize(w.hwnd);
            std::thread::sleep(Duration::from_millis(1500));
            println!("  after minimize: {:?}", get());
            windows_list::activate(w.hwnd);
            std::thread::sleep(Duration::from_millis(800));
            println!("  after activate: {:?}", get().map(|w| w.minimized));
            windows_list::close(w.hwnd);
            std::thread::sleep(Duration::from_millis(1500));
            println!("  after close: {:?}", get());
        }
    }
    let start = Instant::now();
    drop(tracker);
    println!("tracker stopped in {:?}", start.elapsed());
}
