//! Reserves screen space for the taskbar through the documented app bar interface.

use std::cell::Cell;

use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::Shell::{ABE_BOTTOM, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE, ABM_SETPOS, APPBARDATA, SHAppBarMessage},
};

/// A reserved strip at the bottom of one display. Dropping it gives the space back.
pub struct AppBar {
    hwnd: HWND,
    /// What Windows last granted.
    strip: Cell<RECT>,
}

impl AppBar {
    pub fn new(hwnd: HWND, callback: u32) -> Self {
        let mut data = Self::data(hwnd);
        data.uCallbackMessage = callback;
        // SAFETY: `data` is a valid, sized structure.
        unsafe { SHAppBarMessage(ABM_NEW, &mut data) };
        Self { hwnd, strip: Cell::default() }
    }

    fn data(hwnd: HWND) -> APPBARDATA {
        APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, uEdge: ABE_BOTTOM, ..Default::default() }
    }

    /// Reserves `height` pixels at the bottom of `monitor` and returns the strip. It lies above
    /// other bars on that edge, such as a visible Windows taskbar.
    pub fn reserve(&self, monitor: RECT, height: i32) -> RECT {
        let mut data = Self::data(self.hwnd);
        data.rc = RECT { top: monitor.bottom - height, ..monitor };
        // SAFETY: as in `new`.
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut data);
            data.rc.top = data.rc.bottom - height;
            // Setting a position notifies every bar, this one included. Without the comparison the
            // answer to that notification would cause the next one, forever.
            if data.rc != self.strip.get() {
                SHAppBarMessage(ABM_SETPOS, &mut data);
                self.strip.set(data.rc);
            }
        }
        data.rc
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        // SAFETY: as in `new`.
        unsafe { SHAppBarMessage(ABM_REMOVE, &mut Self::data(self.hwnd)) };
    }
}
