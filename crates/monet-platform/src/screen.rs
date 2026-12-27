//! Pictures of the screen, for the snipping tool: the pixels, where the windows are, and the text in a picture.

use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::{
        Foundation::{HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::*,
        },
        UI::WindowsAndMessaging::*,
    },
    core::BOOL,
};

use crate::Image;

/// The area of all displays together, in pixels. The main one starts at 0, 0, so others can lie at negative places.
pub fn area() -> RECT {
    // SAFETY: plain queries.
    unsafe {
        let (left, top) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        RECT { left, top, right: left + GetSystemMetrics(SM_CXVIRTUALSCREEN), bottom: top + GetSystemMetrics(SM_CYVIRTUALSCREEN) }
    }
}

/// What is on the screen now, opaque. Windows that do not allow it are black.
pub fn capture(area: RECT) -> Option<Image> {
    let (width, height) = (area.right - area.left, area.bottom - area.top);
    if width <= 0 || height <= 0 {
        return None;
    }
    // SAFETY: every object is released, and the pixels are copied while the bitmap exists.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // From the top down.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).ok();
        let mut picture = None;
        if let Some(bitmap) = bitmap {
            let old = SelectObject(dc, bitmap.into());
            if BitBlt(dc, 0, 0, width, height, Some(screen), area.left, area.top, SRCCOPY | CAPTUREBLT).is_ok() {
                let _ = GdiFlush();
                let mut bgra = std::slice::from_raw_parts(bits.cast::<u8>(), width as usize * height as usize * 4).to_vec();
                bgra.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
                picture = Some(Image { width: width as u32, height: height as u32, bgra });
            }
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
        }
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        picture
    }
}

/// A part of a picture. The area is kept inside.
pub fn cut(from: &Image, area: RECT) -> Image {
    let x = |v: i32| v.clamp(0, from.width as i32) as usize;
    let y = |v: i32| v.clamp(0, from.height as i32) as usize;
    let (left, right, top, bottom) = (x(area.left), x(area.right), y(area.top), y(area.bottom));
    let (width, height) = (right.saturating_sub(left), bottom.saturating_sub(top));
    let mut bgra = Vec::with_capacity(width * height * 4);
    for row in top..top + height {
        let start = (row * from.width as usize + left) * 4;
        bgra.extend_from_slice(&from.bgra[start..start + width * 4]);
    }
    Image { width: width as u32, height: height as u32, bgra }
}

/// Large squares instead of what was there. Each has the average colour, so nothing can be read back out of it.
pub fn mosaic(from: &Image, area: RECT, square: u32) -> Image {
    let mut part = cut(from, area);
    let (w, h, n) = (part.width as usize, part.height as usize, square.max(2) as usize);
    for y in (0..h).step_by(n) {
        for x in (0..w).step_by(n) {
            let (right, bottom) = ((x + n).min(w), (y + n).min(h));
            let mut sum = [0u32; 3];
            for row in y..bottom {
                for p in part.bgra[(row * w + x) * 4..(row * w + right) * 4].as_chunks::<4>().0 {
                    (0..3).for_each(|c| sum[c] += u32::from(p[c]));
                }
            }
            let count = ((right - x) * (bottom - y)) as u32;
            let color = [(sum[0] / count) as u8, (sum[1] / count) as u8, (sum[2] / count) as u8, 255];
            for row in y..bottom {
                for p in part.bgra[(row * w + x) * 4..(row * w + right) * 4].as_chunks_mut::<4>().0 {
                    *p = color;
                }
            }
        }
    }
    part
}

/// The windows that can be seen, the front one first, as large as they look.
pub fn windows() -> Vec<RECT> {
    extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the enumeration; plain queries with live pointers.
        unsafe {
            let list = &mut *(list.0 as *mut Vec<RECT>);
            let style = GetWindowLongW(window, GWL_EXSTYLE) as u32;
            let mut cloaked = 0u32;
            let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
            if !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() || cloaked != 0 || style & WS_EX_TRANSPARENT.0 != 0 {
                return BOOL(1);
            }
            let mut r = RECT::default();
            let size = size_of::<RECT>() as u32;
            if DwmGetWindowAttribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, (&raw mut r).cast(), size).is_ok()
                && r.right - r.left > 8
                && r.bottom - r.top > 8
            {
                list.push(r);
            }
        }
        BOOL(1)
    }
    let mut list: Vec<RECT> = vec![];
    // SAFETY: see `add`.
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut list as isize)) };
    list
}

/// The displays, in pixels.
pub fn displays() -> Vec<RECT> {
    extern "system" fn add(_: HMONITOR, _: HDC, area: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, and Windows passes a valid area.
        unsafe { (*(list.0 as *mut Vec<RECT>)).push(*area) };
        BOOL(1)
    }
    let mut list: Vec<RECT> = vec![];
    // SAFETY: see `add`.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize)) };
    list
}

/// Reads the text in a picture, on this computer, with the languages that Windows has installed. Takes a moment.
pub fn read_text(picture: &Image) -> Result<String, String> {
    let run = || -> windows::core::Result<Option<String>> {
        let engine = match OcrEngine::TryCreateFromUserProfileLanguages() {
            Ok(engine) => engine,
            Err(_) => OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&"en-US".into())?)?,
        };
        let most = OcrEngine::MaxImageDimension()?;
        if picture.width > most || picture.height > most {
            return Ok(None);
        }
        let writer = DataWriter::new()?;
        writer.WriteBytes(&picture.bgra)?;
        let (w, h) = (picture.width as i32, picture.height as i32);
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&writer.DetachBuffer()?, BitmapPixelFormat::Bgra8, w, h)?;
        let result = engine.RecognizeAsync(&bitmap)?.join()?;
        let mut lines = vec![];
        for line in result.Lines()? {
            lines.push(line.Text()?.to_string());
        }
        Ok(Some(lines.join("\r\n")))
    };
    match run() {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err("The picture is too large to be read. Choose a smaller part".into()),
        Err(_) => Err("Windows has no language installed that it can read in pictures".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture() -> Image {
        let bgra = (0..6 * 4).flat_map(|i| [i as u8, 0, 100, 255]).collect();
        Image { width: 6, height: 4, bgra }
    }

    #[test]
    fn parts_stay_inside() {
        let part = cut(&picture(), RECT { left: 4, top: 2, right: 99, bottom: 3 });
        assert_eq!((part.width, part.height, &part.bgra[..]), (2, 1, &[16, 0, 100, 255, 17, 0, 100, 255][..]));
        let none = cut(&picture(), RECT { left: 5, top: 9, right: 1, bottom: 12 });
        assert_eq!((none.width, none.height), (0, 0));
    }

    #[test]
    fn mosaic_has_one_colour_in_a_square() {
        let m = mosaic(&picture(), RECT { left: 0, top: 0, right: 6, bottom: 4 }, 4);
        // Columns 0 to 3 of rows with 6 pixels: the average of 0..=3, 6..=9, 12..=15 and 18..=21 is 10.5.
        assert_eq!(m.bgra[..4], [10, 0, 100, 255]);
        assert_eq!(m.bgra[..4], m.bgra[(3 * 6 + 3) * 4..][..4]);
        assert_ne!(m.bgra[..4], m.bgra[4 * 4..][..4]);
    }

    #[test]
    fn the_screen_has_displays() {
        let (all, displays) = (area(), displays());
        assert!(!displays.is_empty() && displays.iter().all(|d| d.left >= all.left && d.right <= all.right));
        if let Some(p) = capture(RECT { left: 0, top: 0, right: 20, bottom: 10 }) {
            assert_eq!((p.width, p.height, p.bgra.len(), p.bgra[3]), (20, 10, 800, 255));
        }
        windows();
    }
}
