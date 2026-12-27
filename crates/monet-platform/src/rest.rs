//! When something that only looks nice should stop: nobody sees it, or something else needs the computer.

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{CombineRgn, CreateRectRgnIndirect, DeleteObject, HRGN, NULLREGION, RGN_DIFF, SetRectRgn},
        },
        System::{
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            StationsAndDesktops::{CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_SWITCHDESKTOP, OpenInputDesktop},
        },
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::BOOL,
};

/// The battery saver is on, the computer is locked, or a game or a film has the whole screen.
pub fn is_wanted() -> bool {
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: plain queries. The desktop is closed after use.
    unsafe {
        if GetSystemPowerStatus(&mut power).is_ok() && power.SystemStatusFlag == 1 {
            return true;
        }
        let state = SHQueryUserNotificationState();
        if state.is_ok_and(|s| matches!(s, QUNS_NOT_PRESENT | QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)) {
            return true;
        }
        // The desktop of the lock screen belongs to somebody else.
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_SWITCHDESKTOP) {
            Ok(desktop) => {
                let _ = CloseDesktop(desktop);
                false
            }
            Err(_) => true,
        }
    }
}

/// Whether windows hide all of this area of the screen, one alone or several together.
pub fn is_covered(area: RECT) -> bool {
    struct Search {
        left: HRGN,
        part: HRGN,
        empty: bool,
    }
    extern "system" fn look(window: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the search below, which outlives the enumeration; the rest are plain queries.
        unsafe {
            let search = &mut *(data.0 as *mut Search);
            let style = WINDOW_EX_STYLE(GetWindowLongPtrW(window, GWL_EXSTYLE) as u32);
            // Transparent ones may show what is under them.
            if !IsWindowVisible(window).as_bool()
                || IsIconic(window).as_bool()
                || style.contains(WS_EX_LAYERED)
                || style.contains(WS_EX_TRANSPARENT)
            {
                return true.into();
            }
            if window == GetShellWindow() {
                return false.into();
            }
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            let mut frame = RECT::default();
            let bounds = DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut frame).cast(), size_of::<RECT>() as u32);
            if cloaked != 0 || bounds.is_err() {
                return true.into();
            }
            let _ = SetRectRgn(search.part, frame.left, frame.top, frame.right, frame.bottom);
            search.empty = CombineRgn(Some(search.left), Some(search.left), Some(search.part), RGN_DIFF) == NULLREGION;
            (!search.empty).into()
        }
    }
    // SAFETY: both regions are deleted below.
    unsafe {
        let mut search = Search { left: CreateRectRgnIndirect(&area), part: CreateRectRgnIndirect(&area), empty: false };
        // An error only says that the search ended early.
        let _ = EnumWindows(Some(look), LPARAM(&raw mut search as isize));
        let _ = DeleteObject(search.left.into());
        let _ = DeleteObject(search.part.into());
        search.empty
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_beside_all_displays_is_not_covered() {
        assert!(!is_covered(RECT { left: -30_000, top: -30_000, right: -29_000, bottom: -29_000 }));
    }
}
