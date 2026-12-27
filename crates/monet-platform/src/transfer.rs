//! Hands clipboard entries and files to other programs: over the clipboard, or by dragging.

use std::{os::windows::ffi::OsStrExt, path::PathBuf, time::Duration};

use windows::{
    Win32::{
        Foundation::{GlobalFree, HGLOBAL},
        System::{
            Com::{CoTaskMemFree, DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL},
            DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock},
            Ole::{
                CF_DIB, CF_HDROP, CF_UNICODETEXT, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, IDropSource,
                OleFlushClipboard, OleGetClipboard, OleInitialize, OleSetClipboard, OleUninitialize, ReleaseStgMedium,
            },
        },
        UI::Shell::{
            BHID_DataObject, CFSTR_FILECONTENTS, CFSTR_FILEDESCRIPTORW, CFSTR_PREFERREDDROPEFFECT, Common::ITEMIDLIST, FD_FILESIZE,
            FD_UNICODE, FILEDESCRIPTORW, FILEGROUPDESCRIPTORW, HDROP, SHCreateDataObject, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
            SHParseDisplayName,
        },
        UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW},
    },
    core::{Error, PCWSTR, Result, w},
};

use crate::{
    clipboard::{Content, dropped_files, format},
    image,
};

/// Puts it on the clipboard. `plain` leaves out the original look of a text.
/// Can take a moment for large pictures, so it runs on a thread of its own.
pub fn copy(content: Content, plain: bool) {
    put(content, plain, false, || {});
}

/// The same, and does something once it is there. Nothing when it could not be copied.
pub fn copy_then(content: Content, plain: bool, then: impl FnOnce() + Send + 'static) {
    put(content, plain, false, then);
}

/// Puts files on the clipboard to be moved. Nothing happens to them until they are pasted somewhere.
pub fn cut(files: Vec<PathBuf>) {
    put(Content::Files(files.into()), false, true, || {});
}

fn put(content: Content, plain: bool, cut: bool, then: impl FnOnce() + Send + 'static) {
    std::thread::spawn(move || {
        // SAFETY: OLE is started and ended on this thread, and the object is gone before that.
        unsafe {
            if OleInitialize(None).is_err() {
                return;
            }
            let done = data_object(&content, plain).and_then(|object| {
                if cut {
                    set(&object, format(CFSTR_PREFERREDDROPEFFECT), -1, &DROPEFFECT_MOVE.0.to_le_bytes())?;
                }
                patiently(|| OleSetClipboard(&object))?;
                // Flushing leaves copies of the data behind, so that they outlive this thread.
                patiently(|| OleFlushClipboard())
            });
            OleUninitialize();
            match done {
                Ok(()) => then(),
                Err(error) => monet_recovery::log(&format!("could not copy to the clipboard: {error}")),
            }
        }
    });
}

/// Tries again for half a second. Everybody who watches the clipboard opens it right after a change, and only one
/// program can have it open.
fn patiently(step: impl Fn() -> Result<()>) -> Result<()> {
    let mut result = step();
    for _ in 0..50 {
        if result.is_ok() {
            break;
        }
        // Whoever has it open may be waiting for data that this thread has to deliver.
        // SAFETY: handles only messages that other threads send to this one.
        let _ = unsafe { PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE) };
        std::thread::sleep(Duration::from_millis(10));
        result = step();
    }
    result
}

/// Lets the user drag it to another program. Returns when the mouse button is released, so call it from
/// `monet_ui::run_modal`. The thread needs OLE. The original files are never moved.
pub fn drag(content: &Content) {
    let effects = DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_LINK.0);
    let Ok(object) = data_object(content, false) else { return };
    // SAFETY: plain COM calls on the UI thread.
    unsafe {
        if let Content::Picture { png, .. } = content {
            let _ = add_file(&object, "Clipboard picture.png", png);
        }
        let _ = SHDoDragDrop(None, &object, None::<&IDropSource>, effects);
    }
}

/// Offers bytes as a file that does not exist on the disk. Explorer and browsers take pictures only like this.
///
/// # Safety
/// As for [`set`].
unsafe fn add_file(object: &IDataObject, name: &str, bytes: &[u8]) -> Result<()> {
    let mut file =
        FILEDESCRIPTORW { dwFlags: (FD_FILESIZE.0 | FD_UNICODE.0) as u32, nFileSizeLow: bytes.len() as u32, ..Default::default() };
    let mut units = [0u16; 260];
    name.encode_utf16().take(259).zip(&mut units).for_each(|(c, to)| *to = c);
    file.cFileName = units;
    let group = FILEGROUPDESCRIPTORW { cItems: 1, fgd: [file] };
    // SAFETY: a plain structure without padding, read as bytes.
    unsafe {
        let view = std::slice::from_raw_parts((&raw const group).cast::<u8>(), size_of_val(&group));
        set(object, format(CFSTR_FILEDESCRIPTORW), -1, view)?;
        set(object, format(CFSTR_FILECONTENTS), 0, bytes)
    }
}

fn data_object(content: &Content, plain: bool) -> Result<IDataObject> {
    // SAFETY: the shell's own data object, which takes over the blocks that it is given.
    unsafe {
        let new = || SHCreateDataObject::<_, IDataObject>(None, None, None::<&IDataObject>);
        match content {
            Content::Files(files) => files_object(files),
            Content::Text { text, html, rtf } => {
                let object = new()?;
                let units: Vec<u8> = text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
                set(&object, u32::from(CF_UNICODETEXT.0), -1, &units)?;
                for (name, bytes) in [(w!("HTML Format"), html), (w!("Rich Text Format"), rtf)] {
                    if let Some(bytes) = bytes.as_ref().filter(|_| !plain) {
                        set(&object, format(name), -1, bytes)?;
                    }
                }
                Ok(object)
            }
            Content::Picture { png, .. } => {
                let object = new()?;
                set(&object, format(w!("PNG")), -1, png)?;
                if let Some(picture) = image::load_memory(png, u32::MAX) {
                    set(&object, u32::from(CF_DIB.0), -1, &bitmap_block(&picture))?;
                }
                Ok(object)
            }
        }
    }
}

/// A `CF_DIB` block, which every program understands. Its rows go from bottom to top.
fn bitmap_block(picture: &crate::Image) -> Vec<u8> {
    let row = picture.width as usize * 4;
    let mut out = Vec::with_capacity(40 + picture.bgra.len());
    for v in [40, picture.width, picture.height, 32 << 16 | 1, 0, picture.bgra.len() as u32, 0, 0, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    picture.bgra.chunks_exact(row).rev().for_each(|r| out.extend_from_slice(r));
    out
}

/// The files that were copied last, for example in Explorer. Waits for the program that copied them, so this is not for
/// the thread of the interface.
///
/// Also says whether they were cut, and gives the number of this state of the clipboard for [`clear_after_moving`].
pub fn clipboard_files() -> (Vec<PathBuf>, bool, u32) {
    // SAFETY: OLE is started and ended here, and the object is gone before that.
    unsafe {
        if OleInitialize(None).is_err() {
            return Default::default();
        }
        let number = GetClipboardSequenceNumber();
        let found = OleGetClipboard().map(|o| (files(&o), is_cut(&o))).unwrap_or_default();
        OleUninitialize();
        (found.0, found.1, number)
    }
}

/// Cut files can be pasted once. Leaves the clipboard alone when something else was copied since.
pub fn clear_after_moving(number: u32) {
    // SAFETY: opened and closed on this thread.
    unsafe {
        if GetClipboardSequenceNumber() == number && OpenClipboard(None).is_ok() {
            let _ = EmptyClipboard();
            let _ = CloseClipboard();
        }
    }
}

fn is_cut(object: &IDataObject) -> bool {
    // SAFETY: the block is read within its size and given back.
    unsafe {
        let Ok(mut medium) = object.GetData(&block_format(format(CFSTR_PREFERREDDROPEFFECT))) else { return false };
        let block = medium.u.hGlobal;
        let data = GlobalLock(block) as *const u32;
        let effect = if !data.is_null() && GlobalSize(block) >= 4 { data.read_unaligned() } else { 0 };
        let _ = GlobalUnlock(block);
        ReleaseStgMedium(&mut medium);
        effect & DROPEFFECT_MOVE.0 != 0 && effect & DROPEFFECT_COPY.0 == 0
    }
}

/// The files in data that is dragged here or lies on the clipboard.
pub fn files(object: &IDataObject) -> Vec<PathBuf> {
    // SAFETY: the medium holds a file list, as asked for, and is given back after reading.
    unsafe {
        let Ok(mut medium) = object.GetData(&block_format(u32::from(CF_HDROP.0))) else { return vec![] };
        let files = dropped_files(HDROP(medium.u.hGlobal.0));
        ReleaseStgMedium(&mut medium);
        files
    }
}

fn block_format(format: u32) -> FORMATETC {
    FORMATETC {
        cfFormat: format as u16,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    }
}

/// # Safety
/// `object` must be a data object of the shell on this thread.
unsafe fn set(object: &IDataObject, format: u32, index: i32, bytes: &[u8]) -> Result<()> {
    // SAFETY: the block is as large as the copy. The object owns it after success; otherwise it is freed here.
    unsafe {
        let block: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1))?;
        let to = GlobalLock(block) as *mut u8;
        if to.is_null() {
            let error = Error::from_thread();
            let _ = GlobalFree(Some(block));
            return Err(error);
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
        let _ = GlobalUnlock(block);
        let kind = FORMATETC { lindex: index, ..block_format(format) };
        let medium = STGMEDIUM { tymed: TYMED_HGLOBAL.0 as u32, u: STGMEDIUM_0 { hGlobal: block }, ..Default::default() };
        object.SetData(&kind, &medium, true).inspect_err(|_| {
            let _ = GlobalFree(Some(block));
        })
    }
}

/// The object that Explorer makes for a selection, with all its formats. Files that are gone are left out.
fn files_object(files: &[PathBuf]) -> Result<IDataObject> {
    // SAFETY: every list that was made is freed below, after the array has copied it.
    unsafe {
        let mut lists: Vec<*const ITEMIDLIST> = Vec::with_capacity(files.len());
        for file in files {
            let name: Vec<u16> = file.as_os_str().encode_wide().chain([0]).collect();
            let mut list = std::ptr::null_mut();
            if SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut list, 0, None).is_ok() {
                lists.push(list);
            }
        }
        let object = if lists.is_empty() {
            Err(Error::empty())
        } else {
            SHCreateShellItemArrayFromIDLists(&lists).and_then(|a| a.BindToHandler(None, &BHID_DataObject))
        };
        lists.iter().for_each(|l| CoTaskMemFree(Some(l.cast())));
        object
    }
}
