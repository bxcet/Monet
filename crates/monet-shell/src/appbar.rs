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
        let wanted = RECT { top: monitor.bottom - height, ..monitor };
        // Nothing comes back when Explorer is busy or starting. The bar still needs a place then, and
        // the answer must not be remembered, so that the next call asks again.
        let granted = |r: RECT| r.right > r.left && r.bottom > r.top;
        data.rc = wanted;
        // SAFETY: as in `new`.
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut data);
            if !granted(data.rc) {
                return wanted;
            }
            data.rc.top = data.rc.bottom - height;
            // Setting a position notifies every bar, this one included. Without the comparison the
            // answer to that notification would cause the next one, forever.
            if data.rc != self.strip.get() {
                let place = data.rc;
                SHAppBarMessage(ABM_SETPOS, &mut data);
                if !granted(data.rc) {
                    return place;
                }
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
