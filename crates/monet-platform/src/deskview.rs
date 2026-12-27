//! The icons that Explorer shows on the desktop: whether they are shown, and where. Goes through Explorer's own view, which is
//! what "Show desktop icons" in its menu does too.

use std::ffi::OsString;

use windows::{
    Win32::{
        Foundation::POINT,
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree},
            Variant::VARIANT,
        },
        UI::Shell::{Common::ITEMIDLIST, *},
    },
    core::{IUnknown, Interface, Result},
};

use crate::apps::{Com, take_string};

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

/// Shows or hides them. Explorer remembers it, also after it was started again.
pub fn show(on: bool) -> Result<()> {
    let _com = Com::init();
    let bit = FWF_NOICONS.0 as u32;
    // SAFETY: COM is there.
    unsafe { view()?.SetCurrentFolderFlags(bit, if on { 0 } else { bit }) }
}

/// Where the icons are, with the names of their files, in pixels from the corner of all displays.
pub fn places() -> Result<Vec<(OsString, (i32, i32))>> {
    let _com = Com::init();
    // SAFETY: COM is there. Each list is freed after use.
    unsafe {
        let view = view()?;
        let folder: IShellFolder = view.GetFolder()?;
        let mut out = vec![];
        for i in 0..view.ItemCount(SVGIO_ALLVIEW)? {
            let item: *mut ITEMIDLIST = view.Item(i)?;
            let place: Result<POINT> = view.GetItemPosition(item);
            let mut name = Common::STRRET::default();
            let path = folder.GetDisplayNameOf(item, SHGDN_FORPARSING, &mut name).and_then(|()| {
                let mut text = windows::core::PWSTR::null();
                StrRetToStrW(&mut name, Some(item), &mut text)?;
                Ok(text)
            });
            CoTaskMemFree(Some(item.cast()));
            let file = take_string(path).and_then(|p| std::path::Path::new(&p).file_name().map(OsString::from));
            if let (Ok(at), Some(file)) = (place, file) {
                out.push((file, (at.x, at.y)));
            }
        }
        Ok(out)
    }
}
