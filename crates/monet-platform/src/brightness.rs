//! Monitor brightness and contrast: DDC/CI for external monitors, WMI for built-in panels.
//!
//! One thread does all the slow calls. Setters only update the snapshot and leave the newest value per
//! display for that thread.

use std::{
    collections::HashMap,
    sync::{Arc, Condvar, Mutex, MutexGuard},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Devices::Display::*,
        Foundation::{ERROR_SUCCESS, HANDLE, LPARAM, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoUninitialize, EOAC_NONE,
                RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
            },
            Variant::VARIANT,
            Wmi::*,
        },
    },
    core::{BOOL, BSTR, HSTRING, PCWSTR},
};

use crate::Wake;

const WRITE_GAP: Duration = Duration::from_millis(50);
const TRIES: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// DDC/CI over the monitor cable.
    Ddc,
    /// Built-in panel, WMI.
    Panel,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Display {
    /// The monitor's device interface path: stable across restarts.
    pub id: String,
    pub name: String,
    pub control: Control,
    /// 0..1 over the monitor's own min..max.
    pub brightness: f32,
    pub contrast: Option<f32>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Displays {
    /// Only displays that really answer.
    pub list: Vec<Display>,
    /// Names of displays without brightness control.
    pub unsupported: Vec<String>,
    /// The first detection finished.
    pub ready: bool,
}

pub struct BrightnessService {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

impl BrightnessService {
    /// Returns at once; detection runs on its own thread.
    pub fn start(wake: Wake) -> Self {
        let shared = Arc::new(Shared { state: Mutex::default(), changed: Condvar::new(), wake });
        let for_worker = shared.clone();
        let worker = thread::Builder::new().name("brightness".into()).spawn(move || run(&for_worker)).ok();
        Self { shared, worker }
    }

    pub fn displays(&self) -> Arc<Displays> {
        self.shared.lock().snapshot.clone()
    }

    /// Never blocks.
    pub fn set_brightness(&self, id: &str, level: f32) {
        self.set(id, Property::Brightness, level);
    }

    /// Never blocks. Ignored for a display without contrast control.
    pub fn set_contrast(&self, id: &str, level: f32) {
        self.set(id, Property::Contrast, level);
    }

    /// Detect again, after `WM_DISPLAYCHANGE` or resume.
    pub fn refresh(&self) {
        self.shared.lock().refresh = true;
        self.shared.changed.notify_all();
    }

    fn set(&self, id: &str, property: Property, level: f32) {
        if !level.is_finite() {
            return;
        }
        let level = level.clamp(0.0, 1.0);
        let mut state = self.shared.lock();
        let known = state.snapshot.list.iter().any(|d| d.id == id && (property == Property::Brightness || d.contrast.is_some()));
        if !known {
            return;
        }
        push(&mut state.pending, id, property, level);
        let changed = show(&mut state.snapshot, id, property, level);
        drop(state);
        self.shared.changed.notify_all();
        if changed {
            (self.shared.wake)();
        }
    }
}

impl Drop for BrightnessService {
    /// Writes what is still pending, then stops.
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.changed.notify_all();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    wake: Wake,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Default)]
struct State {
    snapshot: Arc<Displays>,
    pending: Vec<Pending>,
    /// A panel's brightness changed outside: (WMI instance name, raw value).
    panel_changed: Option<(String, u32)>,
    refresh: bool,
    stop: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Property {
    Brightness,
    Contrast,
}

#[derive(Debug, PartialEq)]
struct Pending {
    id: String,
    property: Property,
    level: f32,
}

/// Keeps only the newest level per display and property.
fn push(pending: &mut Vec<Pending>, id: &str, property: Property, level: f32) {
    match pending.iter_mut().find(|p| p.id == id && p.property == property) {
        Some(p) => p.level = level,
        None => pending.push(Pending { id: id.into(), property, level }),
    }
}

/// The pending write whose monitor may be written soonest, and when.
fn next_write(pending: &[Pending], last_write: &HashMap<String, Instant>, now: Instant) -> Option<(usize, Instant)> {
    let due = |p: &Pending| last_write.get(&p.id).map_or(now, |&t| (t + WRITE_GAP).max(now));
    pending.iter().enumerate().map(|(i, p)| (i, due(p))).min_by_key(|&(_, at)| at)
}

fn show(snapshot: &mut Arc<Displays>, id: &str, property: Property, level: f32) -> bool {
    let value = |d: &Display| match property {
        Property::Brightness => Some(d.brightness),
        Property::Contrast => d.contrast,
    };
    let Some(i) = snapshot.list.iter().position(|d| d.id == id && value(d).is_some_and(|v| v != level)) else {
        return false;
    };
    let display = &mut Arc::make_mut(snapshot).list[i];
    match property {
        Property::Brightness => display.brightness = level,
        Property::Contrast => display.contrast = Some(level),
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Range {
    min: u32,
    current: u32,
    max: u32,
}

impl Range {
    fn level(self) -> f32 {
        if self.max <= self.min {
            return 0.0;
        }
        (self.current.clamp(self.min, self.max) - self.min) as f32 / (self.max - self.min) as f32
    }

    fn raw(self, level: f32) -> u32 {
        self.min + (level.clamp(0.0, 1.0) * self.max.saturating_sub(self.min) as f32).round() as u32
    }
}

enum Device {
    Ddc(Physical),
    Panel { instance: String, path: BSTR },
}

struct Monitor {
    id: String,
    device: Device,
    brightness: Range,
    contrast: Option<Range>,
}

impl Monitor {
    fn range(&mut self, property: Property) -> Option<&mut Range> {
        match property {
            Property::Brightness => Some(&mut self.brightness),
            Property::Contrast => self.contrast.as_mut(),
        }
    }

    fn write(&mut self, wmi: Option<&IWbemServices>, property: Property, level: f32) -> Result<(), ()> {
        let Some(range) = self.range(property).copied() else { return Ok(()) };
        let raw = range.raw(level);
        // Some monitors store every write in flash.
        if raw == range.current {
            return Ok(());
        }
        let written = match &self.device {
            // SAFETY: the handle is open while `Physical` lives.
            Device::Ddc(m) => unsafe {
                match property {
                    Property::Brightness => SetMonitorBrightness(m.0, raw) != 0,
                    Property::Contrast => SetMonitorContrast(m.0, raw) != 0,
                }
            },
            Device::Panel { path, .. } => wmi.is_some_and(|w| set_panel(w, path, raw).is_ok()),
        };
        if written {
            if let Some(range) = self.range(property) {
                range.current = raw;
            }
            return Ok(());
        }
        // Show what the monitor really has.
        if let Device::Ddc(m) = &self.device
            && let Some(real) = m.read(property)
            && let Some(range) = self.range(property)
        {
            *range = real;
        }
        Err(())
    }
}

struct Physical(HANDLE);

impl Physical {
    fn read(&self, property: Property) -> Option<Range> {
        for attempt in 0..TRIES {
            let mut r = Range { min: 0, current: 0, max: 0 };
            // SAFETY: an open handle and three valid out pointers.
            let ok = unsafe {
                match property {
                    Property::Brightness => GetMonitorBrightness(self.0, &mut r.min, &mut r.current, &mut r.max),
                    Property::Contrast => GetMonitorContrast(self.0, &mut r.min, &mut r.current, &mut r.max),
                }
            };
            if ok != 0 && r.max > r.min {
                return Some(r);
            }
            if attempt + 1 < TRIES {
                thread::sleep(WRITE_GAP);
            }
        }
        None
    }
}

impl Drop for Physical {
    fn drop(&mut self) {
        // SAFETY: the handle came from GetPhysicalMonitorsFromHMONITOR and is closed once.
        let _ = unsafe { DestroyPhysicalMonitor(self.0) };
    }
}

fn run(shared: &Arc<Shared>) {
    // SAFETY: balanced by CoUninitialize below, after all COM objects are dropped.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    serve(shared);
    if com {
        unsafe { CoUninitialize() };
    }
}

fn serve(shared: &Arc<Shared>) {
    let wmi = connect().ok();
    let mut monitors: Vec<Monitor> = Vec::new();
    let mut last_write: HashMap<String, Instant> = HashMap::new();
    let mut events: Option<JoinHandle<()>> = None;
    shared.lock().refresh = true;
    let mut state = shared.lock();
    loop {
        if state.refresh && !state.stop {
            state.refresh = false;
            drop(state);
            monitors.clear(); // Closes the stale handles first.
            let (found, displays) = detect(wmi.as_ref());
            monitors = found;
            if events.is_none() && monitors.iter().any(|m| matches!(m.device, Device::Panel { .. })) {
                let shared = shared.clone();
                events = thread::Builder::new().name("brightness-events".into()).spawn(move || watch_panel(&shared)).ok();
            }
            publish(shared, displays);
            state = shared.lock();
            continue;
        }
        if let Some((instance, raw)) = state.panel_changed.take() {
            let ours =
                monitors.iter_mut().find(|m| matches!(&m.device, Device::Panel { instance: i, .. } if i.eq_ignore_ascii_case(&instance)));
            // A pending write is newer than the event.
            if let Some(m) = ours
                && !state.pending.iter().any(|p| p.id == m.id)
            {
                m.brightness.current = raw;
                if show(&mut state.snapshot, &m.id, Property::Brightness, m.brightness.level()) {
                    drop(state);
                    (shared.wake)();
                    state = shared.lock();
                }
            }
            continue;
        }
        let now = Instant::now();
        match next_write(&state.pending, &last_write, now) {
            Some((i, at)) if at <= now => {
                let job = state.pending.remove(i);
                drop(state);
                let mut failed = None;
                if let Some(m) = monitors.iter_mut().find(|m| m.id == job.id) {
                    let before = m.range(job.property).map(|r| r.current);
                    let result = m.write(wmi.as_ref(), job.property, job.level);
                    if result.is_err() {
                        failed = m.range(job.property).map(|r| r.level());
                    }
                    if result.is_err() || m.range(job.property).map(|r| r.current) != before {
                        last_write.insert(job.id.clone(), Instant::now());
                    }
                }
                state = shared.lock();
                let newer = state.pending.iter().any(|p| p.id == job.id && p.property == job.property);
                if let Some(level) = failed
                    && !newer
                    && show(&mut state.snapshot, &job.id, job.property, level)
                {
                    drop(state);
                    (shared.wake)();
                    state = shared.lock();
                }
            }
            Some((_, at)) => state = shared.changed.wait_timeout(state, at - now).unwrap_or_else(|e| e.into_inner()).0,
            None if state.stop => break,
            None => state = shared.changed.wait(state).unwrap_or_else(|e| e.into_inner()),
        }
    }
    drop(state);
    if let Some(events) = events {
        let _ = events.join();
    }
}

/// Stores a detection result. Values set while it ran stay visible.
fn publish(shared: &Shared, mut displays: Displays) {
    displays.ready = true;
    let mut state = shared.lock();
    let mut snapshot = Arc::new(displays);
    for p in &state.pending {
        show(&mut snapshot, &p.id, p.property, p.level);
    }
    let changed = state.snapshot != snapshot;
    state.snapshot = snapshot;
    drop(state);
    if changed {
        (shared.wake)();
    }
}

struct Target {
    gdi: Vec<u16>,
    path: String,
    name: String,
    internal: bool,
}

fn detect(wmi: Option<&IWbemServices>) -> (Vec<Monitor>, Displays) {
    let targets = targets();
    let mut panels = if targets.iter().any(|t| t.internal) { wmi.and_then(|w| panels(w).ok()).unwrap_or_default() } else { vec![] };
    let mut monitors = Vec::new();
    let mut displays = Displays::default();
    let mut add = |t: &Target, device: Device, brightness: Range, contrast: Option<Range>| {
        displays.list.push(Display {
            id: t.path.clone(),
            name: t.name.clone(),
            control: if t.internal { Control::Panel } else { Control::Ddc },
            brightness: brightness.level(),
            contrast: contrast.map(Range::level),
        });
        monitors.push(Monitor { id: t.path.clone(), device, brightness, contrast });
    };
    let mut silent = Vec::new();
    for t in targets.iter().filter(|t| t.internal) {
        match panels.iter().position(|p| same_instance(&t.path, &p.instance)) {
            Some(i) => {
                let p = panels.swap_remove(i);
                let range = Range { min: 0, current: p.current, max: 100 };
                add(t, Device::Panel { instance: p.instance, path: p.path }, range, None);
            }
            None => silent.push(t.name.clone()),
        }
    }
    for screen in screens() {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: MONITORINFOEXW starts with MONITORINFO and cbSize says which one this is.
        if !unsafe { GetMonitorInfoW(screen, &mut info.monitorInfo) }.as_bool() {
            continue;
        }
        let gdi = until_nul(&info.szDevice);
        // One physical monitor per target of this desktop area (more than one when mirrored). There is
        // none when Windows has a path but no monitor device, e.g. with the monitor switched off.
        let mut physical = physical_monitors(screen).into_iter();
        for t in targets.iter().filter(|t| t.gdi == gdi) {
            let next = physical.next();
            if t.internal {
                continue;
            }
            match next.and_then(|m| m.read(Property::Brightness).map(|b| (m, b))) {
                Some((m, brightness)) => {
                    let contrast = m.read(Property::Contrast);
                    add(t, Device::Ddc(m), brightness, contrast);
                }
                None => silent.push(t.name.clone()),
            }
        }
    }
    displays.unsupported = silent;
    (monitors, displays)
}

fn until_nul(text: &[u16]) -> Vec<u16> {
    text.iter().copied().take_while(|&c| c != 0).collect()
}

/// The active monitors with their EDID names and device paths.
fn targets() -> Vec<Target> {
    let mut paths = Vec::new();
    // The configuration can change between the two calls, hence the retries.
    for _ in 0..TRIES {
        let (mut path_count, mut mode_count) = (0, 0);
        // SAFETY: the buffers have the sizes passed in.
        unsafe {
            if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut path_count, &mut mode_count) != ERROR_SUCCESS {
                return vec![];
            }
            paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
            let result =
                QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut path_count, paths.as_mut_ptr(), &mut mode_count, modes.as_mut_ptr(), None);
            if result == ERROR_SUCCESS {
                paths.truncate(path_count as usize);
                break;
            }
        }
        paths.clear();
    }
    let mut targets = Vec::new();
    for path in &paths {
        let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
        source.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of_val(&source) as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        };
        let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
        target.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: size_of_val(&target) as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        };
        // SAFETY: each header gives the type and size of the struct it starts.
        if unsafe { DisplayConfigGetDeviceInfo(&mut source.header) } != 0 || unsafe { DisplayConfigGetDeviceInfo(&mut target.header) } != 0
        {
            continue;
        }
        let gdi = until_nul(&source.viewGdiDeviceName);
        let mut id = String::from_utf16_lossy(&until_nul(&target.monitorDevicePath));
        if id.is_empty() {
            id = String::from_utf16_lossy(&gdi);
        }
        let internal = matches!(
            target.outputTechnology,
            DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
                | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
        );
        let mut name = String::from_utf16_lossy(&until_nul(&target.monitorFriendlyDeviceName));
        if name.is_empty() {
            name = if internal { "Built-in display".into() } else { format!("Display {}", targets.len() + 1) };
        }
        targets.push(Target { gdi, path: id, name, internal });
    }
    targets
}

fn screens() -> Vec<HMONITOR> {
    unsafe extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the Vec below, borrowed only for the duration of the enumeration.
        unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) }.push(monitor);
        true.into()
    }
    let mut list: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback gets a pointer to `list`, which outlives the call.
    let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize)) };
    list
}

fn physical_monitors(screen: HMONITOR) -> Vec<Physical> {
    let mut count = 0;
    // SAFETY: a valid out pointer, then an array of the returned size.
    if unsafe { GetNumberOfPhysicalMonitorsFromHMONITOR(screen, &mut count) }.is_err() {
        return vec![];
    }
    let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
    if unsafe { GetPhysicalMonitorsFromHMONITOR(screen, &mut monitors) }.is_err() {
        return vec![];
    }
    monitors.iter().map(|m| Physical(m.hPhysicalMonitor)).collect()
}

/// Whether a WMI instance name (`DISPLAY\ABC\4&1&UID0_0`) is the monitor at a device interface path
/// (`\\?\DISPLAY#ABC#4&1&UID0#{guid}`).
fn same_instance(device_path: &str, instance: &str) -> bool {
    let parts: Vec<&str> = device_path.trim_start_matches(r"\\?\").split('#').take(3).collect();
    let instance = instance.rsplit_once('_').map_or(instance, |(head, _)| head);
    parts.len() == 3 && parts.join("\\").eq_ignore_ascii_case(instance)
}

fn connect() -> windows::core::Result<IWbemServices> {
    // SAFETY: COM is initialised on this thread.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let empty = BSTR::new();
        let services = locator.ConnectServer(&BSTR::from(r"ROOT\WMI"), &empty, &empty, &empty, 0, &empty, None)?;
        // 10 is RPC_C_AUTHN_WINNT, 0 is RPC_C_AUTHZ_NONE.
        CoSetProxyBlanket(&services, 10, 0, PCWSTR::null(), RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
        Ok(services)
    }
}

fn property(object: &IWbemClassObject, name: &str) -> windows::core::Result<VARIANT> {
    let mut value = VARIANT::default();
    // SAFETY: `value` is an empty VARIANT that frees itself.
    unsafe { object.Get(&HSTRING::from(name), 0, &mut value, None, None)? };
    Ok(value)
}

/// All objects of a class. A machine without the class's hardware fails at the first `Next`.
fn query(wmi: &IWbemServices, class: &str) -> windows::core::Result<Vec<IWbemClassObject>> {
    let mut all = Vec::new();
    // SAFETY: plain WMI calls with valid arguments.
    unsafe {
        let found = wmi.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(format!("SELECT * FROM {class} WHERE Active = TRUE")),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )?;
        loop {
            let mut one = [None];
            let mut count = 0;
            found.Next(3000, &mut one, &mut count).ok()?;
            match one[0].take() {
                Some(object) => all.push(object),
                None => return Ok(all),
            }
        }
    }
}

struct Panel {
    instance: String,
    /// WMI path of the instance that has the set method.
    path: BSTR,
    current: u32,
}

fn panels(wmi: &IWbemServices) -> windows::core::Result<Vec<Panel>> {
    let methods = query(wmi, "WmiMonitorBrightnessMethods")?;
    let mut panels = Vec::new();
    for object in query(wmi, "WmiMonitorBrightness")? {
        let instance = BSTR::try_from(&property(&object, "InstanceName")?)?.to_string();
        let current = u32::try_from(&property(&object, "CurrentBrightness")?)?;
        let path = methods.iter().find_map(|m| {
            let same = BSTR::try_from(&property(m, "InstanceName").ok()?).ok()? == instance.as_str();
            same.then(|| BSTR::try_from(&property(m, "__PATH").ok()?).ok()).flatten()
        });
        if let Some(path) = path {
            panels.push(Panel { instance, path, current });
        }
    }
    Ok(panels)
}

fn set_panel(wmi: &IWbemServices, path: &BSTR, raw: u32) -> windows::core::Result<()> {
    // SAFETY: plain WMI calls; the VARIANTs live across the Put calls, which copy them.
    unsafe {
        let mut class = None;
        wmi.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), Default::default(), None, Some(&mut class), None)?;
        let class = class.ok_or_else(windows::core::Error::empty)?;
        let (mut signature, mut output) = (None, None);
        class.GetMethod(&HSTRING::from("WmiSetBrightness"), 0, &mut signature, &mut output)?;
        let input = signature.ok_or_else(windows::core::Error::empty)?.SpawnInstance(0)?;
        input.Put(&HSTRING::from("Timeout"), 0, &VARIANT::from(0i32), 0)?;
        input.Put(&HSTRING::from("Brightness"), 0, &VARIANT::from(raw.min(100) as u8), 0)?;
        wmi.ExecMethod(path, &BSTR::from("WmiSetBrightness"), Default::default(), None, &input, None, None)
    }
}

/// Reports brightness keys and other outside changes of a panel until the service stops.
fn watch_panel(shared: &Shared) {
    // SAFETY: balanced below, after the COM objects in `events` are dropped.
    if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
        return;
    }
    let _ = events(shared);
    unsafe { CoUninitialize() };
}

fn events(shared: &Shared) -> windows::core::Result<()> {
    let wmi = connect()?;
    // SAFETY: plain WMI calls with valid arguments.
    unsafe {
        let events = wmi.ExecNotificationQuery(
            &BSTR::from("WQL"),
            &BSTR::from("SELECT * FROM WmiMonitorBrightnessEvent"),
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )?;
        while !shared.lock().stop {
            let mut one = [None];
            let mut count = 0;
            // shortcut: wakes twice a second on laptops to see `stop`; an IWbemObjectSink would not,
            // use one if that ever shows in the idle footprint.
            events.Next(500, &mut one, &mut count).ok()?;
            let Some(event) = one[0].take() else { continue };
            let instance = BSTR::try_from(&property(&event, "InstanceName")?)?.to_string();
            let raw = u32::try_from(&property(&event, "Brightness")?)?;
            shared.lock().panel_changed = Some((instance, raw));
            shared.changed.notify_all();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_values_scale_and_round_trip() {
        let r = Range { min: 20, current: 70, max: 120 };
        assert_eq!(r.level(), 0.5);
        assert_eq!((r.raw(0.0), r.raw(0.5), r.raw(1.0), r.raw(2.0)), (20, 70, 120, 120));
        for current in 0..=255 {
            let r = Range { min: 0, current, max: 255 };
            assert_eq!(r.raw(r.level()), current);
        }
        let flat = Range { min: 7, current: 7, max: 7 };
        assert_eq!((flat.level(), flat.raw(0.8)), (0.0, 7));
    }

    #[test]
    fn only_the_newest_value_is_written_and_not_too_often() {
        let mut pending = vec![];
        for level in [0.1, 0.2, 0.3] {
            push(&mut pending, "a", Property::Brightness, level);
        }
        push(&mut pending, "a", Property::Contrast, 0.9);
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].level, 0.3);
        let now = Instant::now();
        let mut last = HashMap::from([("a".to_string(), now)]);
        assert_eq!(next_write(&pending, &last, now), Some((0, now + WRITE_GAP)));
        push(&mut pending, "b", Property::Brightness, 0.5);
        assert_eq!(next_write(&pending, &last, now), Some((2, now)));
        last.clear();
        assert_eq!(next_write(&pending, &last, now), Some((0, now)));
    }

    #[test]
    fn wmi_instance_matches_device_path() {
        let path = r"\\?\DISPLAY#SHP14BA#4&1a2b&0&UID8388688#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert!(same_instance(path, r"DISPLAY\SHP14BA\4&1a2b&0&UID8388688_0"));
        assert!(!same_instance(path, r"DISPLAY\SHP14BA\4&1a2b&0&UID1_0"));
    }

    /// Real system calls: `cargo test -p monet-platform brightness -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn wmi_answers_quickly() {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().unwrap();
        let start = Instant::now();
        let wmi = connect().unwrap();
        println!("connect {:?}", start.elapsed());
        let start = Instant::now();
        let found = panels(&wmi).map(|p| p.len());
        println!("panel query {:?}: {found:?}", start.elapsed());
        let start = Instant::now();
        let events = unsafe {
            wmi.ExecNotificationQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM WmiMonitorBrightnessEvent"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
        };
        println!("event subscription {:?}: {:?}", start.elapsed(), events.as_ref().map(|_| ()));
        if let Ok(events) = events {
            let mut one = [None];
            let mut count = 0;
            println!("event wait: {:?}", unsafe { events.Next(100, &mut one, &mut count) });
        }
    }
}
