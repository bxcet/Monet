//! Master volume, output devices and per-app volume of the default output; microphones: default
//! input, its volume and level, and who is recording (Core Audio).

mod policy_config;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, PROPERTYKEY, S_OK};
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl, IAudioMeterInformation,
};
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
    pub input: Option<Device>,
    pub inputs: Vec<Device>,
    pub input_volume: f32,
    pub input_muted: bool,
    /// Display names of the programs recording from any microphone now.
    pub microphone_users: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Set {
    Volume(f32),
    Muted(bool),
    AppVolume(String, f32),
    AppMuted(String, bool),
    DefaultOutput(String),
    InputVolume(f32),
    InputMuted(bool),
    DefaultInput(String),
}

enum Msg {
    Set(Set),
    /// Devices came, went or changed default: bind again.
    Devices,
    /// A volume or session changed: read again.
    Changed,
    /// Session manager slot (0: default output, then one per microphone) and its new session.
    Created(usize, Session),
    Listen,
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
    meter: Arc<Level>,
}

/// Shared with the caller so that reading the level takes no lock.
#[derive(Default)]
struct Level {
    listening: AtomicBool,
    peak: AtomicU32,
}

impl AudioService {
    pub fn start(wake: Wake) -> Self {
        let (tx, rx) = channel();
        let state = Arc::new(Mutex::new(Arc::default()));
        let meter = Arc::new(Level::default());
        let (worker_tx, worker_state, level) = (tx.clone(), state.clone(), meter.clone());
        let thread = std::thread::Builder::new()
            .name("monet-audio".into())
            .spawn(move || unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    return;
                }
                let _ = run(&worker_tx, &rx, &worker_state, &level, &wake);
                CoUninitialize();
            })
            .ok();
        Self { tx, state, thread, meter }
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

    pub fn set_input_volume(&self, level: f32) {
        self.set(Set::InputVolume(level.clamp(0.0, 1.0)));
    }

    pub fn set_input_muted(&self, muted: bool) {
        self.set(Set::InputMuted(muted));
    }

    pub fn set_default_input(&self, device_id: &str) {
        self.set(Set::DefaultInput(device_id.into()));
    }

    /// Runs the level meter of the default input. It records (and discards), so Windows shows its
    /// microphone indicator: leave it on only while a view shows the level.
    pub fn listen(&self, on: bool) {
        self.meter.listening.store(on, Relaxed);
        let _ = self.tx.send(Msg::Listen);
    }

    /// Peak of the last moment, 0 to 1; 0 when not listening. No wake: read it while drawing.
    pub fn input_level(&self) -> f32 {
        if self.meter.listening.load(Relaxed) { f32::from_bits(self.meter.peak.load(Relaxed)) } else { 0.0 }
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
struct Events(Sender<Msg>, usize);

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
        if (flow == eRender || flow == eCapture) && role == eConsole { self.send(Msg::Devices) } else { Ok(()) }
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> Result<()> {
        // Fires constantly for unrelated properties.
        if *key == PKEY_Device_FriendlyName { self.send(Msg::Devices) } else { Ok(()) }
    }
}

impl IAudioSessionNotification_Impl for Events_Impl {
    fn OnSessionCreated(&self, session: Ref<IAudioSessionControl>) -> Result<()> {
        match session.ok().and_then(|s| s.cast()) {
            Ok(control) => self.send(Msg::Created(self.1, Session::new(control))),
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
        let events: IAudioSessionEvents = Events(tx.clone(), 0).into();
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

    /// The name the session gives itself, else the program's.
    unsafe fn label(&self) -> String {
        match take_string(self.control.GetDisplayName()) {
            // "@dll,-id" is an unresolved resource reference.
            Some(d) if !self.system && !d.is_empty() && !d.starts_with('@') => d,
            _ => self.name.clone(),
        }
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

/// A default device and its volume callback.
struct Endpoint {
    device: Device,
    volume: IAudioEndpointVolume,
    events: IAudioEndpointVolumeCallback,
}

impl Endpoint {
    unsafe fn new(enumerator: &IMMDeviceEnumerator, flow: EDataFlow, tx: &Sender<Msg>) -> Result<Self> {
        let endpoint = enumerator.GetDefaultAudioEndpoint(flow, eConsole)?;
        let volume: IAudioEndpointVolume = endpoint.Activate(CLSCTX_ALL, None)?;
        let events: IAudioEndpointVolumeCallback = Events(tx.clone(), 0).into();
        volume.RegisterControlChangeNotify(&events)?;
        Ok(Self { device: describe(&endpoint, true)?, volume, events })
    }

    unsafe fn level(&self) -> (f32, bool) {
        (self.volume.GetMasterVolumeLevelScalar().unwrap_or(0.0), self.volume.GetMute().is_ok_and(|m| m.as_bool()))
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        let _ = unsafe { self.volume.UnregisterControlChangeNotify(&self.events) };
    }
}

/// The sessions of one device, kept up to date by their events.
struct Sessions {
    manager: IAudioSessionManager2,
    notify: Option<IAudioSessionNotification>,
    list: Vec<Session>,
}

impl Sessions {
    unsafe fn new(device: &IMMDevice, slot: usize, tx: &Sender<Msg>) -> Result<Self> {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let notify: IAudioSessionNotification = Events(tx.clone(), slot).into();
        let notify = manager.RegisterSessionNotification(&notify).is_ok().then_some(notify);
        let mut sessions = Self { manager, notify, list: Vec::new() };
        // Windows sends no creation events until the sessions have been enumerated once.
        if let Ok(list) = sessions.manager.GetSessionEnumerator() {
            for i in 0..list.GetCount().unwrap_or(0) {
                if let Ok(control) = list.GetSession(i).and_then(|c| c.cast()) {
                    sessions.add(Session::new(control), tx);
                }
            }
        }
        Ok(sessions)
    }

    fn add(&mut self, mut session: Session, tx: &Sender<Msg>) {
        session.watch(tx);
        self.list.push(session);
    }

    unsafe fn prune(&mut self) {
        self.list.retain(|s| s.control.GetState().is_ok_and(|v| v != AudioSessionStateExpired));
    }
}

impl Drop for Sessions {
    fn drop(&mut self) {
        if let Some(n) = &self.notify {
            let _ = unsafe { self.manager.UnregisterSessionNotification(n) };
        }
    }
}

/// One entry per active microphone: a program may record from any of them.
unsafe fn recorders(enumerator: &IMMDeviceEnumerator, tx: &Sender<Msg>) -> Vec<Sessions> {
    let Ok(list) = enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) else {
        return Vec::new();
    };
    let mut all = Vec::new();
    for i in 0..list.GetCount().unwrap_or(0) {
        // The slot is the position in `all`, so a device that fails shifts nothing.
        if let Ok(s) = list.Item(i).and_then(|d| Sessions::new(&d, all.len() + 1, tx)) {
            all.push(s);
        }
    }
    all
}

unsafe fn users(recorders: &mut [Sessions]) -> Vec<String> {
    let mut names = Vec::new();
    for sessions in recorders {
        sessions.prune();
        for s in &sessions.list {
            // Our own process only records for the level meter.
            if s.pid != std::process::id() && !s.system && s.control.GetState().ok() == Some(AudioSessionStateActive) {
                names.push(s.label());
            }
        }
    }
    names.sort_by_cached_key(|n| n.to_lowercase());
    names.dedup();
    names
}

/// A capture stream that only keeps the microphone's peak meter moving.
struct Meter {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    info: IAudioMeterInformation,
}

impl Meter {
    unsafe fn new(enumerator: &IMMDeviceEnumerator) -> Result<Self> {
        let device = enumerator.GetDefaultAudioEndpoint(eCapture, eConsole)?;
        let info = device.Activate(CLSCTX_ALL, None)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        // One second (in 100 ns units), so that a late sample never stalls the stream.
        let ready = client.Initialize(AUDCLNT_SHAREMODE_SHARED, 0, 10_000_000, 0, format, None);
        CoTaskMemFree(Some(format as _));
        ready?;
        let capture = client.GetService()?;
        client.Start()?;
        Ok(Self { client, capture, info })
    }

    /// Stores the current peak and throws the recorded audio away.
    unsafe fn sample(&self, level: &Level) {
        while self.capture.GetNextPacketSize().is_ok_and(|n| n > 0) {
            let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
            if self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None).is_err()
                || self.capture.ReleaseBuffer(frames).is_err()
            {
                break;
            }
        }
        level.peak.store(self.info.GetPeakValue().unwrap_or(0.0).to_bits(), Relaxed);
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        let _ = unsafe { self.client.Stop() };
    }
}

/// The default output, its volume and its app sessions.
struct Output {
    endpoint: Endpoint,
    sessions: Option<Sessions>,
}

impl Output {
    unsafe fn apps(&mut self) -> Vec<AppVolume> {
        let Some(sessions) = &mut self.sessions else { return Vec::new() };
        sessions.prune();
        let mut apps: Vec<AppVolume> = Vec::new();
        // Active sessions first, so that theirs are the values shown for the process.
        let mut order: Vec<&Session> = sessions.list.iter().collect();
        order.sort_by_key(|s| s.control.GetState().ok() != Some(AudioSessionStateActive));
        for s in order {
            let id = s.key();
            if apps.iter().any(|a| a.id == id) {
                continue;
            }
            let Ok(v) = s.volume() else { continue };
            apps.push(AppVolume {
                id,
                pid: s.pid,
                name: s.label(),
                exe: s.exe.clone(),
                volume: v.GetMasterVolume().unwrap_or(1.0),
                muted: v.GetMute().is_ok_and(|m| m.as_bool()),
                is_system_sounds: s.system,
            });
        }
        apps.sort_by_cached_key(|a| (!a.is_system_sounds, a.name.to_lowercase(), a.pid));
        apps
    }

    fn matching(&self, id: &str) -> impl Iterator<Item = &Session> {
        self.sessions.iter().flat_map(|s| &s.list).filter(move |s| s.key() == id)
    }
}

unsafe fn apply(set: &Set, output: Option<&Output>, input: Option<&Endpoint>) {
    let none = std::ptr::null();
    let _ = match (set, output, input) {
        (Set::Volume(level), Some(o), _) => o.endpoint.volume.SetMasterVolumeLevelScalar(*level, none),
        (Set::Muted(m), Some(o), _) => o.endpoint.volume.SetMute(*m, none),
        (Set::AppVolume(id, level), Some(o), _) => {
            for s in o.matching(id) {
                let _ = s.volume().and_then(|v| v.SetMasterVolume(*level, none));
            }
            Ok(())
        }
        (Set::AppMuted(id, m), Some(o), _) => {
            for s in o.matching(id) {
                let _ = s.volume().and_then(|v| v.SetMute(*m, none));
            }
            Ok(())
        }
        (Set::InputVolume(level), _, Some(i)) => i.volume.SetMasterVolumeLevelScalar(*level, none),
        (Set::InputMuted(m), _, Some(i)) => i.volume.SetMute(*m, none),
        (Set::DefaultOutput(id) | Set::DefaultInput(id), ..) => policy_config::set_default(id),
        _ => Ok(()),
    };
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

unsafe fn devices(enumerator: &IMMDeviceEnumerator, flow: EDataFlow, default: Option<&Endpoint>) -> Vec<Device> {
    let default = default.map(|e| e.device.id.as_str());
    let Ok(list) = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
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

unsafe fn run(tx: &Sender<Msg>, rx: &Receiver<Msg>, state: &Mutex<Arc<AudioState>>, level: &Level, wake: &Wake) -> Result<()> {
    let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
    let notify: IMMNotificationClient = Events(tx.clone(), 0).into();
    enumerator.RegisterEndpointNotificationCallback(&notify)?;
    let mut output: Option<Output> = None;
    let mut input: Option<Endpoint> = None;
    let mut recording = Vec::new();
    let (mut outputs, mut inputs) = (Vec::new(), Vec::new());
    let mut meter = None;
    let mut rebind = true;
    let mut queue = Vec::new();

    'outer: loop {
        if rebind {
            // Unregister before registering again.
            drop((output.take(), input.take(), meter.take()));
            recording.clear();
            output = Endpoint::new(&enumerator, eRender, tx).ok().map(|endpoint| {
                let device = enumerator.GetDevice(&HSTRING::from(&endpoint.device.id));
                Output { sessions: device.and_then(|d| Sessions::new(&d, 0, tx)).ok(), endpoint }
            });
            input = Endpoint::new(&enumerator, eCapture, tx).ok();
            recording = recorders(&enumerator, tx);
            outputs = devices(&enumerator, eRender, output.as_ref().map(|o| &o.endpoint));
            inputs = devices(&enumerator, eCapture, input.as_ref());
            rebind = false;
        }
        if !level.listening.load(Relaxed) {
            meter = None;
            level.peak.store(0, Relaxed);
        } else if meter.is_none() {
            meter = Meter::new(&enumerator).ok();
        }
        let mut new = AudioState { outputs: outputs.clone(), inputs: inputs.clone(), ..Default::default() };
        if let Some(o) = &mut output {
            (new.volume, new.muted) = o.endpoint.level();
            new.device = Some(o.endpoint.device.clone());
            new.apps = o.apps();
        }
        if let Some(i) = &input {
            (new.input_volume, new.input_muted) = i.level();
            new.input = Some(i.device.clone());
        }
        new.microphone_users = users(&mut recording);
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

        // The meter has no notification, so it is sampled, and only while someone listens.
        let first = loop {
            let Some(m) = &meter else { break rx.recv().ok() };
            m.sample(level);
            match rx.recv_timeout(Duration::from_millis(30)) {
                Ok(msg) => break Some(msg),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break None,
            }
        };
        let Some(first) = first else { break };
        for msg in std::iter::once(first).chain(rx.try_iter()) {
            match msg {
                Msg::Stop => break 'outer,
                Msg::Set(set) => coalesce(&mut queue, set),
                Msg::Devices => rebind = true,
                Msg::Changed | Msg::Listen => {}
                Msg::Created(slot, session) => {
                    let target = match slot.checked_sub(1) {
                        None => output.as_mut().and_then(|o| o.sessions.as_mut()),
                        Some(i) => recording.get_mut(i),
                    };
                    if let Some(sessions) = target {
                        sessions.add(session, tx);
                    }
                }
            }
        }
        for set in queue.drain(..) {
            apply(&set, output.as_ref(), input.as_ref());
        }
    }

    drop((output, input, meter, recording));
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
            Set::InputVolume(0.5),
            Set::Volume(0.3),
            Set::InputVolume(0.6),
            Set::AppVolume("a".into(), 0.4),
        ] {
            coalesce(&mut q, set);
        }
        assert_eq!(
            q,
            [Set::AppVolume("b".into(), 0.2), Set::Muted(true), Set::Volume(0.3), Set::InputVolume(0.6), Set::AppVolume("a".into(), 0.4)]
        );
    }
}
