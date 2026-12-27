//! Hiding the icons that Explorer shows on the desktop, and bringing them back. Goes through Explorer's own view, as "Show desktop
//! icons" in its menu does, and Explorer remembers it. So it is noted in a file that they were shown, and whoever finds that file
//! after Monet has gone shows them again.

use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::channel,
    },
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::POINT,
        System::{
            Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize},
            Variant::VARIANT,
        },
        UI::Shell::{Common::STRRET, *},
    },
    core::{IUnknown, Interface, PWSTR, Result},
};

use crate::{log, state_dir};

const STATE_FILE: &str = "icons.state";

/// COM for this thread, unless it is there already.
struct Com(bool);

impl Com {
    fn init() -> Self {
        // SAFETY: balanced in `Drop` when it succeeded.
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: balances `init`.
            unsafe { CoUninitialize() }
        }
    }
}

/// # Safety
/// The thread needs COM.
unsafe fn view() -> Result<IFolderView2> {
    // SAFETY: plain COM calls with values that outlive them.
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let (desktop, nothing, mut window) = (VARIANT::from(CSIDL_DESKTOP as i32), VARIANT::default(), 0);
        let found = windows.FindWindowSW(&desktop, &nothing, SWC_DESKTOP, &mut window, SWFO_NEEDDISPATCH)?;
        let browser: IShellBrowser = IUnknown_QueryService(&found.cast::<IUnknown>()?, &SID_STopLevelBrowser)?;
        browser.QueryActiveShellView()?.cast()
    }
}

/// Whether Explorer shows its icons on the desktop.
pub fn are_shown() -> Result<bool> {
    let _com = Com::init();
    // SAFETY: COM is there.
    unsafe { Ok(view()?.GetCurrentFolderFlags()? & FWF_NOICONS.0 as u32 == 0) }
}

/// Shows or hides them without noting how it was before.
pub fn show(on: bool) -> Result<()> {
    let _com = Com::init();
    let bit = FWF_NOICONS.0 as u32;
    // SAFETY: COM is there.
    unsafe { view()?.SetCurrentFolderFlags(bit, if on { 0 } else { bit }) }
}

fn file() -> PathBuf {
    state_dir().join(STATE_FILE)
}

/// Whether they were hidden and not brought back yet.
pub fn has_saved_state() -> bool {
    file().exists()
}

/// Hides them. Somebody who had none before is not given any afterwards.
pub fn hide() -> io::Result<()> {
    if are_shown()? {
        fs::create_dir_all(state_dir())?;
        // Before, because Monet may end in between.
        fs::File::create(file())?.sync_all()?;
        show(false)?;
        log("desktop icons of Explorer hidden");
    }
    Ok(())
}

/// Shows them again if `hide` has hidden them. Returns false, and keeps the note, when Explorer does not answer.
pub fn restore() -> bool {
    if !has_saved_state() {
        return true;
    }
    if let Err(error) = show(true) {
        log(&format!("desktop icons not restored: {error}"));
        return false;
    }
    log("desktop icons of Explorer restored");
    fs::remove_file(file()).is_ok()
}

/// What was asked for last. The lock keeps hiding and bringing back apart.
static WANTED: AtomicBool = AtomicBool::new(false);
static ORDER: Mutex<()> = Mutex::new(());

/// Hides them or brings them back on another thread, because Explorer can take a while to answer, or not be there yet.
pub fn set_hidden(hidden: bool) {
    WANTED.store(hidden, Ordering::Release);
    std::thread::spawn(|| {
        let mut problem = None;
        for _ in 0..20 {
            {
                let _one = ORDER.lock().unwrap_or_else(PoisonError::into_inner);
                if !WANTED.load(Ordering::Acquire) {
                    restore();
                    return;
                }
                match hide() {
                    Ok(()) => return,
                    Err(error) => problem = Some(error),
                }
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        log(&format!("desktop icons of Explorer not hidden: {problem:?}"));
    });
}

/// Brings them back before the process ends, and does not wait longer than this for Explorer. On a thread of its own, because
/// calls to Explorer are refused while Windows waits for an answer of this one, as it does when the user signs out.
pub fn restore_within(limit: Duration) {
    WANTED.store(false, Ordering::Release);
    if !has_saved_state() && ORDER.try_lock().is_ok() {
        return;
    }
    let (send, receive) = channel();
    std::thread::spawn(move || {
        let _one = ORDER.lock().unwrap_or_else(PoisonError::into_inner);
        restore();
        let _ = send.send(());
    });
    let _ = receive.recv_timeout(limit);
}

/// Where Explorer has its icons, in columns and rows of its grid, with the names of the files.
pub fn places() -> Result<Vec<(OsString, (f32, f32))>> {
    let _com = Com::init();
    // SAFETY: COM is there. Each list is freed after use.
    unsafe {
        let view = view()?;
        let folder: IShellFolder = view.GetFolder()?;
        let mut step = POINT::default();
        view.GetSpacing(&mut step)?;
        let mut out = vec![];
        for i in 0..view.ItemCount(SVGIO_ALLVIEW)? {
            let item = view.Item(i)?;
            let place = view.GetItemPosition(item);
            let mut name = STRRET::default();
            let mut text = PWSTR::null();
            let known =
                folder.GetDisplayNameOf(item, SHGDN_FORPARSING, &mut name).and_then(|()| StrRetToStrW(&mut name, Some(item), &mut text));
            CoTaskMemFree(Some(item.cast()));
            if known.is_err() || text.is_null() {
                continue;
            }
            let path = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0.cast()));
            if let (Ok(at), Some(file)) = (place, Path::new(&path).file_name()) {
                out.push((file.to_owned(), (at.x as f32 / step.x.max(1) as f32, at.y as f32 / step.y.max(1) as f32)));
            }
        }
        Ok(out)
    }
}
