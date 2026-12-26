//! Plain text on the Windows clipboard.

use windows::Win32::{
    Foundation::{GlobalFree, HANDLE, HGLOBAL},
    System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
};

struct Open;

impl Open {
    fn new() -> Option<Self> {
        // SAFETY: paired with `CloseClipboard` in `Drop`.
        unsafe { OpenClipboard(None).ok().map(|()| Self) }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: this value exists only while the clipboard is open.
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

pub fn text() -> Option<String> {
    let _open = Open::new()?;
    // SAFETY: the clipboard owns the memory, which stays valid while it is open. The length is
    // bounded by the size of the block.
    unsafe {
        let handle = HGLOBAL(GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?.0);
        let data = GlobalLock(handle) as *const u16;
        if data.is_null() {
            return None;
        }
        let units = std::slice::from_raw_parts(data, GlobalSize(handle) / 2);
        let end = units.iter().position(|u| *u == 0).unwrap_or(units.len());
        let text = String::from_utf16_lossy(&units[..end]);
        let _ = GlobalUnlock(handle);
        Some(text)
    }
}

pub fn set_text(text: &str) {
    let Some(_open) = Open::new() else { return };
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    // SAFETY: the block is large enough for the copy. The clipboard takes ownership on success and
    // it is freed here otherwise.
    unsafe {
        if EmptyClipboard().is_err() {
            return;
        }
        let Ok(block) = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) else { return };
        let to = GlobalLock(block) as *mut u16;
        if to.is_null() {
            let _ = GlobalFree(Some(block));
            return;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), to, units.len());
        let _ = GlobalUnlock(block);
        if SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(block.0))).is_err() {
            let _ = GlobalFree(Some(block));
        }
    }
}
