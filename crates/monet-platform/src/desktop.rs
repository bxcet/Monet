//! The wallpaper of Windows, through `IDesktopWallpaper`. Windows draws it, so a still picture costs nothing afterwards.

use std::{path::PathBuf, sync::Arc};

use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{COLORREF, CloseHandle, HANDLE, RECT, WAIT_OBJECT_0},
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance},
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, REG_NOTIFY_CHANGE_LAST_SET, RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW,
            },
            Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject},
        },
        UI::Shell::*,
    },
    core::{HSTRING, PCWSTR, Result, w},
};

use crate::{
    Wake,
    apps::{Com, take_string},
};

/// How a picture fills a display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Fit {
    #[default]
    Fill,
    Fit,
    Stretch,
    Center,
    Tile,
    /// One picture over all displays.
    Span,
}

const FITS: [(Fit, DESKTOP_WALLPAPER_POSITION); 6] = [
    (Fit::Fill, DWPOS_FILL),
    (Fit::Fit, DWPOS_FIT),
    (Fit::Stretch, DWPOS_STRETCH),
    (Fit::Center, DWPOS_CENTER),
    (Fit::Tile, DWPOS_TILE),
    (Fit::Span, DWPOS_SPAN),
];

/// What to show on a display.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Look {
    Picture(PathBuf),
    /// Only the background colour, `0xBBGGRR` as Windows keeps it.
    Plain(u32),
}

/// A display that is connected, by the name that Windows gives it for wallpapers. It can be empty.
#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub id: String,
    pub area: RECT,
}

/// The wallpaper of Windows as it was before Monet changed it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub fit: Fit,
    /// `0xBBGGRR`, as Windows keeps it.
    pub color: u32,
    /// What a slideshow of Windows shows: one folder, or files.
    pub slideshow: Vec<PathBuf>,
    pub shuffle: bool,
    pub slide_ms: u32,
    pub looks: Vec<(String, Look)>,
}

fn connect() -> Result<IDesktopWallpaper> {
    // SAFETY: plain creation call on a thread with COM.
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
}

fn list(desktop: &IDesktopWallpaper) -> Result<Vec<Monitor>> {
    let mut all = vec![];
    // SAFETY: plain queries; the strings are freed by `take_string`.
    unsafe {
        for i in 0..desktop.GetMonitorDevicePathCount()? {
            // Windows has no name for some displays, for example while the monitor is off.
            let id = take_string(desktop.GetMonitorDevicePathAt(i)).unwrap_or_default();
            // Displays that are not connected are listed as well and have no area.
            if let Ok(area) = desktop.GetMonitorRECT(PCWSTR(HSTRING::from(&id).as_ptr()))
                && area.right > area.left
            {
                all.push(Monitor { id, area });
            }
        }
    }
    // The main one first.
    all.sort_by_key(|m| (m.area.left != 0 || m.area.top != 0, m.area.left, m.area.top));
    Ok(all)
}

/// The displays, the main one first. Not for the thread of the interface.
pub fn monitors() -> Vec<Monitor> {
    let _com = Com::init();
    connect().and_then(|d| list(&d)).unwrap_or_default()
}

/// Reads what is set now.
pub fn save() -> Result<Saved> {
    let _com = Com::init();
    let desktop = connect()?;
    // SAFETY: plain queries; the strings are freed by `take_string`.
    unsafe {
        let position = desktop.GetPosition()?;
        let mut saved = Saved {
            fit: FITS.iter().find(|f| f.1 == position).map_or(Fit::Fill, |f| f.0),
            color: desktop.GetBackgroundColor()?.0,
            slideshow: vec![],
            shuffle: false,
            slide_ms: 0,
            looks: vec![],
        };
        let running = desktop.GetStatus().is_ok_and(|s| s.0 & DSS_SLIDESHOW.0 != 0);
        if let (true, Ok(items)) = (running, desktop.GetSlideshow()) {
            for i in 0..items.GetCount().unwrap_or(0) {
                let path = items.GetItemAt(i).ok().and_then(|item| take_string(item.GetDisplayName(SIGDN_FILESYSPATH)));
                saved.slideshow.extend(path.map(PathBuf::from));
            }
            let mut options = DESKTOP_SLIDESHOW_OPTIONS::default();
            let _ = desktop.GetSlideshowOptions(&mut options, &mut saved.slide_ms);
            saved.shuffle = options.0 & DSO_SHUFFLEIMAGES.0 != 0;
        }
        for monitor in list(&desktop)? {
            // An error is not the same as no picture: it would be noted as the wish of the user.
            let path = take_string(Ok(desktop.GetWallpaper(PCWSTR(HSTRING::from(&monitor.id).as_ptr()))?)).filter(|p| !p.is_empty());
            saved.looks.push((monitor.id, path.map_or(Look::Plain(saved.color), |p| Look::Picture(p.into()))));
        }
        Ok(saved)
    }
}

/// Shows these looks. Displays that are not named keep theirs. `color` is what is behind pictures that do not fill, unless a
/// look brings a colour.
pub fn show(looks: &[(String, Look)], fit: Fit, color: u32) -> Result<()> {
    let _com = Com::init();
    let desktop = connect()?;
    let color = looks.iter().find_map(|l| if let Look::Plain(c) = l.1 { Some(c) } else { None }).unwrap_or(color);
    // SAFETY: plain calls; all strings outlive them.
    unsafe {
        if desktop.GetBackgroundColor()?.0 != color {
            desktop.SetBackgroundColor(COLORREF(color))?;
        }
        let position = FITS.iter().find(|f| f.0 == fit).map_or(DWPOS_FILL, |f| f.1);
        if desktop.GetPosition()? != position {
            desktop.SetPosition(position)?;
        }
        let there = list(&desktop)?;
        let mut result = Ok(());
        let mut looks: Vec<_> = looks.iter().filter(|l| there.iter().any(|m| m.id == l.0)).collect();
        // What is for one without a name changes all of them, so it comes first.
        looks.sort_by_key(|l| !l.0.is_empty());
        for (id, look) in looks {
            let path = match look {
                Look::Picture(path) => HSTRING::from(path.as_path()),
                Look::Plain(_) => HSTRING::new(),
            };
            let name = HSTRING::from(id);
            // Without a name it is for all displays, which is right for one that has none.
            let name = if id.is_empty() { PCWSTR::null() } else { PCWSTR(name.as_ptr()) };
            // One picture that is gone must not keep the others from being shown.
            result = desktop.SetWallpaper(name, &path).and(result);
        }
        result
    }
}

/// Puts back what [`save`] has read.
pub fn restore(saved: &Saved) -> Result<()> {
    show(&saved.looks, saved.fit, saved.color)?;
    start_slideshow(saved)
}

/// Starts the slideshow of Windows again, if there was one.
pub fn start_slideshow(saved: &Saved) -> Result<()> {
    if saved.slideshow.is_empty() {
        return Ok(());
    }
    let _com = Com::init();
    let desktop = connect()?;
    // SAFETY: plain calls; the lists are freed after the array has copied them.
    unsafe {
        let lists: Vec<_> =
            saved.slideshow.iter().map(|p| ILCreateFromPathW(&HSTRING::from(p.as_path()))).filter(|l| !l.is_null()).collect();
        let pointers: Vec<_> = lists.iter().map(|l| l.cast_const()).collect();
        let items = SHCreateShellItemArrayFromIDLists(&pointers);
        lists.iter().for_each(|l| ILFree(Some(*l)));
        desktop.SetSlideshow(&items?)?;
        let options = if saved.shuffle { DSO_SHUFFLEIMAGES } else { DESKTOP_SLIDESHOW_OPTIONS(0) };
        desktop.SetSlideshowOptions(options, saved.slide_ms)
    }
}

/// Calls back when the wallpaper of Windows changes, whoever changes it. Windows has no message for that, so this waits for
/// the place in the registry where it is noted.
pub struct Watch(Arc<Event>);

struct Event(HANDLE);

// SAFETY: a handle to an event can be used from every thread.
unsafe impl Send for Event {}
// SAFETY: as above.
unsafe impl Sync for Event {}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: closed once, by the last one that has it.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Watch {
    pub fn start(wake: Wake) -> Option<Self> {
        // SAFETY: an unnamed event that stays set.
        let stop = Arc::new(Event(unsafe { CreateEventW(None, true, false, None) }.ok()?));
        let ends = stop.clone();
        std::thread::spawn(move || watch(&ends, &wake));
        Some(Self(stop))
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: the event is open.
        let _ = unsafe { SetEvent(self.0.0) };
    }
}

fn watch(stop: &Event, wake: &Wake) {
    // SAFETY: the key and the event are closed at the end; both handles stay open during the wait.
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!(r"Control Panel\Desktop"), None, KEY_NOTIFY, &mut key).is_err() {
            return;
        }
        if let Ok(changed) = CreateEventW(None, false, false, None) {
            while RegNotifyChangeKeyValue(key, false, REG_NOTIFY_CHANGE_LAST_SET, Some(changed), true).is_ok()
                && WaitForMultipleObjects(&[stop.0, changed], false, INFINITE) != WAIT_OBJECT_0
            {
                // Several values follow each other, and the picture has to be there as well.
                if WaitForSingleObject(stop.0, 400) == WAIT_OBJECT_0 {
                    break;
                }
                wake();
            }
            let _ = CloseHandle(changed);
        }
        let _ = RegCloseKey(key);
    }
}
