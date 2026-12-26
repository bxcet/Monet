//! Master volume, output devices and per-app volume of the default output (Core Audio).

mod policy_config;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl};
use windows::Win32::Media::Audio::*;
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::core::{BOOL, GUID, HSTRING, Interface, PCWSTR, PWSTR, Ref, Result, implement, w};

use crate::{Wake, lock};

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppVolume {
    pub id: String,
    pub pid: u32,
    pub name: String,
    pub exe: Option<PathBuf>,
    pub volume: f32,
    pub muted: bool,
    pub is_system_sounds: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioState {
    pub volume: f32,
    pub muted: bool,
    pub device: Option<Device>,
    pub outputs: Vec<Device>,
    /// Active or recently active sessions of the default device, one per process.
    pub apps: Vec<AppVolume>,
}

#[derive(Clone, Debug, PartialEq)]
enum Set {
    Volume(f32),
    Muted(bool),
    AppVolume(String, f32),
    AppMuted(String, bool),
    DefaultOutput(String),
}

enum Msg {
    Set(Set),
    /// Devices came, went or changed default: bind again.
    Devices,
    /// A volume or session changed: read again.
    Changed,
    Created(Session),
    Stop,
}

/// Queues a setter, replacing an unapplied one for the same target.
fn coalesce(queue: &mut Vec<Set>, set: Set) {
    queue.retain(|old| match (old, &set) {
        (Set::AppVolume(a, _), Set::AppVolume(b, _)) | (Set::AppMuted(a, _), Set::AppMuted(b, _)) => a != b,
        (old, new) => std::mem::discriminant(old) != std::mem::discriminant(new),
    });
    queue.push(set);
}

pub struct AudioService {
    tx: Sender<Msg>,
    state: Arc<Mutex<Arc<AudioState>>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioService {
    pub fn start(wake: Wake) -> Self {
        let (tx, rx) = channel();
        let state = Arc::new(Mutex::new(Arc::default()));
        let (worker_tx, worker_state) = (tx.clone(), state.clone());
        let thread = std::thread::Builder::new()
            .name("monet-audio".into())
            .spawn(move || unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    return;
                }
                let _ = run(&worker_tx, &rx, &worker_state, &wake);
                CoUninitialize();
            })
            .ok();
        Self { tx, state, thread }
    }

    pub fn state(&self) -> Arc<AudioState> {
        lock(&self.state).clone()
    }

    fn set(&self, set: Set) {
        let _ = self.tx.send(Msg::Set(set));
    }

    pub fn set_volume(&self, level: f32) {
        self.set(Set::Volume(level.clamp(0.0, 1.0)));
    }

    pub fn set_muted(&self, muted: bool) {
        self.set(Set::Muted(muted));
    }

    pub fn set_app_volume(&self, id: &str, level: f32) {
        self.set(Set::AppVolume(id.into(), level.clamp(0.0, 1.0)));
    }

    pub fn set_app_muted(&self, id: &str, muted: bool) {
        self.set(Set::AppMuted(id.into(), muted));
    }

    pub fn set_default_output(&self, device_id: &str) {
        self.set(Set::DefaultOutput(device_id.into()));
    }
}

impl Drop for AudioService {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[implement(IAudioEndpointVolumeCallback, IMMNotificationClient, IAudioSessionNotification, IAudioSessionEvents)]
struct Events(Sender<Msg>);

impl Events {
    fn send(&self, msg: Msg) -> Result<()> {
        let _ = self.0.send(msg);
        Ok(())
    }
}

impl IAudioEndpointVolumeCallback_Impl for Events_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        self.send(Msg::Changed)
    }
}

impl IMMNotificationClient_Impl for Events_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        self.send(Msg::Devices)
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        self.send(Msg::Devices)
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        self.send(Msg::Devices)
    }
    fn OnDefaultDeviceChanged(&self, flow: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if flow == eRender && role == eConsole { self.send(Msg::Devices) } else { Ok(()) }
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> Result<()> {
        // Fires constantly for unrelated properties.
        if *key == PKEY_Device_FriendlyName { self.send(Msg::Devices) } else { Ok(()) }
    }
}

impl IAudioSessionNotification_Impl for Events_Impl {
    fn OnSessionCreated(&self, session: Ref<IAudioSessionControl>) -> Result<()> {
        match session.ok().and_then(|s| s.cast()) {
            Ok(control) => self.send(Msg::Created(Session::new(control))),
            Err(_) => Ok(()),
        }
    }
}

impl IAudioSessionEvents_Impl for Events_Impl {
    fn OnDisplayNameChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        self.send(Msg::Changed)
    }
    fn OnIconPathChanged(&self, _: &PCWSTR, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnSimpleVolumeChanged(&self, _: f32, _: BOOL, _: *const GUID) -> Result<()> {
        self.send(Msg::Changed)
    }
    fn OnChannelVolumeChanged(&self, _: u32, _: *const f32, _: u32, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnGroupingParamChanged(&self, _: *const GUID, _: *const GUID) -> Result<()> {
        Ok(())
    }
    fn OnStateChanged(&self, _: AudioSessionState) -> Result<()> {
        self.send(Msg::Changed)
    }
    fn OnSessionDisconnected(&self, _: AudioSessionDisconnectReason) -> Result<()> {
        self.send(Msg::Devices)
    }
}

/// One Windows audio session. Its events only arrive while this reference is held.
struct Session {
    control: IAudioSessionControl2,
    events: Option<IAudioSessionEvents>,
    pid: u32,
    system: bool,
    name: String,
    exe: Option<PathBuf>,
}

// SAFETY: created and used only in the multithreaded apartment.
unsafe impl Send for Session {}

impl Session {
    fn new(control: IAudioSessionControl2) -> Self {
        let system = unsafe { control.IsSystemSoundsSession() } == S_OK;
        let pid = unsafe { control.GetProcessId() }.unwrap_or(0);
        Self { control, events: None, pid, system, name: String::new(), exe: None }
    }

    fn watch(&mut self, tx: &Sender<Msg>) {
        let events: IAudioSessionEvents = Events(tx.clone()).into();
        if unsafe { self.control.RegisterAudioSessionNotification(&events) }.is_ok() {
            self.events = Some(events);
        }
        self.exe = if self.system { None } else { process_path(self.pid) };
        self.name = if self.system {
            "System Sounds".into()
        } else {
            self.exe.as_deref().map(app_name).unwrap_or_else(|| format!("Process {}", self.pid))
        };
    }

    fn key(&self) -> String {
        if self.system { "system".into() } else { format!("pid:{}", self.pid) }
    }

    fn volume(&self) -> Result<ISimpleAudioVolume> {
        self.control.cast()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(e) = &self.events {
            let _ = unsafe { self.control.UnregisterAudioSessionNotification(e) };
        }
    }
}

/// The default output and everything registered on it.
struct Bound {
    device: Device,
    volume: IAudioEndpointVolume,
    volume_events: IAudioEndpointVolumeCallback,
    manager: Option<(IAudioSessionManager2, IAudioSessionNotification)>,
    sessions: Vec<Session>,
}

impl Bound {
    unsafe fn new(enumerator: &IMMDeviceEnumerator, tx: &Sender<Msg>) -> Result<Self> {
        let endpoint = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let volume: IAudioEndpointVolume = endpoint.Activate(CLSCTX_ALL, None)?;
        let volume_events: IAudioEndpointVolumeCallback = Events(tx.clone()).into();
        volume.RegisterControlChangeNotify(&volume_events)?;
        let mut bound = Self { device: describe(&endpoint, true)?, volume, volume_events, manager: None, sessions: Vec::new() };
        if let Ok(manager) = endpoint.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) {
            let notify: IAudioSessionNotification = Events(tx.clone()).into();
            let registered = manager.RegisterSessionNotification(&notify).is_ok();
            // Windows sends no creation events until the sessions have been enumerated once.
            if let Ok(list) = manager.GetSessionEnumerator() {
                for i in 0..list.GetCount().unwrap_or(0) {
                    if let Ok(control) = list.GetSession(i).and_then(|c| c.cast()) {
                        bound.add(Session::new(control), tx);
                    }
                }
            }
            if registered {
                bound.manager = Some((manager, notify));
            }
        }
        Ok(bound)
    }

    fn add(&mut self, mut session: Session, tx: &Sender<Msg>) {
        session.watch(tx);
        self.sessions.push(session);
    }

    unsafe fn apps(&mut self) -> Vec<AppVolume> {
        self.sessions.retain(|s| s.control.GetState().is_ok_and(|v| v != AudioSessionStateExpired));
        let mut apps: Vec<AppVolume> = Vec::new();
        // Active sessions first, so that theirs are the values shown for the process.
        let mut order: Vec<&Session> = self.sessions.iter().collect();
        order.sort_by_key(|s| s.control.GetState().ok() != Some(AudioSessionStateActive));
        for s in order {
            let id = s.key();
            if apps.iter().any(|a| a.id == id) {
                continue;
            }
            let Ok(v) = s.volume() else { continue };
            let display = take_string(s.control.GetDisplayName());
            let name = match display {
                // "@dll,-id" is an unresolved resource reference.
                Some(d) if !s.system && !d.is_empty() && !d.starts_with('@') => d,
                _ => s.name.clone(),
            };
            apps.push(AppVolume {
                id,
                pid: s.pid,
                name,
                exe: s.exe.clone(),
                volume: v.GetMasterVolume().unwrap_or(1.0),
                muted: v.GetMute().is_ok_and(|m| m.as_bool()),
                is_system_sounds: s.system,
            });
        }
        apps.sort_by_cached_key(|a| (!a.is_system_sounds, a.name.to_lowercase(), a.pid));
        apps
    }

    unsafe fn apply(&self, set: &Set) {
        let none = std::ptr::null();
        let _ = match set {
            Set::Volume(level) => self.volume.SetMasterVolumeLevelScalar(*level, none),
            Set::Muted(m) => self.volume.SetMute(*m, none),
            Set::AppVolume(id, level) => {
                for s in self.sessions.iter().filter(|s| s.key() == *id) {
                    let _ = s.volume().and_then(|v| v.SetMasterVolume(*level, none));
                }
                Ok(())
            }
            Set::AppMuted(id, m) => {
                for s in self.sessions.iter().filter(|s| s.key() == *id) {
                    let _ = s.volume().and_then(|v| v.SetMute(*m, none));
                }
                Ok(())
            }
            Set::DefaultOutput(id) => policy_config::set_default(id),
        };
    }
}

impl Drop for Bound {
    fn drop(&mut self) {
        unsafe {
            let _ = self.volume.UnregisterControlChangeNotify(&self.volume_events);
            if let Some((manager, notify)) = &self.manager {
                let _ = manager.UnregisterSessionNotification(notify);
            }
        }
    }
}

/// Takes ownership of a CoTaskMem string returned by Core Audio.
unsafe fn take_string(s: Result<PWSTR>) -> Option<String> {
    let p = s.ok()?;
    let out = p.to_string().ok();
    CoTaskMemFree(Some(p.0 as _));
    out
}

unsafe fn describe(device: &IMMDevice, is_default: bool) -> Result<Device> {
    let id = take_string(device.GetId()).unwrap_or_default();
    let name = device
        .OpenPropertyStore(STGM_READ)
        .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName))
        .map(|v| v.to_string())
        .unwrap_or_default();
    Ok(Device { id, name, is_default })
}

unsafe fn outputs(enumerator: &IMMDeviceEnumerator, default: Option<&str>) -> Vec<Device> {
    let Ok(list) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
        return Vec::new();
    };
    (0..list.GetCount().unwrap_or(0))
        .filter_map(|i| describe(&list.Item(i).ok()?, false).ok())
        .map(|d| Device { is_default: default == Some(d.id.as_str()), ..d })
        .collect()
}

fn process_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]).into())
    }
}

/// The executable's "File description", as the Windows mixer shows; its file name otherwise.
fn app_name(exe: &Path) -> String {
    file_description(exe).unwrap_or_else(|| exe.file_stem().unwrap_or_default().to_string_lossy().into_owned())
}

fn file_description(exe: &Path) -> Option<String> {
    let path = HSTRING::from(exe);
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr() as _).ok()?;
        let mut value = std::ptr::null_mut();
        let mut len = 0;
        let found = VerQueryValueW(data.as_ptr() as _, w!("\\VarFileInfo\\Translation"), &mut value, &mut len);
        if !found.as_bool() || len < 4 {
            return None;
        }
        let [lang, codepage] = *(value as *const [u16; 2]);
        let key = HSTRING::from(format!("\\StringFileInfo\\{lang:04x}{codepage:04x}\\FileDescription"));
        if !VerQueryValueW(data.as_ptr() as _, &key, &mut value, &mut len).as_bool() || len == 0 {
            return None;
        }
        let text = std::slice::from_raw_parts(value as *const u16, len as usize);
        let text = String::from_utf16_lossy(text).trim_end_matches('\0').trim().to_owned();
        (!text.is_empty()).then_some(text)
    }
}

unsafe fn run(tx: &Sender<Msg>, rx: &Receiver<Msg>, state: &Mutex<Arc<AudioState>>, wake: &Wake) -> Result<()> {
    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let notify: IMMNotificationClient = Events(tx.clone()).into();
    enumerator.RegisterEndpointNotificationCallback(&notify)?;
    let mut bound: Option<Bound> = None;
    let mut devices = Vec::new();
    let mut rebind = true;
    let mut queue = Vec::new();

    'outer: loop {
        if rebind {
            // Unregister before registering again.
            drop(bound.take());
            bound = Bound::new(&enumerator, tx).ok();
            devices = outputs(&enumerator, bound.as_ref().map(|b| b.device.id.as_str()));
            rebind = false;
        }
        let mut new = AudioState { outputs: devices.clone(), ..Default::default() };
        if let Some(b) = &mut bound {
            new.volume = b.volume.GetMasterVolumeLevelScalar().unwrap_or(0.0);
            new.muted = b.volume.GetMute().is_ok_and(|m| m.as_bool());
            new.device = Some(b.device.clone());
            new.apps = b.apps();
        }
        let changed = {
            let mut s = lock(state);
            let changed = **s != new;
            if changed {
                *s = Arc::new(new);
            }
            changed
        };
        if changed {
            wake();
        }

        let Ok(first) = rx.recv() else { break };
        for msg in std::iter::once(first).chain(rx.try_iter()) {
            match msg {
                Msg::Stop => break 'outer,
                Msg::Set(set) => coalesce(&mut queue, set),
                Msg::Devices => rebind = true,
                Msg::Changed => {}
                Msg::Created(session) => {
                    if let Some(b) = &mut bound {
                        b.add(session, tx);
                    }
                }
            }
        }
        for set in queue.drain(..) {
            if let Some(b) = &bound {
                b.apply(&set);
            }
        }
    }

    drop(bound);
    let _ = enumerator.UnregisterEndpointNotificationCallback(&notify);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_per_target() {
        let mut q = Vec::new();
        for set in [
            Set::Volume(0.1),
            Set::AppVolume("a".into(), 0.1),
            Set::AppVolume("b".into(), 0.2),
            Set::Muted(true),
            Set::Volume(0.3),
            Set::AppVolume("a".into(), 0.4),
        ] {
            coalesce(&mut q, set);
        }
        assert_eq!(q, [Set::AppVolume("b".into(), 0.2), Set::Muted(true), Set::Volume(0.3), Set::AppVolume("a".into(), 0.4)]);
    }
}
