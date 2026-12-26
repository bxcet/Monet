//! `tray_dump [seconds]`: hosts the tray, prints the icons and checks the host with an icon of its own.
//! The Windows taskbar stays as it is.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use monet_platform::tray::TrayHost;
use windows::{
    Win32::{
        Foundation::RECT,
        UI::{
            Shell::*,
            WindowsAndMessaging::{
                CreateWindowExW, DispatchMessageW, IDI_INFORMATION, LoadIconW, MSG, PM_REMOVE, PeekMessageW, WINDOW_EX_STYLE, WINDOW_STYLE,
                WM_APP,
            },
        },
    },
    core::{Result, w},
};

fn pump(time: Duration, seen: &mut Vec<(u32, usize, isize)>) {
    let until = Instant::now() + time;
    let mut msg = MSG::default();
    while Instant::now() < until {
        // SAFETY: standard message loop.
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_APP + 7 {
                seen.push((msg.message, msg.wParam.0, msg.lParam.0));
            }
            unsafe { DispatchMessageW(&msg) };
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn main() -> Result<()> {
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(3);
    let wakes = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let count = wakes.clone();
    let host = TrayHost::start(Arc::new(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }))
    .expect("host");
    let mut seen = vec![];
    pump(Duration::from_secs(seconds), &mut seen);
    for i in host.icons() {
        let size = i.image.as_ref().map(|m| (m.width, m.height));
        println!("{:<28} {:?} {:?}", i.app, size, i.tooltip);
    }
    println!("{} icons, {} wakes", host.icons().len(), wakes.load(std::sync::atomic::Ordering::Relaxed));

    // SAFETY: an own window and an own icon, both removed below.
    unsafe {
        let window =
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), w!("tray test"), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, None, None)?;
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window,
            uID: 42,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_APP + 7,
            hIcon: LoadIconW(None, IDI_INFORMATION)?,
            ..Default::default()
        };
        for (to, from) in data.szTip.iter_mut().zip("Monet test".encode_utf16()) {
            *to = from;
        }
        let since = Instant::now();
        let added = Shell_NotifyIconW(NIM_ADD, &data).as_bool();
        let took = since.elapsed();
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let version = Shell_NotifyIconW(NIM_SETVERSION, &data).as_bool();
        let own = host.icons().into_iter().find(|i| i.tooltip == "Monet test");
        println!("own icon: added={added} in {took:?}, version set={version}, seen by host={}", own.is_some());
        host.set_places(RECT { left: 1000, top: 1390, right: 1032, bottom: 1422 }, vec![]);
        let who = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: window, uID: 42, ..Default::default() };
        println!("position: {:?}", Shell_NotifyIconGetRect(&who));
        let unknown = NOTIFYICONIDENTIFIER { uID: 999, ..who };
        let since = Instant::now();
        println!("unknown icon: found={} after {:?}", Shell_NotifyIconGetRect(&unknown).is_ok(), since.elapsed());
        if let Some(own) = &own {
            host.click(own.id, monet_platform::tray::TrayClick::Right, (1010, 1400));
            pump(Duration::from_millis(100), &mut seen);
            println!("click messages: {seen:x?}");
        }
        // App bars and the auto-hide state must still reach Explorer.
        let mut bar = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
        println!("state through the host: {}", SHAppBarMessage(ABM_GETSTATE, &mut bar));
        let answer = host.step_aside(|| SHAppBarMessage(ABM_GETTASKBARPOS, &mut bar));
        println!("taskbar position with the host aside: {answer} {:?}", bar.rc);
        pump(Duration::from_millis(100), &mut seen);
        println!("host in front again: {}", Shell_NotifyIconGetRect(&who).is_ok_and(|r| r.left == 1000));
        let deleted = Shell_NotifyIconW(NIM_DELETE, &data).as_bool();
        println!("deleted={deleted}, still listed={}", host.icons().iter().any(|i| i.tooltip == "Monet test"));
        drop(host);
        // Without the host Explorer answers directly.
        println!("after the host: state {}", SHAppBarMessage(ABM_GETSTATE, &mut bar));
    }
    Ok(())
}
