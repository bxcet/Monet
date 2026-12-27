//! Plain text and pictures on the Windows clipboard.

use windows::Win32::{
    Foundation::{GlobalFree, HANDLE, HGLOBAL},
    Graphics::Gdi::BITMAPINFOHEADER,
    System::{
        DataExchange::*,
        Memory::*,
        Ole::{CF_DIB, CF_UNICODETEXT},
    },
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

/// A picture without transparent parts, as pixels from the top down and as the same picture in a PNG file. Returns whether it is there.
pub fn set_picture(width: u32, height: u32, bgra: &[u8], png: &[u8]) -> bool {
    let row = width as usize * 4;
    if row == 0 || bgra.len() != row * height as usize {
        return false;
    }
    let head = BITMAPINFOHEADER {
        biSize: size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width as i32,
        biHeight: height as i32,
        biPlanes: 1,
        biBitCount: 32,
        biSizeImage: bgra.len() as u32,
        ..Default::default()
    };
    let mut dib = Vec::with_capacity(size_of_val(&head) + bgra.len());
    // SAFETY: a plain structure without gaps, read as bytes.
    dib.extend_from_slice(unsafe { std::slice::from_raw_parts((&raw const head).cast::<u8>(), size_of_val(&head)) });
    // The last row comes first in this format.
    bgra.chunks_exact(row).rev().for_each(|r| dib.extend_from_slice(r));
    // Another program may be reading it at this moment.
    let Some(_open) = (0..10).find_map(|i| {
        std::thread::sleep(std::time::Duration::from_millis(i * 10));
        Open::new()
    }) else {
        return false;
    };
    // SAFETY: the clipboard is open.
    unsafe {
        if EmptyClipboard().is_err() {
            return false;
        }
        // Programs take the first one that they know, and PNG has no doubt about its colours.
        let format = RegisterClipboardFormatW(windows::core::w!("PNG"));
        put(format, png);
        put(u32::from(CF_DIB.0), &dib)
    }
}

/// # Safety
/// The clipboard has to be open.
unsafe fn put(format: u32, data: &[u8]) -> bool {
    // SAFETY: the block is large enough for the copy. The clipboard takes ownership on success and it is freed here otherwise.
    unsafe {
        let Ok(block) = GlobalAlloc(GMEM_MOVEABLE, data.len()) else { return false };
        let to = GlobalLock(block) as *mut u8;
        if !to.is_null() {
            std::ptr::copy_nonoverlapping(data.as_ptr(), to, data.len());
            let _ = GlobalUnlock(block);
            if SetClipboardData(format, Some(HANDLE(block.0))).is_ok() {
                return true;
            }
        }
        let _ = GlobalFree(Some(block));
        false
    }
}
