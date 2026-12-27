//! Direct2D, DirectWrite and DirectComposition. Every graphics call that is not a plain draw is here.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    time::Instant,
};

use monet_material::{Color, Scheme, TextStyle};
use windows::{
    Win32::{
        Foundation::HMODULE,
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::*,
            Direct3D11::*,
            DirectComposition::*,
            DirectWrite::*,
            Dxgi::{Common::*, *},
        },
    },
    core::{Interface, Result, w},
};

use crate::{
    geom::rect,
    icons::Icon,
    ui::{Memory, Motion, Ui},
};

static TEXT_FONT: &[u8] = include_bytes!("../../../assets/fonts/GoogleSansFlex-Monet.ttf");
static ICON_FONT: &[u8] = include_bytes!("../../../assets/fonts/MaterialSymbolsRounded-Monet.ttf");

/// Layouts kept for reuse. A full Start menu needs about 150.
const TEXT_CACHE: usize = 400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
}

pub struct Gfx {
    d3d: ID3D11Device,
    d2d: ID2D1Device,
    pub(crate) d2d_factory: ID2D1Factory1,
    pub(crate) dcomp: IDCompositionDesktopDevice,
    /// Creates resources; never draws.
    resources: ID2D1DeviceContext,
    pub(crate) brush: ID2D1SolidColorBrush,
    text: TextEngine,
}

impl Gfx {
    /// `software` renders on the CPU. The hardware device is used otherwise, with the CPU as fallback.
    pub fn new(software: bool) -> Result<Self> {
        let drivers: &[D3D_DRIVER_TYPE] =
            if software { &[D3D_DRIVER_TYPE_WARP] } else { &[D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] };
        let d3d = drivers
            .iter()
            .find_map(|driver| {
                let mut device = None;
                // SAFETY: plain creation call; `device` outlives it.
                unsafe {
                    D3D11CreateDevice(
                        None,
                        *driver,
                        HMODULE::default(),
                        // One UI thread: skip the locks and the driver's worker threads.
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT
                            | D3D11_CREATE_DEVICE_SINGLETHREADED
                            | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS,
                        None,
                        D3D11_SDK_VERSION,
                        Some(&mut device),
                        None,
                        None,
                    )
                    .ok()?;
                }
                device
            })
            .ok_or_else(|| windows::core::Error::from(DXGI_ERROR_UNSUPPORTED))?;
        // SAFETY: COM calls on interfaces created above, all on the UI thread.
        unsafe {
            let dxgi: IDXGIDevice = d3d.cast()?;
            let d2d_factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let d2d = d2d_factory.CreateDevice(&dxgi)?;
            let resources = d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let brush = resources.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            let dcomp = DCompositionCreateDevice2(&d2d)?;
            let text = TextEngine::new(&d2d_factory)?;
            Ok(Self { d3d, d2d, d2d_factory, dcomp, resources, brush, text })
        }
    }

    pub fn is_lost(&self) -> bool {
        // SAFETY: no arguments.
        unsafe { self.d3d.GetDeviceRemovedReason().is_err() }
    }

    /// Gives caches back to the system. Called when the shell goes idle after a panel closed.
    pub fn trim(&self) {
        self.text.layouts.borrow_mut().clear();
        // SAFETY: no arguments; the caches are rebuilt on demand.
        unsafe {
            self.d2d.ClearResources(0);
            if let Ok(dxgi) = self.d3d.cast::<IDXGIDevice3>() {
                dxgi.Trim();
            }
        }
    }

    pub(crate) fn commit(&self) -> Result<()> {
        // SAFETY: no arguments.
        unsafe { self.dcomp.Commit() }
    }

    /// Uploads premultiplied BGRA pixels.
    pub fn bitmap(&self, width: u32, height: u32, bgra: &[u8]) -> Option<ID2D1Bitmap1> {
        if width == 0 || height == 0 || bgra.len() < (width * height * 4) as usize {
            return None;
        }
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: the length of `bgra` was checked against the size and pitch.
        unsafe { self.resources.CreateBitmap(D2D_SIZE_U { width, height }, Some(bgra.as_ptr().cast()), width * 4, &props).ok() }
    }

    /// Draws a picture that is not for a window.
    pub fn render(&self, width: u32, height: u32, scheme: &Scheme, view: impl FnOnce(&mut Ui)) -> Result<Rendered> {
        let props = |options| D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_R16G16B16A16_FLOAT, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: options,
            ..Default::default()
        };
        let size = D2D_SIZE_U { width, height };
        // SAFETY: Direct2D calls on the UI thread. The mapped rows are read within the size that was mapped.
        unsafe {
            let dc = self.d2d.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let target = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW))?;
            dc.SetTarget(&target);
            dc.BeginDraw();
            let mut mem = Memory::default();
            let bounds = rect(0.0, 0.0, width as f32, height as f32);
            let still = Motion { speed: 1.0, reduced: true };
            let mut ui = Ui::begin(self, dc.clone(), scheme, &mut mem, bounds, 1.0, (0, 0), 0.0, Instant::now(), still);
            view(&mut ui);
            ui.end();
            dc.EndDraw(None, None)?;
            let copy = dc.CreateBitmap(size, None, 0, &props(D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW))?;
            copy.CopyFromBitmap(None, &target, None)?;
            let map = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let mut pixels = Vec::with_capacity(width as usize * height as usize);
            for y in 0..height as usize {
                pixels.extend_from_slice(std::slice::from_raw_parts(map.bits.add(y * map.pitch as usize).cast(), width as usize));
            }
            copy.Unmap()?;
            Ok(Rendered { width, height, pixels })
        }
    }

    pub fn measure(&self, text: &str, style: TextStyle) -> f32 {
        self.text.layout(text, style, f32::INFINITY, Align::Start, 1).map_or(0.0, |l| l.width)
    }

    pub(crate) fn text_layout(&self, text: &str, style: TextStyle, width: f32, align: Align, lines: u32) -> Option<Layout> {
        self.text.layout(text, style, width, align, lines)
    }

    pub(crate) fn icon_layout(&self, icon: Icon, size: f32, fill: f32, weight: f32) -> Option<Layout> {
        self.text.icon(icon, size, fill, weight)
    }
}

/// A picture with 16 bits for each colour.
pub struct Rendered {
    pub width: u32,
    pub height: u32,
    pixels: Vec<[u16; 4]>,
}

impl Rendered {
    /// Opaque BGRA pixels with 8 bits, with noise too fine to see, or transitions of dark colours would show steps. Takes a
    /// tenth of a second for a large display, so not for the thread of the interface.
    pub fn into_bgra(self) -> Vec<u8> {
        let mut noise = 0x9e37_79b9_u32;
        let mut out = Vec::with_capacity(self.pixels.len() * 4);
        for [r, g, b, _] in self.pixels {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let dither = (noise >> 8) as f32 / 16_777_216.0;
            let byte = |half: u16| (half_to_f32(half).clamp(0.0, 1.0) * 255.0 + dither) as u8;
            out.extend([byte(b), byte(g), byte(r), 255]);
        }
        out
    }
}

/// Numbers with 16 bits, as graphics cards keep colours. Infinity and what is no number do not occur.
fn half_to_f32(half: u16) -> f32 {
    let (exponent, fraction) = (i32::from(half >> 10 & 31), f32::from(half & 1023));
    let value = if exponent == 0 { fraction / 16_777_216.0 } else { (1.0 + fraction / 1024.0) * 2f32.powi(exponent - 15) };
    if half & 0x8000 != 0 { -value } else { value }
}

#[derive(Clone)]
pub(crate) struct Layout {
    pub raw: IDWriteTextLayout,
    /// Width of the text itself, including trailing spaces.
    pub width: f32,
    pub height: f32,
}

struct TextEngine {
    factory: IDWriteFactory6,
    fonts: IDWriteFontCollection2,
    formats: RefCell<HashMap<[u32; 4], IDWriteTextFormat3>>,
    ellipsis: RefCell<HashMap<[u32; 4], IDWriteInlineObject>>,
    tabular: IDWriteTypography,
    layouts: RefCell<HashMap<u64, (Layout, u64)>>,
    clock: Cell<u64>,
}

fn axis(tag: &[u8; 4], value: f32) -> DWRITE_FONT_AXIS_VALUE {
    DWRITE_FONT_AXIS_VALUE { axisTag: DWRITE_FONT_AXIS_TAG(u32::from_le_bytes(*tag)), value }
}

fn uniform(height: f32, baseline: f32) -> DWRITE_LINE_SPACING {
    DWRITE_LINE_SPACING {
        method: DWRITE_LINE_SPACING_METHOD_UNIFORM,
        height,
        baseline,
        leadingBefore: 0.0,
        fontLineGapUsage: DWRITE_FONT_LINE_GAP_USAGE_DEFAULT,
    }
}

impl TextEngine {
    unsafe fn new(owner: &ID2D1Factory1) -> Result<Self> {
        // The loader must stay registered while fonts from it are in use; both live as long as this struct.
        let factory: IDWriteFactory6 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
        let loader = factory.CreateInMemoryFontFileLoader()?;
        factory.RegisterFontFileLoader(&loader)?;
        let builder: IDWriteFontSetBuilder1 = factory.CreateFontSetBuilder()?.cast()?;
        for font in [TEXT_FONT, ICON_FONT] {
            // An owner object tells DirectWrite that the memory outlives the font, so it does not
            // copy it. The data is static, so any COM object will do.
            let file = loader.CreateInMemoryFontFileReference(&factory, font.as_ptr().cast(), font.len() as u32, owner)?;
            builder.AddFontFile(&file)?;
        }
        let fonts = factory.CreateFontCollectionFromFontSet(&builder.CreateFontSet()?, DWRITE_FONT_FAMILY_MODEL_TYPOGRAPHIC)?;
        let tabular = factory.CreateTypography()?;
        for tag in [DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, DWRITE_FONT_FEATURE_TAG_KERNING] {
            tabular.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: tag, parameter: 1 })?;
        }
        Ok(Self {
            factory,
            fonts,
            formats: Default::default(),
            ellipsis: Default::default(),
            tabular,
            layouts: Default::default(),
            clock: Cell::new(0),
        })
    }

    fn cached(&self, key: impl Hash, make: impl FnOnce() -> Result<Layout>) -> Option<Layout> {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        let key = hasher.finish();
        let now = self.clock.get() + 1;
        self.clock.set(now);
        let mut layouts = self.layouts.borrow_mut();
        if let Some((layout, used)) = layouts.get_mut(&key) {
            *used = now;
            return Some(layout.clone());
        }
        if layouts.len() >= TEXT_CACHE {
            layouts.retain(|_, (_, used)| now - *used < TEXT_CACHE as u64 / 2);
        }
        let layout = make().ok()?;
        layouts.insert(key, (layout.clone(), now));
        Some(layout)
    }

    fn layout(&self, text: &str, style: TextStyle, width: f32, align: Align, lines: u32) -> Option<Layout> {
        let bits = [style.size, style.line, style.weight, style.tracking, width].map(f32::to_bits);
        self.cached((text, bits, align, lines), || {
            let format_key = [style.size, style.weight, style.line, 0.0].map(f32::to_bits);
            let utf16: Vec<u16> = text.encode_utf16().collect();
            let all = DWRITE_TEXT_RANGE { startPosition: 0, length: utf16.len() as u32 };
            // SAFETY: COM calls with valid slices; ranges cover exactly the text.
            unsafe {
                let mut formats = self.formats.borrow_mut();
                let format = match formats.get(&format_key) {
                    Some(f) => f.clone(),
                    None => {
                        // Slightly rounded terminals are what sets Pixel interfaces apart from plain Google Sans.
                        let axes = [axis(b"wght", style.weight), axis(b"ROND", 100.0), axis(b"opsz", style.size.clamp(6.0, 144.0))];
                        let f = self.factory.CreateTextFormat(w!("Google Sans Flex"), &self.fonts, &axes, style.size, w!(""))?;
                        f.SetLineSpacing(&uniform(style.line, style.line * 0.5 + style.size * 0.35))?;
                        formats.insert(format_key, f.clone());
                        f
                    }
                };
                let max = if width.is_finite() { width.max(0.0) } else { 100_000.0 };
                let layout = self.factory.CreateTextLayout(&utf16, &format, max, style.line * lines as f32)?;
                if style.tracking != 0.0 {
                    let l: IDWriteTextLayout1 = layout.cast()?;
                    l.SetCharacterSpacing(0.0, style.tracking, 0.0, all)?;
                }
                layout.SetTypography(&self.tabular, all)?;
                layout.SetWordWrapping(if lines == 1 { DWRITE_WORD_WRAPPING_NO_WRAP } else { DWRITE_WORD_WRAPPING_WRAP })?;
                layout.SetTextAlignment(match align {
                    Align::Start => DWRITE_TEXT_ALIGNMENT_LEADING,
                    Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                    Align::End => DWRITE_TEXT_ALIGNMENT_TRAILING,
                })?;
                if width.is_finite() {
                    let mut signs = self.ellipsis.borrow_mut();
                    let sign = match signs.get(&format_key) {
                        Some(s) => s.clone(),
                        None => {
                            let s = self.factory.CreateEllipsisTrimmingSign(&format)?;
                            signs.insert(format_key, s.clone());
                            s
                        }
                    };
                    let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                    layout.SetTrimming(&trimming, &sign)?;
                }
                let mut m = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut m)?;
                Ok(Layout { raw: layout, width: m.widthIncludingTrailingWhitespace.ceil(), height: m.height })
            }
        })
    }

    fn icon(&self, icon: Icon, size: f32, fill: f32, weight: f32) -> Option<Layout> {
        // Eight fill steps look continuous and keep an animated icon from flooding the cache.
        let fill = (fill.clamp(0.0, 1.0) * 8.0).round() / 8.0;
        let key = [size, fill, weight].map(f32::to_bits);
        self.cached((icon, key), || {
            let mut buffer = [0u16; 2];
            let text = icon.0.encode_utf16(&mut buffer);
            let axes = [axis(b"FILL", fill), axis(b"wght", weight), axis(b"opsz", size.clamp(20.0, 48.0))];
            // SAFETY: COM calls with valid slices.
            unsafe {
                let format = self.factory.CreateTextFormat(w!("Material Symbols Rounded"), &self.fonts, &axes, size, w!(""))?;
                // The em box is the icon's 24 dp grid, so baseline == size puts the grid at 0..size.
                format.SetLineSpacing(&uniform(size, size))?;
                let layout = self.factory.CreateTextLayout(text, &format, size * 2.0, size)?;
                Ok(Layout { raw: layout, width: size, height: size })
            }
        })
    }
}

pub(crate) fn d2d_color(c: Color, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a * alpha }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_numbers() {
        let read: Vec<f32> = [0, 0x3c00, 0x3800, 0x3555, 0xc000, 0x0001].iter().map(|h| half_to_f32(*h)).collect();
        assert_eq!((read[0], read[1], read[2], read[4]), (0.0, 1.0, 0.5, -2.0));
        assert!((read[3] - 1.0 / 3.0).abs() < 0.001 && read[5] > 0.0 && read[5] < 1e-6);
    }

    #[test]
    fn a_picture_has_the_colours_that_were_drawn() {
        let gfx = Gfx::new(true).unwrap();
        let spec = monet_material::SchemeSpec {
            seed: 0x4c6fd8,
            variant: monet_material::Variant::TonalSpot,
            dark: true,
            contrast: 0.0,
            oled: false,
        };
        let scheme = Scheme::new(spec);
        let red = Color::rgb(0xff8000);
        let pixels = gfx.render(64, 32, &scheme, |ui| {
            ui.fill(ui.bounds, 0.0, Color::rgb(0x000000));
            ui.fill(rect(0.0, 0.0, 32.0, 32.0), 0.0, red);
        });
        let pixels = pixels.unwrap().into_bgra();
        let at = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..][..4];
        assert_eq!(pixels.len(), 64 * 32 * 4);
        assert!(at(5, 5)[2] == 255 && at(5, 5)[1].abs_diff(128) <= 1 && at(5, 5)[0] <= 1, "{:?}", at(5, 5));
        assert!(at(50, 20)[..3].iter().all(|v| *v <= 1) && at(50, 20)[3] == 255);
    }
}
