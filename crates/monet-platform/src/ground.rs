//! Windows of Monet that lie on the desktop: above its background and under all other windows.
//!
//! "Show desktop" does not hide them, but it puts the desktop itself above them. They then have to go above everything
//! for as long as that lasts. [`Watch`] tells when to look.

use std::cell::RefCell;

use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

/// Window classes of the widgets and of the icons.
const CLASSES: [&str; 2] = ["MonetCard", "MonetIcons"];

fn class(window: HWND) -> String {
    let mut name = [0u16; 32];
    // SAFETY: the buffer outlives the call.
    let length = unsafe { GetClassNameW(window, &mut name) };
    String::from_utf16_lossy(&name[..length.max(0) as usize])
}

/// Whether a window is one of those on the desktop.
pub fn is_ground(window: HWND) -> bool {
    CLASSES.contains(&&*class(window))
}

/// Whether the window with the icons of Monet is this one.
pub fn is_icons(window: HWND) -> bool {
    class(window) == CLASSES[1]
}

/// The window with the icons that belongs to a process.
pub fn icons_of(process: u32) -> Option<HWND> {
    let mut after = None;
    // SAFETY: plain queries.
    while let Ok(window) = unsafe { FindWindowExW(None, after, w!("MonetIcons"), None) } {
        let mut owner = 0;
        // SAFETY: as above, with a live pointer.
        unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) };
        if owner == process {
            return Some(window);
        }
        after = Some(window);
    }
    None
}

/// Behind which window one of those on the desktop has to be put. In front of the desktop, that is the last one of those that are
/// always on top, so that nothing of other programs is covered. Icons are always under the widgets. `None` for the very bottom or top.
pub fn put_behind(window: HWND, raised: bool) -> Option<HWND> {
    // SAFETY: plain queries. The order can change meanwhile, so the walk has an end.
    unsafe {
        let is_top = |w: HWND| GetWindowLongPtrW(w, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
        let is_icons = is_icons(window);
        if raised {
            let mut last = None;
            let mut next = GetTopWindow(None);
            for _ in 0..4000 {
                let Ok(w) = next else { break };
                if !is_top(w) {
                    break;
                }
                if w != window && (is_icons || !is_ground(w)) {
                    last = Some(w);
                }
                next = GetWindow(w, GW_HWNDNEXT);
            }
            return last;
        }
        if is_icons {
            return None;
        }
        let icons = FindWindowW(w!("MonetIcons"), None).ok().filter(|i| !is_top(*i))?;
        GetWindow(icons, GW_HWNDPREV).ok().filter(|w| *w != window)
    }
}

/// Whether the desktop lies above a window.
pub fn is_under_desktop(window: HWND) -> bool {
    // SAFETY: plain queries. The order can change meanwhile, so the walk has an end.
    unsafe {
        let shell = GetShellWindow();
        let mut above = window;
        for _ in 0..4000 {
            match GetWindow(above, GW_HWNDPREV) {
                Ok(next) if next == shell => return !shell.is_invalid(),
                Ok(next) => above = next,
                Err(_) => return false,
            }
        }
        false
    }
}

/// Whether nothing but the desktop is to be seen, because the user asked for it. Windows that always stay on top do not count.
pub fn is_desktop_in_front() -> bool {
    // SAFETY: plain queries, as above.
    unsafe {
        let shell = GetShellWindow();
        let mut next = GetTopWindow(None);
        for _ in 0..4000 {
            let Ok(window) = next else { return false };
            let top = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0;
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            if !top && IsWindowVisible(window).as_bool() && !IsIconic(window).as_bool() && cloaked == 0 && !is_ground(window) {
                return window == shell || class(window) == "WorkerW";
            }
            next = GetWindow(window, GW_HWNDNEXT);
        }
        false
    }
}

thread_local! {
    static CHANGED: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

/// Calls back when the order of the windows changed. One for each thread, which needs a message loop.
pub struct Watch([HWINEVENTHOOK; 2]);

impl Watch {
    pub fn start(changed: impl Fn() + 'static) -> Self {
        extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
            // SAFETY: plain query. Order events of windows come from the desktop window, those of their parts do not matter.
            let is_order = window == unsafe { GetDesktopWindow() } && (object == OBJID_WINDOW.0 || object == OBJID_CLIENT.0);
            if event == EVENT_SYSTEM_FOREGROUND || is_order {
                CHANGED.with_borrow(|c| c.iter().for_each(|c| c()));
            }
        }
        CHANGED.set(Some(Box::new(changed)));
        // SAFETY: the hooks run in the message loop of this thread and end in `Drop`.
        Self(
            [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_REORDER]
                .map(|event| unsafe { SetWinEventHook(event, event, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT) }),
        )
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        for hook in self.0 {
            // SAFETY: set in `start`.
            let _ = unsafe { UnhookWinEvent(hook) };
        }
        CHANGED.set(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_is_not_above_itself() {
        // SAFETY: plain query.
        let shell = unsafe { GetShellWindow() };
        assert!(!is_under_desktop(shell) && !is_ground(shell));
    }
}
