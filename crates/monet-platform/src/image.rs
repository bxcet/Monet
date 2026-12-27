//! Image decoding (WIC) and the desktop's look: wallpaper and theme.

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{GENERIC_READ, RECT};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{StructuredStorage::PROPVARIANT, *};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper, SHCreateMemStream};
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETDESKWALLPAPER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
use windows::core::{Interface, PCWSTR, PWSTR, w};

use crate::{Image, apps::Com};

/// Decodes an image file; the longer side is scaled down to at most `max_px`.
pub fn load_file(path: &Path, max_px: u32) -> Option<Image> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    decode(max_px, |factory| unsafe {
        factory.CreateDecoderFromFilename(PCWSTR(wide.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
    })
}

/// As [`load_file`], for an encoded image already in memory.
pub fn load_memory(bytes: &[u8], max_px: u32) -> Option<Image> {
    decode(max_px, |factory| unsafe {
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
    })
}

/// Width and height of an encoded image, without decoding it.
pub fn size(bytes: &[u8]) -> Option<(u32, u32)> {
    let _com = Com::init();
    // SAFETY: plain COM calls; `bytes` outlives every object made here.
    unsafe {
        let (mut w, mut h) = (0, 0);
        frame(bytes).ok()?.1.GetSize(&mut w, &mut h).ok()?;
        (w > 0 && h > 0).then_some((w, h))
    }
}

/// Width and height of an image file as it is seen, without decoding it.
pub fn size_of_file(path: &Path) -> Option<(u32, u32)> {
    let _com = Com::init();
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: plain COM calls; the name outlives them.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let file = factory.CreateDecoderFromFilename(PCWSTR(wide.as_ptr()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let (mut w, mut h) = (0, 0);
        let frame = file.GetFrame(0).ok()?;
        frame.GetSize(&mut w, &mut h).ok()?;
        let size = if orientation(&frame) >= 5 { (h, w) } else { (w, h) };
        (w > 0 && h > 0).then_some(size)
    }
}

/// Encodes an image file in memory again, as PNG.
pub fn to_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let _com = Com::init();
    // SAFETY: plain COM calls; `bytes` outlives every object made here.
    let run = || -> windows::core::Result<Vec<u8>> {
        unsafe {
            let (factory, source) = frame(bytes)?;
            write_png(&factory, &source.cast()?)
        }
    };
    run().ok()
}

/// Writes pixels as PNG. They have to be opaque.
pub fn encode_png(picture: &Image) -> Option<Vec<u8>> {
    let _com = Com::init();
    let run = || -> windows::core::Result<Vec<u8>> {
        // SAFETY: plain COM calls; the pixels outlive them and are as many as the size says, or WIC refuses.
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let (width, height) = (picture.width, picture.height);
            let source = factory.CreateBitmapFromMemory(width, height, &GUID_WICPixelFormat32bppBGR, width * 4, &picture.bgra)?;
            let small = factory.CreateFormatConverter()?;
            small.Initialize(&source, &GUID_WICPixelFormat24bppBGR, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let small: IWICBitmapSource = small.cast()?;
            write_png(&factory, &small)
        }
    };
    run().ok()
}

/// # Safety
/// The source has to be valid.
unsafe fn write_png(factory: &IWICImagingFactory, source: &IWICBitmapSource) -> windows::core::Result<Vec<u8>> {
    // SAFETY: plain COM calls; the read is bounded by the buffer.
    unsafe {
        let stream = SHCreateMemStream(None).ok_or_else(windows::core::Error::empty)?;
        let encoder = factory.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut out = None;
        encoder.CreateNewFrame(&mut out, std::ptr::null_mut())?;
        let out = out.ok_or_else(windows::core::Error::empty)?;
        out.Initialize(None)?;
        out.WriteSource(source, std::ptr::null())?;
        out.Commit()?;
        encoder.Commit()?;
        let mut end = 0;
        stream.Seek(0, STREAM_SEEK_END, Some(&mut end))?;
        stream.Seek(0, STREAM_SEEK_SET, None)?;
        let (mut png, mut read) = (vec![0u8; end as usize], 0);
        stream.Read(png.as_mut_ptr().cast(), png.len() as u32, Some(&mut read)).ok()?;
        png.truncate(read as usize);
        Ok(png)
    }
}

/// # Safety
/// `bytes` must outlive what is returned.
unsafe fn frame(bytes: &[u8]) -> windows::core::Result<(IWICImagingFactory, IWICBitmapFrameDecode)> {
    // SAFETY: plain COM calls.
    unsafe {
        let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let stream = factory.CreateStream()?;
        stream.InitializeFromMemory(bytes)?;
        let frame = factory.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        Ok((factory, frame))
    }
}

fn decode(max_px: u32, open: impl FnOnce(&IWICImagingFactory) -> windows::core::Result<IWICBitmapDecoder>) -> Option<Image> {
    if max_px == 0 {
        return None;
    }
    // Declared first so it outlives every COM object below.
    let _com = Com::init();
    let run = || -> windows::core::Result<Option<Image>> {
        unsafe {
            let factory: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let frame = open(&factory)?.GetFrame(0)?;
            // Premultiply before scaling so transparent pixels do not bleed colour.
            let converter = factory.CreateFormatConverter()?;
            converter.Initialize(&frame, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let (mut w, mut h) = (0, 0);
            converter.GetSize(&mut w, &mut h)?;
            let (width, height) = fit(w, h, max_px);
            let Some(len) = (width as usize * 4).checked_mul(height as usize) else {
                return Ok(None);
            };
            let mut bgra = Vec::new();
            if len == 0 || bgra.try_reserve_exact(len).is_err() {
                return Ok(None);
            }
            bgra.resize(len, 0);
            if (width, height) == (w, h) {
                converter.CopyPixels(std::ptr::null(), width * 4, &mut bgra)?;
            } else {
                let scaler = factory.CreateBitmapScaler()?;
                scaler.Initialize(&converter, width, height, WICBitmapInterpolationModeFant)?;
                scaler.CopyPixels(std::ptr::null(), width * 4, &mut bgra)?;
            }
            Ok(Some(turned(Image { width, height, bgra }, orientation(&frame))))
        }
    };
    run().ok().flatten()
}

/// How a camera was held, from 1 to 8 as Exif counts. Windows turns wallpapers by it too.
///
/// # Safety
/// The frame has to be valid.
unsafe fn orientation(frame: &IWICBitmapFrameDecode) -> u16 {
    // SAFETY: plain COM calls; the value is initialised by the call.
    let read = || unsafe {
        let mut value = PROPVARIANT::default();
        frame.GetMetadataQueryReader()?.GetMetadataByName(w!("/app1/ifd/{ushort=274}"), &mut value)?;
        u16::try_from(&value)
    };
    read().ok().filter(|o| (1..=8).contains(o)).unwrap_or(1)
}

/// Turns and mirrors a picture so that it is upright.
fn turned(picture: Image, orientation: u16) -> Image {
    if orientation == 1 {
        return picture;
    }
    let (w, h) = (picture.width, picture.height);
    let (width, height) = if orientation >= 5 { (h, w) } else { (w, h) };
    let from = |x: u32, y: u32| match orientation {
        2 => (w - 1 - x, y),
        3 => (w - 1 - x, h - 1 - y),
        4 => (x, h - 1 - y),
        5 => (y, x),
        6 => (y, h - 1 - x),
        7 => (w - 1 - y, h - 1 - x),
        8 => (w - 1 - y, x),
        _ => (x, y),
    };
    let pixels = picture.bgra.as_chunks::<4>().0;
    let mut bgra = Vec::with_capacity(picture.bgra.len());
    for y in 0..height {
        for x in 0..width {
            let (x, y) = from(x, y);
            bgra.extend(pixels[(y * w + x) as usize]);
        }
    }
    Image { width, height, bgra }
}

fn fit(width: u32, height: u32, max_px: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= max_px {
        return (width, height);
    }
    let scale = |side: u32| {
        let scaled = (u64::from(side) * u64::from(max_px) + u64::from(long) / 2) / u64::from(long);
        (scaled as u32).max(1)
    };
    (scale(width), scale(height))
}

/// The primary monitor's wallpaper file; `None` for a solid colour or a missing file.
pub fn wallpaper_path() -> Option<PathBuf> {
    let path = PathBuf::from(desktop_wallpaper().or_else(|_| spi_wallpaper()).ok()?);
    path.is_file().then_some(path)
}

fn desktop_wallpaper() -> windows::core::Result<String> {
    let _com = Com::init();
    unsafe {
        let desktop: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
        for index in 0..desktop.GetMonitorDevicePathCount()? {
            let monitor = take(desktop.GetMonitorDevicePathAt(index)?);
            let id: Vec<u16> = monitor.encode_utf16().chain([0]).collect();
            // Detached monitors are listed too and have no rectangle.
            let Ok(RECT { left, top, right, bottom }) = desktop.GetMonitorRECT(PCWSTR(id.as_ptr())) else {
                continue;
            };
            // The primary monitor is the one holding the origin.
            if left <= 0 && top <= 0 && right > 0 && bottom > 0 {
                return Ok(take(desktop.GetWallpaper(PCWSTR(id.as_ptr()))?));
            }
        }
    }
    Err(windows::core::Error::empty())
}

/// Copies and frees a COM-allocated string.
unsafe fn take(text: PWSTR) -> String {
    let owned = String::from_utf16_lossy(text.as_wide());
    CoTaskMemFree(Some(text.0 as *const _));
    owned
}

fn spi_wallpaper() -> windows::core::Result<String> {
    let mut buffer = [0u16; 1024];
    unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buffer.len() as u32,
            Some(buffer.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )?;
    }
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Ok(String::from_utf16_lossy(&buffer[..len]))
}

fn user_dword(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let mut data = 0u32;
    let mut size = 4u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key, value, RRF_RT_REG_DWORD, None, Some((&raw mut data).cast()), Some(&mut size)) }
        .ok()
        .ok()
        .map(|()| data)
}

/// Whether apps are set to dark mode.
pub fn system_uses_dark() -> bool {
    user_dword(w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"), w!("AppsUseLightTheme")) == Some(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_never_upscales_and_keeps_aspect() {
        assert_eq!(fit(100, 50, 200), (100, 50));
        assert_eq!(fit(4000, 2000, 1000), (1000, 500));
        assert_eq!(fit(2000, 4000, 1000), (500, 1000));
        assert_eq!(fit(10_000, 1, 100), (100, 1));
    }

    #[test]
    fn pictures_are_turned_upright() {
        // 1 2 3
        // 4 5 6
        let picture = Image { width: 3, height: 2, bgra: (1..=6u8).flat_map(|v| [v; 4]).collect() };
        let look = |o: u16| {
            let t = turned(picture.clone(), o);
            (t.width, t.bgra.iter().step_by(4).map(|v| v.to_string()).collect::<String>())
        };
        let expected = ["123456", "321654", "654321", "456123", "142536", "415263", "635241", "362514"];
        for (i, text) in expected.into_iter().enumerate() {
            assert_eq!(look(i as u16 + 1), (if i < 4 { 3 } else { 2 }, text.to_owned()), "orientation {}", i + 1);
        }
    }

    #[test]
    fn decodes_premultiplies_and_scales() {
        // 2x2 32-bit BMP, V4 header so WIC honours the alpha mask.
        let mut bmp = Vec::from(*b"BM");
        for v in [138u32, 0, 122, 108, 2, 2] {
            bmp.extend(v.to_le_bytes());
        }
        bmp.extend([1, 0, 32, 0]);
        for v in [3u32, 16, 0, 0, 0, 0, 0xff0000, 0xff00, 0xff, 0xff00_0000] {
            bmp.extend(v.to_le_bytes());
        }
        bmp.resize(122, 0);
        bmp.extend([0u8, 0, 255, 128].repeat(4));
        let image = load_memory(&bmp, 64).unwrap();
        assert_eq!((image.width, image.height), (2, 2));
        assert_eq!(image.bgra[..4], [0, 0, 128, 128]);
        assert_eq!(load_memory(&bmp, 1).unwrap().bgra.len(), 4);
        assert_eq!(load_memory(b"not an image", 64), None);
        assert_eq!(load_memory(&bmp, 0), None);
    }
}
