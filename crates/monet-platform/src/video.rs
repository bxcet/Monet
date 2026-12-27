//! Videos without sound. Media Foundation decodes them on the graphics card and hands the pictures to the compositor by
//! itself, so nothing of Monet runs for a picture.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::channel,
    },
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, HMODULE, RECT},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP},
            Direct3D11::*,
            Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC},
        },
        Media::MediaFoundation::*,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{BSTR, Error, HSTRING, Interface, Result, implement},
};

use crate::{Image, Wake, apps::Com};

/// Files that Windows can play, some of them only with an extension from its store. No playlists, which could point to the
/// network.
pub const KINDS: [&str; 7] = ["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv"];

/// How long to wait for the first picture of a video.
const PATIENCE: Duration = Duration::from_secs(15);

#[derive(Default)]
struct State {
    ready: AtomicBool,
    /// Zero, or a number of `MF_MEDIA_ENGINE_ERR`.
    error: AtomicU32,
}

#[implement(IMFMediaEngineNotify)]
struct Notify {
    state: Arc<State>,
    wake: Wake,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, param1: usize, _: u32) -> Result<()> {
        match MF_MEDIA_ENGINE_EVENT(event as i32) {
            MF_MEDIA_ENGINE_EVENT_FIRSTFRAMEREADY => self.state.ready.store(true, Ordering::Release),
            MF_MEDIA_ENGINE_EVENT_ERROR => self.state.error.store((param1 as u32).max(1), Ordering::Release),
            _ => return Ok(()),
        }
        (self.wake)();
        Ok(())
    }
}

/// A video that stands on its first picture until it is played, and then starts again at each end.
pub struct Video {
    engine: IMFMediaEngineEx,
    device: ID3D11Device,
    state: Arc<State>,
    /// Last, so that it goes last.
    _foundation: Foundation,
}

/// Media Foundation with its threads, which end with the last one of these.
struct Foundation;

impl Foundation {
    fn start() -> Result<Self> {
        // SAFETY: a plain call, matched in `Drop`.
        unsafe { MFStartup(MF_VERSION, MFSTARTUP_FULL) }.map(|()| Self)
    }
}

impl Drop for Foundation {
    fn drop(&mut self) {
        // SAFETY: matches the start.
        let _ = unsafe { MFShutdown() };
    }
}

impl Video {
    /// `wake` is called from another thread when the first picture is there, or when the file cannot be played.
    pub fn open(path: &Path, wake: Wake) -> Result<Self> {
        let foundation = Foundation::start()?;
        // SAFETY: plain creation calls. All strings outlive them.
        unsafe {
            let device = device()?;
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager = manager.ok_or_else(Error::empty)?;
            manager.ResetDevice(&device, token)?;
            let state = Arc::new(State::default());
            let notify: IMFMediaEngineNotify = Notify { state: state.clone(), wake }.into();
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 3)?;
            let attributes = attributes.ok_or_else(Error::empty)?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
            attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
            attributes.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
            let engine: IMFMediaEngineEx = factory.CreateInstance(MF_MEDIA_ENGINE_FORCEMUTE.0 as u32, &attributes)?.cast()?;
            // From here on an error shuts the engine down.
            let video = Self { engine, device, state, _foundation: foundation };
            let name = HSTRING::from(path);
            // Opened by its path and not as an address, in which some characters would mean something else.
            let file = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, &name)?;
            video.engine.SetLoop(true)?;
            video.engine.SetPreload(MF_MEDIA_ENGINE_PRELOAD_AUTOMATIC)?;
            video.engine.SetSourceFromByteStream(&file, &BSTR::from_wide(&name))?;
            Ok(video)
        }
    }

    /// The first picture is there.
    pub fn is_ready(&self) -> bool {
        self.state.ready.load(Ordering::Acquire)
    }

    /// Why it cannot be played.
    pub fn error(&self) -> Option<&'static str> {
        match MF_MEDIA_ENGINE_ERR(self.state.error.load(Ordering::Acquire) as i32) {
            MF_MEDIA_ENGINE_ERR_NOERROR => None,
            MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED => Some("Windows cannot play this kind of video"),
            MF_MEDIA_ENGINE_ERR_DECODE => Some("the video is damaged"),
            _ => Some("the video cannot be read"),
        }
    }

    /// Width and height as it is to be seen, once it is ready.
    pub fn size(&self) -> Option<(u32, u32)> {
        let (mut w, mut h) = (0, 0);
        // SAFETY: plain query.
        unsafe { self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h)).ok()? };
        (w > 0 && h > 0).then_some((w, h))
    }

    /// The pictures, for the compositor. `part` is left, top, right and bottom of what is shown of them, from 0 to 1, and
    /// `size` how large that is, in pixels. The handle is only good inside `with`.
    ///
    /// Windows keeps the memory of these pictures until the process ends, also after the video is closed.
    pub fn present<T>(&self, part: [f32; 4], size: (u32, u32), with: impl FnOnce(HANDLE) -> Result<T>) -> Result<T> {
        let [left, top, right, bottom] = part;
        let part = MFVideoNormalizedRect { left, top, right, bottom };
        let to = RECT { left: 0, top: 0, right: size.0 as i32, bottom: size.1 as i32 };
        // SAFETY: both rectangles outlive the call. The handle is a copy that is closed after use.
        unsafe {
            self.engine.EnableWindowlessSwapchainMode(true)?;
            self.engine.UpdateVideoStream(Some(&part), Some(&to), None)?;
            let handle = self.engine.GetVideoSwapchainHandle()?;
            let result = with(handle);
            let _ = CloseHandle(handle);
            result
        }
    }

    pub fn play(&self, on: bool) -> Result<()> {
        // SAFETY: no arguments.
        unsafe { if on { self.engine.Play() } else { self.engine.Pause() } }
    }

    /// The picture that is shown now.
    fn picture(&self) -> Result<Image> {
        let (width, height) = self.size().ok_or_else(Error::empty)?;
        let mut desc = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        // SAFETY: the textures outlive the calls. The mapped rows are read within the size that was mapped.
        unsafe {
            let texture = |desc: &D3D11_TEXTURE2D_DESC| {
                let mut texture = None;
                self.device.CreateTexture2D(desc, None, Some(&mut texture))?;
                texture.ok_or_else(Error::empty)
            };
            let drawn = texture(&desc)?;
            let all = RECT { left: 0, top: 0, right: width as i32, bottom: height as i32 };
            self.engine.TransferVideoFrame(&drawn, None, &all, None)?;
            (desc.Usage, desc.BindFlags, desc.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
            let copy = texture(&desc)?;
            let context = self.device.GetImmediateContext()?;
            context.CopyResource(&copy, &drawn);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let row = width as usize * 4;
            let mut bgra = Vec::with_capacity(row * height as usize);
            for y in 0..height as usize {
                bgra.extend_from_slice(std::slice::from_raw_parts(map.pData.cast::<u8>().add(y * map.RowPitch as usize), row));
            }
            context.Unmap(&copy, 0);
            bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p[3] = 255);
            Ok(Image { width, height, bgra })
        }
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        // SAFETY: nothing uses the engine afterwards.
        let _ = unsafe { self.engine.Shutdown() };
    }
}

/// One for the video alone, because decoding happens on threads of Windows.
fn device() -> Result<ID3D11Device> {
    let video = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
    let mut result = Err(Error::empty());
    for (driver, flags) in [(D3D_DRIVER_TYPE_HARDWARE, video), (D3D_DRIVER_TYPE_WARP, D3D11_CREATE_DEVICE_BGRA_SUPPORT)] {
        let mut device = None;
        // SAFETY: a plain creation call, and one without pointers.
        unsafe {
            result = D3D11CreateDevice(None, driver, HMODULE::default(), flags, None, D3D11_SDK_VERSION, Some(&mut device), None, None);
            if let (Ok(()), Some(device)) = (&result, device) {
                let _ = device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
                return Ok(device);
            }
        }
    }
    result.and(Err(Error::empty()))
}

/// The first picture of a video, just as it is seen when it plays. Takes a moment, so not for the thread of the interface.
pub fn first_picture(path: &Path) -> std::result::Result<Image, String> {
    let _com = Com::init();
    let (send, receive) = channel();
    let send = std::sync::Mutex::new(send);
    let wake: Wake = Arc::new(move || {
        let _ = send.lock().map(|s| s.send(()));
    });
    let video = Video::open(path, wake).map_err(|e| e.message())?;
    let until = Instant::now() + PATIENCE;
    while !video.is_ready() && video.error().is_none() {
        if receive.recv_timeout(until.saturating_duration_since(Instant::now())).is_err() {
            return Err("the video shows no picture".into());
        }
    }
    if let Some(error) = video.error() {
        return Err(error.into());
    }
    video.picture().map_err(|e| e.message())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_no_video_is_an_error() {
        let file = std::env::temp_dir().join(format!("monet no video {}.mp4", std::process::id()));
        std::fs::write(&file, "words").unwrap();
        assert!(first_picture(&file).is_err());
        assert!(first_picture(&file.with_extension("gone.mp4")).is_err());
        std::fs::remove_file(file).unwrap();
    }

    /// `MONET_VIDEO=<file> MONET_SHEET=<file.png> cargo test -p monet-platform first_picture_of -- --ignored`
    #[test]
    #[ignore = "writes a picture to look at"]
    fn first_picture_of_a_video() {
        let start = Instant::now();
        let picture = first_picture(Path::new(&std::env::var("MONET_VIDEO").unwrap())).unwrap();
        println!("{:?} {}x{}", start.elapsed(), picture.width, picture.height);
        std::fs::write(std::env::var("MONET_SHEET").unwrap(), crate::image::encode_png(&picture).unwrap()).unwrap();
    }
}
