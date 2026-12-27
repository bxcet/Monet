//! Tests the clipboard history against real Windows calls, without touching the clipboard of the user: it moves
//! itself to a window station of its own first, which has a clipboard of its own.
//! `cargo run -p monet-platform --example clipboard_test`

use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use monet_platform::{
    Image,
    clipboard::{ClipboardService, Content, Entry, Rules},
    image, transfer,
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HGLOBAL, HWND},
        System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT, StationsAndDesktops::*},
        UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE, MSG, PM_NOREMOVE, PeekMessageW, WINDOW_EX_STYLE, WINDOW_STYLE},
    },
    core::{PCWSTR, w},
};

/// What this test copies as plain text.
const OWN: [&str; 7] = ["plain words", "secret", "allowed", "4111 1111 1111 1111", "rich", "while paused", "from an excluded program"];

/// The text on the clipboard.
fn current_text() -> Option<String> {
    // SAFETY: the clipboard owns the memory, which stays valid while it is open.
    unsafe {
        OpenClipboard(None).ok()?;
        let text = GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok().and_then(|h| {
            let block = HGLOBAL(h.0);
            let units = std::slice::from_raw_parts(GlobalLock(block) as *const u16, GlobalSize(block) / 2);
            let text = String::from_utf16_lossy(units.split(|u| *u == 0).next()?);
            let _ = GlobalUnlock(block);
            Some(text)
        });
        let _ = CloseClipboard();
        text
    }
}

/// Copies as another program would, with extra formats.
fn copy_raw(owner: HWND, blocks: &[(u32, &[u8])]) {
    // SAFETY: the clipboard takes over each block.
    unsafe {
        OpenClipboard(Some(owner)).unwrap();
        EmptyClipboard().unwrap();
        for (format, bytes) in blocks {
            let block = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len()).unwrap();
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(block).cast(), bytes.len());
            let _ = GlobalUnlock(block);
            SetClipboardData(*format, Some(HANDLE(block.0))).unwrap();
        }
        CloseClipboard().unwrap();
    }
}

/// The picture as a `.bmp` file, with rows from top to bottom.
fn bitmap_file(p: &Image) -> Vec<u8> {
    let size = 54 + p.bgra.len() as u32;
    let numbers = [size, 0, 54, 40, p.width, (p.height as i32).wrapping_neg() as u32, 32 << 16 | 1, 0, 0, 0, 0, 0, 0];
    [&b"BM"[..], &numbers.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>(), &p.bgra].concat()
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn describe(e: &Entry) -> String {
    match &e.content {
        Content::Text { text, html, rtf } => format!("text {text:?} html={} rtf={}", html.is_some(), rtf.is_some()),
        Content::Picture { png, width, height, .. } => format!("picture {width}x{height}, {} bytes", png.len()),
        Content::Files(f) => format!("files {f:?}"),
    }
}

fn main() {
    // SAFETY: before any window or thread of this process exists.
    unsafe {
        let own = CreateWindowStationW(PCWSTR::null(), 0, 0x37F, None).expect("window station");
        SetProcessWindowStation(own).expect("moving there");
        let desktop = CreateDesktopW(w!("test"), PCWSTR::null(), None, DESKTOP_CONTROL_FLAGS(0), 0x1FF, None).expect("desktop");
        SetThreadDesktop(desktop).expect("moving to the desktop");
        let mut name = [0u16; 64];
        GetUserObjectInformationW(HANDLE(own.0), UOI_NAME, Some(name.as_mut_ptr().cast()), size_of_val(&name) as u32, None).unwrap();
        let name = String::from_utf16_lossy(&name);
        assert!(!name.starts_with("WinSta0"), "this is the desktop of the user: stopped before writing");
        // Windows hands out the same station again within a session, so a run that was stopped leaves its last copy.
        let left = current_text();
        assert!(CountClipboardFormats() == 0 || left.as_deref().is_some_and(|t| OWN.contains(&t)), "not ours: stopped before writing");
    }
    let unicode = u32::from(CF_UNICODETEXT.0);
    // SAFETY: a system class, never shown.
    let owner = unsafe {
        CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None)
    }
    .unwrap();
    let copy_raw = |blocks: &[(u32, &[u8])]| copy_raw(owner, blocks);
    // SAFETY: constant names.
    let format = |name| unsafe { RegisterClipboardFormatW(name) };
    let rules = Rules { size: 10, keep_hours: 24, paused: false, excluded: vec![], skip_secrets: true };
    let (tx, rx) = mpsc::channel();
    let service = ClipboardService::start(rules.clone(), Arc::new(move || _ = tx.send(())));
    // An own copy arrives twice: when it is set, and when its data is left behind for the time after.
    let changed = || {
        let wait = |ms: u64| {
            let end = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < end {
                // Whoever copies next asks the window of the last owner first, so it has to answer.
                // SAFETY: only messages that others send are handled here.
                unsafe {
                    let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                }
                if rx.recv_timeout(Duration::from_millis(10)).is_ok() {
                    return true;
                }
            }
            false
        };
        let first = wait(900);
        while wait(250) {}
        first
    };
    let expect = |what: &str, wanted: bool| {
        let got = changed();
        let first = service.entries().first().map(describe).unwrap_or_default();
        println!("{} {what}: {}", if got == wanted { "ok  " } else { "FAIL" }, if got { &first } else { "nothing recorded" });
    };

    copy_raw(&[(unicode, &utf16("plain words"))]);
    expect("text", true);
    let own_exe = service.entries()[0].app.clone();
    println!("     copied by {:?}", own_exe.and_then(|a| a.file_name().map(|n| n.to_owned())));
    copy_raw(&[(unicode, &utf16("secret")), (format(w!("ExcludeClipboardContentFromMonitorProcessing")), &[1])]);
    expect("marked: exclude from monitors", false);
    copy_raw(&[(unicode, &utf16("secret")), (format(w!("CanIncludeInClipboardHistory")), &[0; 4])]);
    expect("marked: not for the history", false);
    copy_raw(&[(unicode, &utf16("allowed")), (format(w!("CanIncludeInClipboardHistory")), &[1, 0, 0, 0])]);
    expect("marked: allowed in the history", true);
    copy_raw(&[(unicode, &utf16("4111 1111 1111 1111"))]);
    expect("card number", false);

    let html: Arc<[u8]> = b"Version:0.9\r\nStartHTML:0000000000\r\n<b>rich</b>\0"[..].into();
    transfer::copy(Content::Text { text: "rich".into(), html: Some(html.clone()), rtf: None }, false);
    expect("own copy with its look", true);
    let same = matches!(&service.entries()[0].content, Content::Text { html: Some(h), .. } if h.starts_with(&html[..html.len() - 1]));
    println!("{} its look came back unchanged", if same { "ok  " } else { "FAIL" });
    transfer::copy(Content::Text { text: "rich".into(), html: Some(html), rtf: None }, true);
    expect("the same as plain text", true);

    // Another program that keeps the clipboard open for a moment, as they all do after a change.
    let (opened, wait) = mpsc::channel();
    let busy = std::thread::spawn(move || {
        // SAFETY: opened and closed on this thread.
        unsafe {
            OpenClipboard(None).unwrap();
            opened.send(()).unwrap();
            std::thread::sleep(Duration::from_millis(250));
            CloseClipboard().unwrap();
        }
    });
    wait.recv().unwrap();
    transfer::copy(Content::Text { text: "allowed".into(), html: None, rtf: None }, false);
    expect("a copy while the clipboard is busy", true);
    busy.join().unwrap();

    let file = std::env::temp_dir().join("monet clipboard test.txt");
    std::fs::write(&file, "x").unwrap();
    transfer::copy(Content::Files([file.clone(), "C:\\not there".into()].into()), false);
    expect("a file, and one that is gone", true);
    std::fs::remove_file(&file).unwrap();

    let pixels: Vec<u8> = (0..64 * 48).flat_map(|i| [i as u8, (i / 64 * 5) as u8, 200, 255]).collect();
    let source = Image { width: 64, height: 48, bgra: pixels };
    let png = image::to_png(&bitmap_file(&source)).unwrap();
    transfer::copy(Content::Picture { png: png.into(), width: 64, height: 48, preview: Arc::new(source.clone()) }, false);
    expect("a picture", true);
    let same = matches!(&service.entries()[0].content, Content::Picture { preview, .. } if preview.bgra == source.bgra);
    println!("{} its pixels came back unchanged", if same { "ok  " } else { "FAIL" });
    // The block that programs without PNG support get.
    // SAFETY: plain query.
    println!("{} it is there as a bitmap too", if unsafe { IsClipboardFormatAvailable(8) }.is_ok() { "ok  " } else { "FAIL" });

    service.set_rules(Rules { paused: true, ..rules.clone() });
    changed();
    copy_raw(&[(unicode, &utf16("while paused"))]);
    expect("paused", false);
    let exe = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
    service.set_rules(Rules { excluded: vec![exe], ..rules.clone() });
    changed();
    copy_raw(&[(unicode, &utf16("from an excluded program"))]);
    expect("excluded program", false);
    service.set_rules(Rules { size: 2, ..rules });
    changed();
    // More than everything together may take: 4300 x 4300 pixels of noise do not get smaller as PNG.
    let mut seed = 1u32;
    let noise: Vec<u8> = (0..4300 * 4300u32)
        .flat_map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [_, a, b, c] = seed.to_le_bytes();
            [a, b, c, 255]
        })
        .collect();
    let mut dib = bitmap_file(&Image { width: 4300, height: 4300, bgra: noise })[14..].to_vec();
    dib.truncate(40 + 4300 * 4300 * 4);
    let before = service.entries().len();
    copy_raw(&[(8, &dib)]);
    expect("a picture that is too large", false);
    println!("{} the others are still there", if service.entries().len() == before { "ok  " } else { "FAIL" });
    println!("{} smaller size keeps {}", if service.entries().len() == 2 { "ok  " } else { "FAIL" }, service.entries().len());
    let first = service.entries()[0].id;
    service.set_pinned(first, true);
    service.clear();
    println!("{} clearing keeps the pinned one", if service.entries().iter().map(|e| e.id).eq([first]) { "ok  " } else { "FAIL" });
    copy_raw(&[]);
    cut_and_paste();
}

/// Files that are cut are to be moved, once.
fn cut_and_paste() {
    let check = |what: &str, good: bool| println!("{} {what}", if good { "ok  " } else { "FAIL" });
    // This thread owned the clipboard last, so Windows waits for its window when others open it.
    let answer = || {
        // SAFETY: plain call.
        let _ = unsafe { PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE) };
        std::thread::sleep(Duration::from_millis(5));
    };
    let settle = || (0..80).for_each(|_| answer());
    // On a thread of its own, as in the program.
    let read = || {
        let thread = std::thread::spawn(transfer::clipboard_files);
        while !thread.is_finished() {
            answer();
        }
        thread.join().unwrap()
    };
    let files: Vec<std::path::PathBuf> = std::env::current_exe().unwrap().ancestors().take(2).map(Into::into).collect();
    transfer::copy(Content::Files(files.clone().into()), false);
    settle();
    let (found, cut, _) = read();
    check("copied files come back in order, to be copied", found == files && !cut);
    transfer::cut(files.clone());
    settle();
    let (found, cut, number) = read();
    check("cut files come back, to be moved", found == files && cut);
    transfer::copy(Content::Files(files[..1].to_vec().into()), false);
    settle();
    transfer::clear_after_moving(number);
    check("something copied since stays", read().0.len() == 1);
    transfer::cut(files);
    settle();
    transfer::clear_after_moving(read().2);
    check("cut files are gone after moving", read().0.is_empty());
}
