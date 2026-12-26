//! Bluetooth: the radio, paired devices, their battery, connecting audio devices and unpairing.
//!
//! Pairing itself is left to Windows Settings (`ms-settings:bluetooth`).

use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex, MutexGuard,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use windows::{
    Devices::{
        Bluetooth::{BluetoothAdapter, BluetoothDevice, BluetoothLEDevice},
        Enumeration::{DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher},
        Radios::{Radio, RadioAccessStatus, RadioKind, RadioState},
    },
    Foundation::{IPropertyValue, IReference, TypedEventHandler},
    Win32::{
        Devices::{
            DeviceAndDriverInstallation::{
                DIGCF_ALLCLASSES, DIGCF_PRESENT, SP_DEVINFO_DATA, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
                SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW, SetupDiGetDevicePropertyW,
            },
            FunctionDiscovery::PKEY_Device_ContainerId,
            Properties::DEVPROPTYPE,
        },
        Foundation::{DEVPROPKEY, HWND},
        Media::{
            Audio::{DEVICE_STATEMASK_ALL, IDeviceTopology, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eAll},
            KernelStreaming::{
                IKsControl, KSIDENTIFIER, KSIDENTIFIER_0, KSIDENTIFIER_0_0, KSPROPERTY_ONESHOT_DISCONNECT, KSPROPERTY_ONESHOT_RECONNECT,
                KSPROPERTY_TYPE_GET, KSPROPSETID_BtAudio,
            },
        },
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, STGM_READ,
            StructuredStorage::PropVariantToGUID,
        },
    },
    core::{GUID, HSTRING, Interface, PCWSTR, PWSTR, Ref, Result, w},
};

use windows_collections::IIterable;

use crate::Wake;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Headphones,
    Speaker,
    Keyboard,
    Mouse,
    Controller,
    Phone,
    Computer,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    /// The Bluetooth address, 12 hex digits.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub connected: bool,
    /// 0..1
    pub battery: Option<f32>,
    /// `connect()` and `disconnect()` can work, i.e. audio devices.
    pub can_connect: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Power {
    #[default]
    NoAdapter,
    Off,
    On,
    /// Windows denies radio control.
    Blocked,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BluetoothState {
    pub power: Power,
    /// Paired; connected first, then by name.
    pub devices: Vec<Device>,
    /// Id of the device that is connecting or disconnecting.
    pub busy: Option<String>,
}

enum Msg {
    Changed,
    Adapter,
    Power(bool),
    Connect(String, bool),
    Forget(String),
    Stop,
}

type Snapshot = Arc<Mutex<Arc<BluetoothState>>>;

pub struct BluetoothService {
    snapshot: Snapshot,
    tx: Sender<Msg>,
    /// Disconnects when the thread ends.
    done: Receiver<()>,
}

impl BluetoothService {
    /// Returns at once; everything happens on its own thread.
    pub fn start(wake: Wake) -> Self {
        let snapshot = Snapshot::default();
        let (tx, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let (for_thread, events) = (snapshot.clone(), tx.clone());
        let _ = thread::Builder::new().name("bluetooth".into()).spawn(move || {
            let _done: Sender<()> = done_tx;
            // SAFETY: balanced by CoUninitialize after every COM object in `run` is gone.
            if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok() {
                run(&rx, &events, &for_thread, &wake);
                unsafe { CoUninitialize() };
            }
        });
        Self { snapshot, tx, done }
    }

    pub fn state(&self) -> Arc<BluetoothState> {
        lock(&self.snapshot).clone()
    }

    /// Reads everything again, battery included. Call when the panel opens.
    pub fn refresh(&self) {
        let _ = self.tx.send(Msg::Changed);
    }

    pub fn set_power(&self, on: bool) {
        let _ = self.tx.send(Msg::Power(on));
    }

    pub fn connect(&self, id: &str) {
        let _ = self.tx.send(Msg::Connect(id.into(), true));
    }

    pub fn disconnect(&self, id: &str) {
        let _ = self.tx.send(Msg::Connect(id.into(), false));
    }

    pub fn forget(&self, id: &str) {
        let _ = self.tx.send(Msg::Forget(id.into()));
    }
}

impl Drop for BluetoothService {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
        // A WinRT call in flight (unpairing) can take seconds; leave the thread to finish alone then.
        let _ = self.done.recv_timeout(Duration::from_millis(500));
    }
}

fn lock(snapshot: &Snapshot) -> MutexGuard<'_, Arc<BluetoothState>> {
    snapshot.lock().unwrap_or_else(|e| e.into_inner())
}

const QUIET: Duration = Duration::from_millis(100);
const BURST: Duration = Duration::from_millis(500);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

fn run(rx: &Receiver<Msg>, tx: &Sender<Msg>, snapshot: &Snapshot, wake: &Wake) {
    let adapters = BluetoothAdapter::GetDeviceSelector().and_then(|aqs| DeviceInformation::CreateWatcherAqsFilter(&aqs));
    let _adapters = adapters.ok().and_then(|w| Watch::new(w, tx, || Msg::Adapter).ok());
    let selector = paired_selector();
    let paired = selector.as_ref().ok().and_then(|aqs| {
        let watcher = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
            aqs,
            &properties(),
            DeviceInformationKind::AssociationEndpoint,
        );
        watcher.ok().and_then(|w| Watch::new(w, tx, || Msg::Changed).ok())
    });

    let mut radios = Radios::new(tx);
    let mut entries = Vec::new();
    // (address, wanted state, give up at)
    let mut busy: Option<(String, bool, Instant)> = None;
    loop {
        if paired.is_some()
            && let Ok(found) = selector.as_ref().map_err(Clone::clone).and_then(query)
        {
            entries = found;
        }
        if busy.as_ref().is_some_and(|(id, want, until)| {
            Instant::now() >= *until || entries.iter().any(|e: &Entry| e.device.id == *id && e.device.connected == *want)
        }) {
            busy = None;
        }
        publish(
            snapshot,
            wake,
            BluetoothState {
                power: radios.power(),
                devices: entries.iter().map(|e| e.device.clone()).collect(),
                busy: busy.as_ref().map(|b| b.0.clone()),
            },
        );

        let first = match &busy {
            Some((.., until)) => rx.recv_timeout(until.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(Into::into),
        };
        let mut next = match first {
            Ok(msg) => Some(msg),
            Err(mpsc::RecvTimeoutError::Timeout) => None,
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        };
        let burst_end = Instant::now() + BURST;
        while let Some(msg) = next {
            match msg {
                Msg::Changed => {}
                Msg::Adapter => radios = Radios::new(tx),
                Msg::Power(on) => radios.set(on),
                Msg::Connect(id, on) => {
                    if let Some(entry) = entries.iter().find(|e| e.device.id == id && e.device.can_connect && e.device.connected != on) {
                        busy = Some((id, on, Instant::now() + CONNECT_TIMEOUT));
                        let mut state = BluetoothState::clone(&lock(snapshot));
                        state.busy = busy.as_ref().map(|b| b.0.clone());
                        publish(snapshot, wake, state);
                        if !one_shot(entry.container, on) {
                            busy = None;
                        }
                    }
                }
                Msg::Forget(id) => {
                    for aep in entries.iter().filter(|e| e.device.id == id).flat_map(|e| &e.aeps) {
                        let _ = unpair(aep);
                    }
                }
                Msg::Stop => return,
            }
            next = if Instant::now() < burst_end { rx.recv_timeout(QUIET).ok() } else { None };
        }
    }
}

fn publish(snapshot: &Snapshot, wake: &Wake, state: BluetoothState) {
    let mut current = lock(snapshot);
    if **current != state {
        *current = Arc::new(state);
        drop(current);
        wake();
    }
}

/// A started watcher whose events only signal the provider's thread.
struct Watch {
    watcher: DeviceWatcher,
    added: i64,
    updated: i64,
    removed: i64,
}

impl Watch {
    fn new(watcher: DeviceWatcher, tx: &Sender<Msg>, msg: fn() -> Msg) -> Result<Self> {
        let tx_added = tx.clone();
        let added = watcher.Added(&TypedEventHandler::new(move |_: Ref<DeviceWatcher>, _: Ref<DeviceInformation>| {
            let _ = tx_added.send(msg());
            Ok(())
        }))?;
        // Updates only arrive for watchers that subscribe to them.
        let changed = |tx: Sender<Msg>| {
            TypedEventHandler::new(move |_: Ref<DeviceWatcher>, _: Ref<DeviceInformationUpdate>| {
                let _ = tx.send(msg());
                Ok(())
            })
        };
        let updated = watcher.Updated(&changed(tx.clone()))?;
        let removed = watcher.Removed(&changed(tx.clone()))?;
        watcher.Start()?;
        Ok(Self { watcher, added, updated, removed })
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        let _ = self.watcher.RemoveAdded(self.added);
        let _ = self.watcher.RemoveUpdated(self.updated);
        let _ = self.watcher.RemoveRemoved(self.removed);
        let _ = self.watcher.Stop();
    }
}

struct Radios {
    list: Vec<(Radio, Option<i64>)>,
    blocked: bool,
}

impl Radios {
    fn new(tx: &Sender<Msg>) -> Self {
        let mut list = Vec::new();
        if let Ok(all) = Radio::GetRadiosAsync().and_then(|op| op.join()) {
            for radio in all.into_iter().filter(|r| r.Kind() == Ok(RadioKind::Bluetooth)) {
                let tx = tx.clone();
                let token = radio.StateChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = tx.send(Msg::Changed);
                    Ok(())
                }));
                list.push((radio, token.ok()));
            }
        }
        // Only asks; desktop apps get the answer without a prompt.
        let blocked = Radio::RequestAccessAsync().and_then(|op| op.join()).is_ok_and(|a| a != RadioAccessStatus::Allowed);
        Self { list, blocked }
    }

    fn power(&self) -> Power {
        if self.list.is_empty() {
            Power::NoAdapter
        } else if self.blocked {
            Power::Blocked
        } else if self.list.iter().any(|(r, _)| r.State() == Ok(RadioState::On)) {
            Power::On
        } else {
            Power::Off
        }
    }

    fn set(&self, on: bool) {
        for (radio, _) in &self.list {
            let _ = radio.SetStateAsync(if on { RadioState::On } else { RadioState::Off }).and_then(|op| op.join());
        }
    }
}

impl Drop for Radios {
    fn drop(&mut self) {
        for (radio, token) in &self.list {
            if let Some(token) = token {
                let _ = radio.RemoveStateChanged(*token);
            }
        }
    }
}

fn paired_selector() -> Result<HSTRING> {
    let classic = BluetoothDevice::GetDeviceSelectorFromPairingState(true)?;
    let le = BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?;
    Ok(HSTRING::from(format!("({classic}) OR ({le})")))
}

const ADDRESS: &str = "System.Devices.Aep.DeviceAddress";
const CONNECTED: &str = "System.Devices.Aep.IsConnected";
const CONTAINER: &str = "System.Devices.Aep.ContainerId";
const CATEGORY: &str = "System.Devices.Aep.Category";
const COD_MAJOR: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
const COD_MINOR: &str = "System.Devices.Aep.Bluetooth.Cod.Minor";
const APPEARANCE: &str = "System.Devices.Aep.Bluetooth.Le.Appearance";

fn properties() -> IIterable<HSTRING> {
    let names = [ADDRESS, CONNECTED, CONTAINER, CATEGORY, COD_MAJOR, COD_MINOR, APPEARANCE];
    IIterable::from(names.map(HSTRING::from).to_vec())
}

/// One association endpoint: a device as classic or as LE.
struct Aep {
    id: String,
    address: String,
    container: Option<GUID>,
    name: String,
    kind: Kind,
    connected: bool,
}

/// One physical device.
struct Entry {
    device: Device,
    container: Option<GUID>,
    aeps: Vec<String>,
}

fn query(selector: &HSTRING) -> Result<Vec<Entry>> {
    let found = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
        selector,
        &properties(),
        DeviceInformationKind::AssociationEndpoint,
    )?
    .join()?;
    let aeps = found.into_iter().filter_map(|info| read_aep(&info).ok().flatten()).collect();
    let mut entries = merge(aeps);
    if entries.is_empty() {
        return Ok(entries);
    }
    let audio: HashSet<u128> = audio_filters().into_iter().map(|(container, _)| container.to_u128()).collect();
    let batteries = if entries.iter().any(|e| e.device.connected) { batteries() } else { HashMap::new() };
    for e in &mut entries {
        e.device.can_connect = e.container.is_some_and(|c| audio.contains(&c.to_u128()));
        // The value Windows keeps for a disconnected device is stale.
        e.device.battery = batteries.get(&e.device.id).copied().filter(|_| e.device.connected);
    }
    Ok(entries)
}

fn read_aep(info: &DeviceInformation) -> Result<Option<Aep>> {
    let map = info.Properties()?;
    let value = |key: &str| map.Lookup(&HSTRING::from(key)).ok();
    let text = value(ADDRESS).and_then(|v| v.cast::<IReference<HSTRING>>().ok()?.Value().ok());
    let Some(address) = text.and_then(|t| address_in(&t.to_string())) else { return Ok(None) };
    let number = |key: &str| {
        value(key).and_then(|v| {
            v.cast::<IPropertyValue>().ok()?.GetUInt32().ok().or_else(|| v.cast::<IPropertyValue>().ok()?.GetUInt16().ok().map(u32::from))
        })
    };
    let categories = value(CATEGORY).and_then(|v| {
        let mut array = windows::core::Array::<HSTRING>::new();
        v.cast::<IPropertyValue>().ok()?.GetStringArray(&mut array).ok()?;
        Some(array.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    });
    Ok(Some(Aep {
        id: info.Id()?.to_string(),
        address,
        container: value(CONTAINER).and_then(|v| v.cast::<IReference<GUID>>().ok()?.Value().ok()).filter(|g| *g != GUID::zeroed()),
        name: info.Name()?.to_string(),
        kind: kind_of(number(COD_MAJOR), number(COD_MINOR), number(APPEARANCE), &categories.unwrap_or_default()),
        connected: value(CONNECTED).and_then(|v| v.cast::<IReference<bool>>().ok()?.Value().ok()) == Some(true),
    }))
}

/// Class of device (classic), then GAP appearance (LE), then the shell's category.
fn kind_of(major: Option<u32>, minor: Option<u32>, appearance: Option<u32>, categories: &[String]) -> Kind {
    let minor = minor.unwrap_or(0);
    let from_class = match major.unwrap_or(0) {
        1 => Some(Kind::Computer),
        2 => Some(Kind::Phone),
        4 => match minor {
            1 | 2 | 6 => Some(Kind::Headphones),
            5 | 7 | 8 | 10 => Some(Kind::Speaker),
            _ => None,
        },
        // Peripheral: two bits for keyboard/pointing, four for the device type.
        5 => match (minor >> 4, minor & 0xF) {
            (_, 1 | 2) => Some(Kind::Controller),
            (1 | 3, _) => Some(Kind::Keyboard),
            (2, _) => Some(Kind::Mouse),
            _ => None,
        },
        _ => None,
    };
    let from_appearance = appearance.and_then(|a| match (a >> 6, a & 0x3F) {
        (0x01, _) => Some(Kind::Phone),
        (0x02, _) => Some(Kind::Computer),
        (0x0F, 1) => Some(Kind::Keyboard),
        (0x0F, 2) => Some(Kind::Mouse),
        (0x0F, 3 | 4) => Some(Kind::Controller),
        (0x21, _) => Some(Kind::Speaker),
        (0x25, _) => Some(Kind::Headphones),
        _ => None,
    });
    let from_category = || {
        categories.iter().find_map(|c| {
            let c = c.to_ascii_lowercase();
            [
                ("headphone", Kind::Headphones),
                ("headset", Kind::Headphones),
                ("speaker", Kind::Speaker),
                ("keyboard", Kind::Keyboard),
                ("mouse", Kind::Mouse),
                ("gam", Kind::Controller),
                ("phone", Kind::Phone),
                ("computer", Kind::Computer),
            ]
            .into_iter()
            .find_map(|(word, kind)| c.contains(word).then_some(kind))
        })
    };
    from_class.or(from_appearance).or_else(from_category).unwrap_or(Kind::Other)
}

/// The Bluetooth address in an AEP id, an address property or a device instance id.
fn address_in(id: &str) -> Option<String> {
    // Service GUIDs end in 12 hex digits too.
    let mut depth = 0;
    let plain: String = id
        .chars()
        .filter_map(|c| match c {
            '{' => {
                depth += 1;
                Some(' ')
            }
            '}' => {
                depth -= 1;
                Some(' ')
            }
            ':' => None,
            _ => (depth == 0).then_some(c),
        })
        .collect();
    let token = plain.split(|c: char| !c.is_ascii_hexdigit()).rfind(|t| t.len() == 12)?;
    Some(token.to_ascii_uppercase())
}

/// Joins the classic and LE sides of a device (same address or container) and sorts.
fn merge(aeps: Vec<Aep>) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for aep in aeps {
        let same = |e: &Entry| e.device.id == aep.address || (aep.container.is_some() && e.container == aep.container);
        if let Some(e) = entries.iter_mut().find(|e| same(e)) {
            e.device.connected |= aep.connected;
            if e.device.name.is_empty() {
                e.device.name = aep.name;
            }
            if e.device.kind == Kind::Other {
                e.device.kind = aep.kind;
            }
            e.container = e.container.or(aep.container);
            e.aeps.push(aep.id);
        } else {
            let device =
                Device { id: aep.address, name: aep.name, kind: aep.kind, connected: aep.connected, battery: None, can_connect: false };
            entries.push(Entry { device, container: aep.container, aeps: vec![aep.id] });
        }
    }
    entries.sort_by_cached_key(|e| (!e.device.connected, e.device.name.to_lowercase(), e.device.id.clone()));
    entries
}

fn unpair(aep: &str) -> Result<()> {
    let info = DeviceInformation::CreateFromIdAsyncWithKindAndAdditionalProperties(
        &aep.into(),
        &properties(),
        DeviceInformationKind::AssociationEndpoint,
    )?
    .join()?;
    info.Pairing()?.UnpairAsync()?.join()?;
    Ok(())
}

/// Undocumented: the battery level Windows Settings shows, kept on some of a device's nodes
/// (the hands-free one for headsets). Absent means unknown.
const BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };

fn batteries() -> HashMap<String, f32> {
    let mut found = HashMap::new();
    for enumerator in [w!("BTHENUM"), w!("BTHLE"), w!("BTHLEDEVICE")] {
        // SAFETY: the list is destroyed below; every buffer outlives its call.
        unsafe {
            let Ok(list) = SetupDiGetClassDevsW(None, enumerator, None::<HWND>, DIGCF_ALLCLASSES | DIGCF_PRESENT) else { continue };
            let mut data = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
            for index in 0.. {
                if SetupDiEnumDeviceInfo(list, index, &mut data).is_err() {
                    break;
                }
                let mut level = [0u8];
                let mut kind = DEVPROPTYPE::default();
                if SetupDiGetDevicePropertyW(list, &data, &BATTERY, &mut kind, Some(&mut level), None, 0).is_err() || level[0] > 100 {
                    continue;
                }
                let mut id = [0u16; 512];
                if SetupDiGetDeviceInstanceIdW(list, &data, Some(&mut id), None).is_ok()
                    && let Some(address) = address_in(&String::from_utf16_lossy(&id).replace('\0', " "))
                {
                    found.insert(address, f32::from(level[0]) / 100.0);
                }
            }
            let _ = SetupDiDestroyDeviceInfoList(list);
        }
    }
    found
}

/// The KS filters of the Bluetooth audio driver, with the container of the endpoint leading to each.
fn audio_filters() -> Vec<(GUID, IKsControl)> {
    // SAFETY: plain COM calls on a thread with an apartment.
    let endpoints = || unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoints = enumerator.EnumAudioEndpoints(eAll, windows::Win32::Media::Audio::DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
        let found = (0..endpoints.GetCount()?).filter_map(|i| filter_of(&enumerator, &endpoints.Item(i).ok()?).ok().flatten());
        Result::Ok(found.collect::<Vec<_>>())
    };
    endpoints().unwrap_or_default()
}

fn filter_of(enumerator: &IMMDeviceEnumerator, endpoint: &IMMDevice) -> Result<Option<(GUID, IKsControl)>> {
    // SAFETY: the string from GetDeviceIdConnectedTo is ours to free.
    unsafe {
        let topology: IDeviceTopology = endpoint.Activate(CLSCTX_ALL, None)?;
        let id: PWSTR = topology.GetConnector(0)?.GetDeviceIdConnectedTo()?;
        let name = id.to_string().unwrap_or_default().to_ascii_lowercase();
        let device = enumerator.GetDevice(PCWSTR(id.0));
        CoTaskMemFree(Some(id.0.cast()));
        // `bthenum` (A2DP) or `bthhfenum` (hands-free).
        if !name.contains(r"\bth") {
            return Ok(None);
        }
        let value = endpoint.OpenPropertyStore(STGM_READ)?.GetValue(&PKEY_Device_ContainerId)?;
        let container = PropVariantToGUID(&value)?;
        Ok(Some((container, device?.Activate(CLSCTX_ALL, None)?)))
    }
}

/// Asks the audio driver to connect or disconnect. True if any filter took the request.
fn one_shot(container: Option<GUID>, connect: bool) -> bool {
    let id = if connect { KSPROPERTY_ONESHOT_RECONNECT } else { KSPROPERTY_ONESHOT_DISCONNECT };
    let property = KSIDENTIFIER {
        Anonymous: KSIDENTIFIER_0 { Anonymous: KSIDENTIFIER_0_0 { Set: KSPROPSETID_BtAudio, Id: id.0 as u32, Flags: KSPROPERTY_TYPE_GET } },
    };
    let mut sent = false;
    for (_, filter) in audio_filters().into_iter().filter(|(c, _)| Some(*c) == container) {
        let mut returned = 0;
        // SAFETY: a property without a value; `property` outlives the call.
        sent |= unsafe { filter.KsProperty(&property, size_of::<KSIDENTIFIER>() as u32, std::ptr::null_mut(), 0, &mut returned) }.is_ok();
    }
    sent
}

#[cfg(test)]
mod tests {
    use super::*;

    fn aep(id: &str, address: &str, container: u128, name: &str, kind: Kind, connected: bool) -> Aep {
        let container = (container != 0).then(|| GUID::from_u128(container));
        Aep { id: id.into(), address: address.into(), container, name: name.into(), kind, connected }
    }

    #[test]
    fn merges_classic_and_le_and_sorts() {
        let entries = merge(vec![
            aep("c1", "AA", 0, "zeta", Kind::Other, false),
            aep("l1", "AA", 0, "zeta", Kind::Mouse, true),
            aep("c2", "BB", 7, "beta", Kind::Headphones, false),
            aep("l2", "CC", 7, "beta LE", Kind::Other, false),
            aep("c3", "DD", 0, "Alpha", Kind::Speaker, false),
        ]);
        let names: Vec<_> = entries.iter().map(|e| (e.device.name.as_str(), e.device.kind, e.device.connected, e.aeps.len())).collect();
        assert_eq!(names, [("zeta", Kind::Mouse, true, 2), ("Alpha", Kind::Speaker, false, 1), ("beta", Kind::Headphones, false, 2)]);
    }

    #[test]
    fn maps_kinds() {
        assert_eq!(kind_of(Some(4), Some(6), None, &[]), Kind::Headphones);
        assert_eq!(kind_of(Some(4), Some(5), None, &[]), Kind::Speaker);
        assert_eq!(kind_of(Some(5), Some(0x10), None, &[]), Kind::Keyboard);
        assert_eq!(kind_of(Some(5), Some(0x20), None, &[]), Kind::Mouse);
        assert_eq!(kind_of(Some(5), Some(0x02), None, &[]), Kind::Controller);
        assert_eq!(kind_of(None, None, Some(962), &[]), Kind::Mouse);
        assert_eq!(kind_of(Some(0), None, None, &["Communication.Headset.Bluetooth".into()]), Kind::Headphones);
        assert_eq!(kind_of(None, None, None, &["Audio.Headphone".into()]), Kind::Headphones);
        assert_eq!(kind_of(None, None, None, &[]), Kind::Other);
    }

    #[test]
    fn finds_addresses() {
        let some = |s: &str| Some(s.to_string());
        assert_eq!(address_in("95:05:bb:29:9f:d3"), some("9505BB299FD3"));
        assert_eq!(address_in("Bluetooth#Bluetooth00:e0:4c:00:00:01-95:05:bb:29:9f:d3"), some("9505BB299FD3"));
        assert_eq!(
            address_in(r"BTHENUM\{0000111E-0000-1000-8000-00805F9B34FB}_LOCALMFG&005D\A&25DCEA5&0&9505BB299FD3_C00000000"),
            some("9505BB299FD3")
        );
        assert_eq!(address_in(r"BTHLE\DEV_AABBCCDDEEFF\9&1C186A4B&1&AABBCCDDEEFF"), some("AABBCCDDEEFF"));
        assert_eq!(address_in(r"BTH\MS_BTHLE\9&1C186A4B&1&3"), None);
    }

    /// Reads only: prints what `connect()` would address, without sending anything.
    #[test]
    #[ignore = "needs Bluetooth hardware"]
    fn live_audio_filters() {
        // SAFETY: COM stays initialised for the life of the test thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().unwrap();
        let filters = audio_filters();
        for e in query(&paired_selector().unwrap()).unwrap() {
            let count = filters.iter().filter(|(c, _)| Some(*c) == e.container).count();
            println!("{}: {count} KS filters, {} endpoints", e.device.name, e.aeps.len());
        }
    }
}
