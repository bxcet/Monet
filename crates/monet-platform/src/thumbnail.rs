//! Live picture of another window. The compositor draws it straight into a window of Monet, so Monet never sees
//! the pixels, and it costs nothing while it is not shown.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{
    DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail,
    DwmUnregisterThumbnail, DwmUpdateThumbnailProperties,
};

pub struct Thumbnail {
    handle: isize,
    shown: Option<(RECT, u8)>,
}

impl Thumbnail {
    /// Both are window handles. `None` when one of the windows is gone.
    pub fn new(destination: isize, source: isize) -> Option<Self> {
        // SAFETY: stale handles make the call fail.
        let handle = unsafe { DwmRegisterThumbnail(HWND(destination as _), HWND(source as _)) }.ok()?;
        Some(Self { handle, shown: None })
    }

    /// Size of the pictured window in physical pixels.
    pub fn source_size(&self) -> Option<(i32, i32)> {
        // SAFETY: the handle is valid until `drop`.
        let size = unsafe { DwmQueryThumbnailSourceSize(self.handle) }.ok()?;
        (size.cx > 0 && size.cy > 0).then_some((size.cx, size.cy))
    }

    /// `area` is in client pixels of the destination window.
    pub fn place(&mut self, area: RECT, opacity: u8) {
        if self.shown == Some((area, opacity)) {
            return;
        }
        let properties = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE,
            rcDestination: area,
            opacity,
            fVisible: true.into(),
            ..Default::default()
        };
        // SAFETY: the handle is valid until `drop`; the properties live through the call.
        if unsafe { DwmUpdateThumbnailProperties(self.handle, &properties) }.is_ok() {
            self.shown = Some((area, opacity));
        }
    }
}

impl Drop for Thumbnail {
    fn drop(&mut self) {
        // SAFETY: unregistered once. Fails harmlessly when the destination window is gone already.
        let _ = unsafe { DwmUnregisterThumbnail(self.handle) };
    }
}

/// Largest area with the shape of `source` in a box, centred. Never larger than the source itself.
pub fn fit(source: (i32, i32), area: RECT) -> RECT {
    let (w, h) = ((area.right - area.left) as f32, (area.bottom - area.top) as f32);
    let scale = (w / source.0.max(1) as f32).min(h / source.1.max(1) as f32).min(1.0);
    let (tw, th) = ((source.0 as f32 * scale).round() as i32, (source.1 as f32 * scale).round() as i32);
    let (left, top) = (area.left + (w as i32 - tw) / 2, area.top + (h as i32 - th) / 2);
    RECT { left, top, right: left + tw, bottom: top + th }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_keep_their_shape() {
        let area = RECT { left: 10, top: 20, right: 210, bottom: 120 };
        assert_eq!(fit((2000, 1000), area), area);
        assert_eq!(fit((1000, 1000), area), RECT { left: 60, top: 20, right: 160, bottom: 120 });
        // A small window is not blown up, and an empty one does not divide by zero.
        assert_eq!(fit((40, 20), area), RECT { left: 90, top: 60, right: 130, bottom: 80 });
        assert_eq!(fit((0, 0), area).right, 110);
    }
}
