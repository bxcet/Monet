//! The right-click menu of Windows for files, with everything that other programs add to it.
//!
//! These additions are libraries of other programs, which Windows loads into this process. So this is used only by the
//! file manager, which is a process of its own: a fault in one of them must not take the taskbar away.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::atomic::{AtomicI32, Ordering},
};

use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::Com::{CoTaskMemFree, IBindCtx},
        UI::{
            Shell::{Common::ITEMIDLIST, *},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HSTRING, IUnknown, Interface, PCSTR, PCWSTR, PSTR, Result, w},
};

/// Commands of the menu such as "Send to" copy on threads of their own. They hold on to this for as long as they need the
/// process, which must not end before.
pub struct ProcessRef(Option<IUnknown>);

static HOLDERS: AtomicI32 = AtomicI32::new(0);

impl ProcessRef {
    /// Once in a process, on the thread of the window: some commands ask for the process, others for the thread.
    pub fn hold() -> Self {
        // SAFETY: the counter lives as long as the process.
        unsafe {
            let mut object = None;
            let _ = SHCreateThreadRef(HOLDERS.as_ptr(), &mut object);
            SHSetInstanceExplorer(object.as_ref());
            let _ = SHSetThreadRef(object.as_ref());
            Self(object)
        }
    }

    /// Gives up the own hold and says whether others still have one.
    pub fn is_held(&mut self) -> bool {
        if self.0.is_some() {
            // SAFETY: Windows does not keep the pointer after this.
            unsafe {
                SHSetInstanceExplorer(None);
                let _ = SHSetThreadRef(None);
            }
            self.0 = None;
        }
        HOLDERS.load(Ordering::Acquire) > 0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    Nothing,
    Done,
    /// The caller has to do this one, because it has the name field.
    Rename,
}

/// The menu for `items`, which are all in `folder`, or the one for the folder itself when there are none. Returns when it
/// is closed, so call it from `monet_ui::run_modal`. `at` is in screen pixels.
pub fn show(window: isize, folder: &Path, items: &[PathBuf], at: (i32, i32), extended: bool) -> Result<Chosen> {
    let window = HWND(window as _);
    let menu = context_menu(window, folder, items)?;
    // SAFETY: the menu handle is destroyed at the end, and the window handles its messages only as long as it is open.
    unsafe {
        let handle = CreatePopupMenu()?;
        let flags = CMF_NORMAL | if items.is_empty() { 0 } else { CMF_CANRENAME } | if extended { CMF_EXTENDEDVERBS } else { 0 };
        let filled = menu.QueryContextMenu(handle, 0, FIRST, 0x7FFF, flags).ok();
        let result = filled.map(|()| {
            OPEN.set(menu.cast().ok());
            let _ = SetWindowSubclass(window, Some(forward), 1, 0);
            let id = TrackPopupMenuEx(handle, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.0, at.1, window, None);
            let _ = RemoveWindowSubclass(window, Some(forward), 1);
            OPEN.set(None);
            id.0 as u32
        });
        let chosen = result.and_then(|id| if id == 0 { Ok(Chosen::Nothing) } else { choose(&menu, window, folder, id - FIRST, at) });
        let _ = DestroyMenu(handle);
        chosen
    }
}

const FIRST: u32 = 1;
/// `CMIC_MASK_UNICODE`: the texts with two bytes per character count.
const UNICODE: u32 = 0x4000;

thread_local! {
    /// Draws the entries of submenus such as "Send to", which other programs fill only when they open.
    static OPEN: RefCell<Option<IContextMenu3>> = const { RefCell::new(None) };
}

unsafe extern "system" fn forward(window: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, _: usize, _: usize) -> LRESULT {
    if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        // A copy, because the call can open another menu and come back here.
        let menu = OPEN.with_borrow(Clone::clone);
        let mut result = LRESULT(0);
        // SAFETY: the message is passed on as it came.
        if menu.is_some_and(|m| unsafe { m.HandleMenuMsg2(msg, wparam, lparam, Some(&mut result)) }.is_ok()) {
            return result;
        }
    }
    // SAFETY: the default handling of a subclassed window.
    unsafe { DefSubclassProc(window, msg, wparam, lparam) }
}

unsafe fn choose(menu: &IContextMenu, window: HWND, folder: &Path, id: u32, at: (i32, i32)) -> Result<Chosen> {
    let mut verb = [0u16; 128];
    // SAFETY: the buffer is passed with its length; this kind of string has two bytes per character.
    unsafe {
        let _ = menu.GetCommandString(id as usize, GCS_VERBW, None, PSTR(verb.as_mut_ptr().cast()), verb.len() as u32);
        let end = verb.iter().position(|c| *c == 0).unwrap_or(0);
        if String::from_utf16_lossy(&verb[..end]).eq_ignore_ascii_case("rename") {
            return Ok(Chosen::Rename);
        }
        let directory = HSTRING::from(folder);
        let info = CMINVOKECOMMANDINFOEX {
            cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
            fMask: UNICODE | CMIC_MASK_PTINVOKE,
            hwnd: window,
            // A number instead of a name, as Windows wants it for entries of a menu.
            lpVerb: PCSTR(id as usize as *const u8),
            lpVerbW: PCWSTR(id as usize as *const u16),
            lpDirectoryW: PCWSTR(directory.as_ptr()),
            nShow: SW_SHOWNORMAL.0,
            ptInvoke: POINT { x: at.0, y: at.1 },
            ..Default::default()
        };
        menu.InvokeCommand((&raw const info).cast())?;
    }
    Ok(Chosen::Done)
}

/// Runs one entry of that menu by its name, such as "properties" or "openas".
pub fn invoke(window: isize, folder: &Path, items: &[PathBuf], verb: &str) -> Result<()> {
    let window = HWND(window as _);
    let menu = context_menu(window, folder, items)?;
    let wide = HSTRING::from(verb);
    let narrow: Vec<u8> = verb.bytes().chain([0]).collect();
    let info = CMINVOKECOMMANDINFOEX {
        cbSize: size_of::<CMINVOKECOMMANDINFOEX>() as u32,
        fMask: UNICODE,
        hwnd: window,
        lpVerb: PCSTR(narrow.as_ptr()),
        lpVerbW: PCWSTR(wide.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the menu has to be filled once before a command works; all strings outlive the call.
    unsafe {
        let handle = CreatePopupMenu()?;
        let result =
            menu.QueryContextMenu(handle, 0, FIRST, 0x7FFF, CMF_NORMAL).ok().and_then(|()| menu.InvokeCommand((&raw const info).cast()));
        let _ = DestroyMenu(handle);
        result
    }
}

fn context_menu(window: HWND, folder: &Path, items: &[PathBuf]) -> Result<IContextMenu> {
    // SAFETY: every list that was made is freed below, after the menu was made from it.
    unsafe {
        if items.is_empty() {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder), None::<&IBindCtx>)?;
            let folder: IShellFolder = item.BindToHandler(None::<&IBindCtx>, &BHID_SFObject)?;
            return folder.CreateViewObject(window);
        }
        // The menu looks for all of them in the folder of the first one. In another folder it would find a file of the same name.
        if items.iter().any(|i| i.parent() != items[0].parent()) {
            return Err(Error::new(E_INVALIDARG, "These files are not all in one folder"));
        }
        let mut lists: Vec<*mut ITEMIDLIST> = Vec::with_capacity(items.len());
        let mut parse = || -> Result<IContextMenu> {
            for item in items {
                let mut list = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(item.as_path()), None::<&IBindCtx>, &mut list, 0, None)?;
                lists.push(list);
            }
            let parent: IShellFolder = SHBindToParent(lists[0], None)?;
            let children: Vec<*const ITEMIDLIST> = lists.iter().map(|l| ILFindLastID(*l).cast_const()).collect();
            parent.GetUIObjectOf(window, &children, None)
        };
        let menu = parse();
        lists.iter().for_each(|l| CoTaskMemFree(Some(l.cast_const().cast())));
        menu
    }
}

/// Opens a terminal in a folder: Windows Terminal, or PowerShell where that is not installed.
pub fn open_terminal(folder: &Path) -> Result<()> {
    let folder = HSTRING::from(folder);
    // SAFETY: all strings outlive the calls.
    unsafe {
        for program in [w!("wt.exe"), w!("powershell.exe")] {
            let arguments = if program == w!("wt.exe") { w!("-d .") } else { PCWSTR::null() };
            let done = ShellExecuteW(None, PCWSTR::null(), program, arguments, &folder, SW_SHOWNORMAL);
            if done.0 as usize > 32 {
                return Ok(());
            }
        }
    }
    Err(windows::core::Error::from_thread())
}
