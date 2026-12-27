//! App, file and window icons as premultiplied BGRA.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAP, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, GetObjectW, HBITMAP, ReleaseDC,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY};
use windows::Win32::UI::WindowsAndMessaging::{
    GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, GetIconInfo, HICON, ICON_BIG, ICON_SMALL2, ICONINFO, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    WM_GETICON,
};
use windows::core::HSTRING;

use crate::apps::Com;
use crate::{Image, Wake};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconSource {
    App(String),
    Path(PathBuf),
    /// What is in a file: a small picture of it, or nothing.
    Thumbnail(PathBuf),
    Window(isize),
    /// A picture that stands for something else, such as one of an icon pack.
    Picture(PathBuf),
}

const MAX_UPSCALE: f32 = 1.35;
/// Alpha below this is shadow or anti-aliasing noise and does not count as content when cropping.
const VISIBLE: u8 = 8;

pub fn load(source: &IconSource, size_px: u32) -> Option<Image> {
    if size_px == 0 {
        return None;
    }
    if let IconSource::Path(path) = source
        && path.extension().is_some_and(|e| e.eq_ignore_ascii_case("url"))
    {
        return url_icon(path, size_px);
    }
    let _com = Com::init();
    match source {
        IconSource::App(id) => shell_icon(&HSTRING::from(format!(r"shell:AppsFolder\{id}")), size_px),
        IconSource::Path(path) => shell_icon(&HSTRING::from(path.as_path()), size_px),
        IconSource::Thumbnail(path) => thumbnail(&HSTRING::from(path.as_path()), size_px),
        IconSource::Window(hwnd) => window_icon(*hwnd, size_px),
        IconSource::Picture(path) => Some(fit(&crate::image::load_file(path, size_px)?, size_px, 1.0)),
    }
}

/// The next size icons are commonly authored at, so that we do the final downscale ourselves. Small
/// requests stop at 48: the shell draws a frame around a classic icon that has nothing larger.
fn request_size(size_px: u32) -> u32 {
    let next = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256].into_iter().find(|&s| s > size_px);
    let next = next.unwrap_or(size_px.min(512));
    if size_px <= 48 { next.min(48) } else { next }
}

/// Windows gives the icon of an internet shortcut only to a thread with an apartment of its own. Others get an empty page.
fn url_icon(path: &Path, size_px: u32) -> Option<Image> {
    std::thread::scope(|s| {
        let work = || {
            // SAFETY: balanced below, on a thread that is new.
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.ok().ok()?;
            let image = shell_icon(&HSTRING::from(path), size_px);
            // SAFETY: as above.
            unsafe { CoUninitialize() };
            image
        };
        s.spawn(work).join().ok().flatten()
    })
}

fn shell_icon(name: &HSTRING, size_px: u32) -> Option<Image> {
    let request = request_size(size_px) as i32;
    // SAFETY: the bitmap returned by GetImage is ours to delete.
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(name, None).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: request, cy: request }, SIIGBF_ICONONLY).ok()?;
        let image = pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        Some(fit(&premultiplied(image?)?, size_px, size_px as f32 / request as f32))
    }
}

/// In a square, with its own shape. Never made larger than it is.
fn thumbnail(name: &HSTRING, size_px: u32) -> Option<Image> {
    // SAFETY: the bitmap returned by GetImage is ours to delete.
    unsafe {
        let factory: IShellItemImageFactory = SHCreateItemFromParsingName(name, None).ok()?;
        let size = SIZE { cx: size_px as i32, cy: size_px as i32 };
        let bitmap = factory.GetImage(size, SIIGBF_THUMBNAILONLY).ok()?;
        let image = pixels(bitmap);
        let _ = DeleteObject(bitmap.into());
        let image = opaque_or_premultiplied(image?)?;
        if image.width.max(image.height) > size_px {
            return Some(fit(&image, size_px, 1.0));
        }
        let mut out = vec![0; (size_px * size_px * 4) as usize];
        let (left, top) = (((size_px - image.width) / 2 * 4) as usize, (size_px - image.height) / 2);
        let row = (image.width * 4) as usize;
        for (y, line) in image.bgra.chunks_exact(row).enumerate() {
            let at = (top as usize + y) * (size_px * 4) as usize + left;
            out[at..at + row].copy_from_slice(line);
        }
        Some(Image { width: size_px, height: size_px, bgra: out })
    }
}

/// Pictures without transparency often come with an empty alpha channel.
fn opaque_or_premultiplied(mut image: Image) -> Option<Image> {
    if image.bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        image.bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
        return Some(image);
    }
    premultiplied(image)
}

fn window_icon(hwnd: isize, size_px: u32) -> Option<Image> {
    let window = HWND(hwnd as *mut _);
    // A UWP frame only offers a generic icon; its app has the real one.
    if crate::windows_list::is_frame_host(window)
        && let Some(id) = crate::windows_list::window_aumid(window)
    {
        return load(&IconSource::App(id), size_px);
    }
    handle_icon(window)
        .and_then(icon_pixels)
        .map(|image| fit(&image, size_px, 1.0))
        .or_else(|| load(&IconSource::Path(crate::windows_list::window_exe(window)?), size_px))
}

fn handle_icon(window: HWND) -> Option<HICON> {
    let ask = |which: u32| {
        let mut result = 0usize;
        // SAFETY: WM_GETICON carries no pointers; the timeout covers hung windows.
        unsafe {
            SendMessageTimeoutW(window, WM_GETICON, WPARAM(which as usize), LPARAM(0), SMTO_ABORTIFHUNG, 100, Some(&mut result));
        }
        result
    };
    let mut icon = ask(ICON_BIG);
    for index in [GCLP_HICON, GCLP_HICONSM] {
        if icon == 0 {
            icon = unsafe { GetClassLongPtrW(window, index) };
        }
    }
    if icon == 0 {
        icon = ask(ICON_SMALL2);
    }
    (icon != 0).then_some(HICON(icon as *mut _))
}

pub(crate) fn icon_pixels(icon: HICON) -> Option<Image> {
    let mut info = ICONINFO::default();
    // SAFETY: GetIconInfo hands us copies of both bitmaps, deleted below. The icon stays its owner's.
    unsafe {
        GetIconInfo(icon, &mut info).ok()?;
        let color = pixels(info.hbmColor);
        let mask = pixels(info.hbmMask);
        let _ = DeleteObject(info.hbmColor.into());
        let _ = DeleteObject(info.hbmMask.into());
        let mut image = color?;
        // Icons without an alpha channel carry their shape in the mask.
        if image.bgra.as_chunks::<4>().0.iter().all(|p| p[3] == 0)
            && let Some(mask) = mask.filter(|m| m.width == image.width && m.height == image.height)
        {
            for (p, m) in image.bgra.as_chunks_mut::<4>().0.iter_mut().zip(mask.bgra.as_chunks::<4>().0.iter()) {
                if m[0] == 0 {
                    p[3] = 255;
                } else {
                    p.fill(0);
                }
            }
        }
        premultiplied(image)
    }
}

/// The bitmap as top-down 32-bit BGRA, alpha as stored.
unsafe fn pixels(bitmap: HBITMAP) -> Option<Image> {
    if bitmap.is_invalid() {
        return None;
    }
    let mut header = BITMAP::default();
    if GetObjectW(bitmap.into(), size_of::<BITMAP>() as i32, Some((&raw mut header).cast())) == 0 {
        return None;
    }
    let (width, height) = (header.bmWidth, header.bmHeight.abs());
    if width <= 0 || height == 0 || width > 1024 || height > 1024 {
        return None;
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; (width * height * 4) as usize];
    let dc = GetDC(None);
    // SAFETY: the buffer holds exactly `height` rows of 32-bit pixels, as the header asks.
    let rows = GetDIBits(dc, bitmap, 0, height as u32, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    (rows == height).then_some(Image { width: width as u32, height: height as u32, bgra })
}

/// Makes any 32-bit icon premultiplied: an all-zero alpha channel means opaque, and a colour above
/// its alpha means the alpha was straight. `None` if nothing would be visible.
fn premultiplied(mut image: Image) -> Option<Image> {
    let pixels = || image.bgra.as_chunks::<4>().0.iter();
    if pixels().all(|p| p[3] == 0) {
        if pixels().all(|p| p[..3] == [0, 0, 0]) {
            return None;
        }
        image.bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
    } else if pixels().any(|p| p[..3].iter().any(|&c| c > p[3])) {
        for p in image.bgra.as_chunks_mut::<4>().0.iter_mut() {
            let a = p[3] as u32;
            p[..3].iter_mut().for_each(|c| *c = ((*c as u32 * a + 127) / 255) as u8);
        }
    }
    Some(image)
}

/// Bounding box `(x, y, width, height)` of the visible pixels.
fn content_box(image: &Image) -> Option<(u32, u32, u32, u32)> {
    let (mut left, mut top, mut right, mut bottom) = (u32::MAX, u32::MAX, 0, 0);
    for (i, p) in image.bgra.as_chunks::<4>().0.iter().enumerate() {
        if p[3] >= VISIBLE {
            let (x, y) = (i as u32 % image.width, i as u32 / image.width);
            (left, top) = (left.min(x), top.min(y));
            (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
        }
    }
    (right > left).then(|| (left, top, right - left, bottom - top))
}

/// Source pixels and weights for each of `out` pixels resampled from `len`: area average when
/// shrinking, linear interpolation when growing.
fn taps(len: u32, out: u32) -> Vec<Vec<(u32, f32)>> {
    let step = len as f32 / out as f32;
    (0..out)
        .map(|i| {
            if step > 1.0 {
                let (from, to) = (i as f32 * step, (i + 1) as f32 * step);
                (from as u32..(to.ceil() as u32).min(len)).map(|s| (s, (((s + 1) as f32).min(to) - (s as f32).max(from)) / step)).collect()
            } else {
                let centre = ((i as f32 + 0.5) * step - 0.5).clamp(0.0, (len - 1) as f32);
                let first = centre as u32;
                let t = centre - first as f32;
                vec![(first, 1.0 - t), ((first + 1).min(len - 1), t)]
            }
        })
        .collect()
}

/// Crops transparent margins and centres the content in a `size` square, keeping aspect. `base` is
/// the scale the uncropped source would be drawn at; cropping enlarges by at most `MAX_UPSCALE`.
fn fit(source: &Image, size: u32, base: f32) -> Image {
    let mut bgra = vec![0u8; (size * size * 4) as usize];
    if let Some((x, y, w, h)) = content_box(source) {
        // An uncropped source drawn at `base` spans the whole square.
        let base = base.max(size as f32 / source.width.max(source.height) as f32);
        let scale = (size as f32 / w.max(h) as f32).min(base * MAX_UPSCALE);
        let out_w = ((w as f32 * scale).round() as u32).clamp(1, size);
        let out_h = ((h as f32 * scale).round() as u32).clamp(1, size);
        let (columns, rows) = (taps(w, out_w), taps(h, out_h));
        let (left, top) = ((size - out_w) / 2, (size - out_h) / 2);
        for (row, ys) in rows.iter().enumerate() {
            for (column, xs) in columns.iter().enumerate() {
                let mut sum = [0f32; 4];
                for &(sy, wy) in ys {
                    for &(sx, wx) in xs {
                        let at = (((y + sy) * source.width + x + sx) * 4) as usize;
                        for c in 0..4 {
                            sum[c] += source.bgra[at + c] as f32 * wx * wy;
                        }
                    }
                }
                let at = (((top + row as u32) * size + left + column as u32) * 4) as usize;
                for c in 0..4 {
                    bgra[at + c] = sum[c].round().min(255.0) as u8;
                }
            }
        }
    }
    Image { width: size, height: size, bgra }
}

type Request = (IconSource, u32);
type Ready = Vec<(IconSource, u32, Option<Image>)>;

#[derive(Default)]
struct Shared {
    in_flight: Mutex<HashSet<Request>>,
    ready: Mutex<Ready>,
    stop: AtomicBool,
    /// Requests from an earlier round are of no use any more.
    round: AtomicUsize,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct IconLoader {
    shared: Arc<Shared>,
    queue: Option<SyncSender<(Request, usize)>>,
    thread: Option<JoinHandle<()>>,
}

impl IconLoader {
    pub fn start(wake: Wake) -> Self {
        let shared = Arc::new(Shared::default());
        let (queue, requests) = sync_channel(512);
        let worker = shared.clone();
        let thread = std::thread::Builder::new().name("monet-icons".into()).spawn(move || work(requests, &worker, wake)).ok();
        IconLoader { shared, queue: Some(queue), thread }
    }

    /// Ignored if the same request is already queued. When the queue is full the request is dropped,
    /// so a view that still wants the icon asks again on a later frame.
    pub fn request(&self, source: IconSource, size_px: u32) {
        let request = (source, size_px);
        let mut in_flight = lock(&self.shared.in_flight);
        if !in_flight.contains(&request)
            && self.queue.as_ref().is_some_and(|q| q.try_send((request.clone(), self.shared.round.load(Ordering::Relaxed))).is_ok())
        {
            in_flight.insert(request);
        }
    }

    /// Forgets what is still waiting, for example the pictures of a folder that is not shown any more.
    pub fn forget_waiting(&self) {
        let mut in_flight = lock(&self.shared.in_flight);
        self.shared.round.fetch_add(1, Ordering::Relaxed);
        // They can be asked for again at once.
        in_flight.clear();
    }

    pub fn take_ready(&self) -> Vec<(IconSource, u32, Option<Image>)> {
        std::mem::take(&mut *lock(&self.shared.ready))
    }
}

fn work(requests: Receiver<(Request, usize)>, shared: &Shared, wake: Wake) {
    let _com = Com::init();
    for (request, round) in requests {
        if shared.stop.load(Ordering::Relaxed) {
            break;
        }
        if round != shared.round.load(Ordering::Relaxed) {
            continue;
        }
        let image = load(&request.0, request.1);
        let first = {
            let mut ready = lock(&shared.ready);
            lock(&shared.in_flight).remove(&request);
            ready.push((request.0, request.1, image));
            ready.len() == 1
        };
        // One wake per batch the UI has not collected yet.
        if first {
            wake();
        }
    }
}

impl Drop for IconLoader {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.queue = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `size` square with an opaque white `inner` square in the middle.
    fn padded(size: u32, inner: u32) -> Image {
        let mut bgra = vec![0u8; (size * size * 4) as usize];
        let from = (size - inner) / 2;
        for y in from..from + inner {
            for x in from..from + inner {
                bgra[((y * size + x) * 4) as usize..][..4].fill(255);
            }
        }
        Image { width: size, height: size, bgra }
    }

    #[test]
    fn crops_padding_up_to_the_upscale_limit() {
        // Modest padding is removed entirely, heavy padding only up to 1.35x.
        assert_eq!(content_box(&fit(&padded(96, 80), 48, 0.5)), Some((0, 0, 48, 48)));
        assert_eq!(content_box(&fit(&padded(96, 40), 48, 0.5)), Some((10, 10, 27, 27)));
        // A 32 px window icon drawn at 48 px keeps filling the square.
        assert_eq!(content_box(&fit(&padded(32, 32), 48, 1.0)), Some((0, 0, 48, 48)));
        assert_eq!((request_size(32), request_size(48), request_size(64)), (40, 48, 96));
    }

    #[test]
    fn fit_keeps_aspect_and_premultiplication() {
        let mut wide = padded(8, 0);
        wide.bgra[3 * 8 * 4..5 * 8 * 4].fill(128);
        let out = fit(&wide, 8, 1.0);
        assert_eq!(content_box(&out), Some((0, 3, 8, 2)));
        assert!(out.bgra.as_chunks::<4>().0.iter().all(|p| p[..3].iter().all(|&c| c <= p[3])));
    }

    #[test]
    fn repairs_alpha() {
        let image = |px: [u8; 4]| Image { width: 1, height: 1, bgra: px.to_vec() };
        assert_eq!(premultiplied(image([10, 20, 30, 0])).unwrap().bgra, [10, 20, 30, 255]);
        assert_eq!(premultiplied(image([255, 100, 0, 128])).unwrap().bgra, [128, 50, 0, 128]);
        assert_eq!(premultiplied(image([1, 2, 3, 4])).unwrap().bgra, [1, 2, 3, 4]);
        assert!(premultiplied(image([0, 0, 0, 0])).is_none());
    }
}
