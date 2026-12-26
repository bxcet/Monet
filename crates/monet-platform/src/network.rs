//! Network connection (WinRT `NetworkInformation`) and Wi-Fi (`wlanapi`).
//!
//! One thread owns every system call. Setters and callbacks only send it a message.

use std::{
    ffi::c_void,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use windows::{
    Networking::{
        Connectivity::{
            ConnectionProfile, NetworkConnectivityLevel, NetworkCostType, NetworkInformation, NetworkStatusChangedEventHandler,
        },
        HostNameType,
    },
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, HANDLE},
        NetworkManagement::{
            IpHelper::{ConvertInterfaceGuidToLuid, GetIfEntry2, MIB_IF_ROW2},
            WiFi::*,
        },
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
    core::{GUID, HSTRING, PCWSTR},
};

use crate::Wake;

/// Events arrive in bursts; one refresh serves them all.
const SETTLE: Duration = Duration::from_millis(200);
const JOIN_TIMEOUT: Duration = Duration::from_secs(30);
const IN_SETTINGS: &str = "Set this network up in Windows settings";
const WRONG_KEY: &str = "Wrong password";
const FAILED: &str = "Could not connect";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    None,
    Ethernet,
    Wifi,
    /// Mobile broadband, tethering, VPN only.
    Other,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Connection {
    pub link: Link,
    /// Network name, SSID for Wi-Fi.
    pub name: String,
    pub internet: bool,
    pub metered: bool,
    /// IPv4, else IPv6.
    pub address: Option<String>,
    pub speed_mbps: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    Personal,
    Enterprise,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub ssid: String,
    /// 0..1.
    pub signal: f32,
    pub security: Security,
    /// Windows has a profile.
    pub known: bool,
    pub connected: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wifi {
    #[default]
    NoAdapter,
    HardwareOff,
    Off,
    On,
    /// Windows denies network names without location access.
    NeedsPermission,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NetworkState {
    pub connection: Connection,
    pub wifi: Wifi,
    /// One per SSID, connected first, then by signal. Empty until the first `scan`.
    pub networks: Vec<Network>,
    pub joining: Option<String>,
    /// Short text for the user about the last failed join.
    pub error: Option<String>,
}

pub struct NetworkService {
    state: Arc<Mutex<Arc<NetworkState>>>,
    tx: Sender<Msg>,
    worker: Option<JoinHandle<()>>,
}

impl NetworkService {
    /// Returns at once.
    pub fn start(wake: Wake) -> Self {
        let state = Arc::<Mutex<Arc<NetworkState>>>::default();
        let (tx, rx) = channel();
        let (shared, events) = (state.clone(), tx.clone());
        let worker = thread::Builder::new().name("network".into()).spawn(move || run(events, rx, &shared, &wake)).ok();
        Self { state, tx, worker }
    }

    pub fn state(&self) -> Arc<NetworkState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Looks for networks. The first call also starts listing them, which needs location access.
    pub fn scan(&self) {
        self.send(Msg::Scan);
    }

    pub fn set_wifi(&self, on: bool) {
        self.send(Msg::SetWifi(on));
    }

    /// The password is ignored for a known network.
    pub fn connect(&self, ssid: &str, password: Option<String>) {
        self.send(Msg::Connect(ssid.into(), password.map(|p| Secret(p.into_bytes()))));
    }

    pub fn disconnect(&self) {
        self.send(Msg::Disconnect);
    }

    pub fn forget(&self, ssid: &str) {
        self.send(Msg::Forget(ssid.into()));
    }

    fn send(&self, msg: Msg) {
        let _ = self.tx.send(msg);
    }
}

impl Drop for NetworkService {
    fn drop(&mut self) {
        self.send(Msg::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

enum Msg {
    Scan,
    SetWifi(bool),
    Connect(String, Option<Secret>),
    Disconnect,
    Forget(String),
    /// Windows says the network status changed.
    Changed,
    /// Something about the adapter, its radio, the profiles or the networks in range changed.
    Wlan,
    /// One try to connect failed; Windows may go on with the next one.
    Attempt {
        profile: String,
        reason: u32,
    },
    Joined {
        profile: String,
        reason: u32,
    },
    Stop,
}

/// A buffer that is overwritten when dropped. No `Debug`, on purpose.
struct Secret<T: Copy + Default = u8>(Vec<T>);

impl<T: Copy + Default> Drop for Secret<T> {
    fn drop(&mut self) {
        for v in &mut self.0 {
            // SAFETY: a valid, exclusive reference; volatile so the write is not optimised away.
            unsafe { std::ptr::write_volatile(v, T::default()) };
        }
    }
}

fn run(tx: Sender<Msg>, rx: Receiver<Msg>, shared: &Mutex<Arc<NetworkState>>, wake: &Wake) {
    // SAFETY: first COM call on this thread; balanced below.
    let apartment = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    let events = tx.clone();
    let token = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(move |_| {
        let _ = events.send(Msg::Changed);
        Ok(())
    }));

    let mut worker = Worker { wlan: Wlan::open(&tx), tx, seen: Vec::new(), listening: false, denied: false, join: None, error: None };
    let mut due = Some(Instant::now());
    loop {
        let next = [due, worker.join.as_ref().map(|j| j.deadline)].into_iter().flatten().min();
        let msg = match next {
            Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match msg {
            Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(msg) => {
                worker.handle(msg);
                due.get_or_insert_with(|| Instant::now() + SETTLE);
            }
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = Instant::now();
        if worker.join.as_ref().is_some_and(|j| j.deadline <= now) {
            worker.timed_out();
            due = Some(now);
        }
        if due.is_some_and(|at| at <= now) {
            due = None;
            let new = worker.snapshot();
            let mut state = shared.lock().unwrap_or_else(|e| e.into_inner());
            if **state != new {
                *state = Arc::new(new);
                drop(state);
                wake();
            }
        }
    }

    if let Ok(token) = token {
        let _ = NetworkInformation::RemoveNetworkStatusChanged(token);
    }
    drop(worker);
    if apartment.is_ok() {
        // SAFETY: matches the successful `RoInitialize`.
        unsafe { RoUninitialize() };
    }
}

struct Join {
    ssid: String,
    profile: String,
    /// This call wrote the profile, so it goes again when joining fails.
    created: bool,
    /// A try failed because of the password. The final reason is often a general one.
    wrong_key: bool,
    deadline: Instant,
}

struct Worker {
    tx: Sender<Msg>,
    wlan: Option<Wlan>,
    seen: Vec<Seen>,
    /// `scan` was called at least once. Before that nothing location-gated runs.
    listening: bool,
    denied: bool,
    join: Option<Join>,
    error: Option<String>,
}

impl Worker {
    fn handle(&mut self, msg: Msg) {
        // The WLAN service may have started, or an adapter appeared, since the last try.
        if matches!(msg, Msg::Changed | Msg::Scan) && self.adapter().is_none() {
            self.wlan = Wlan::open(&self.tx);
        }
        match msg {
            Msg::Scan => {
                self.listening = true;
                self.denied = false;
                self.error = None;
                if let Some((wlan, id)) = self.adapter() {
                    self.denied = wlan.scan(&id) == ERROR_ACCESS_DENIED.0;
                }
                self.list();
            }
            Msg::SetWifi(on) => {
                let done = self.adapter().is_none_or(|(wlan, id)| wlan.set_radio(&id, on));
                self.error = (!done).then(|| "Windows did not allow switching Wi-Fi".into());
            }
            Msg::Connect(ssid, password) => self.connect(ssid, password),
            Msg::Disconnect => {
                self.give_up();
                if let Some((wlan, id)) = self.adapter() {
                    wlan.disconnect(&id);
                }
            }
            Msg::Forget(ssid) => {
                if self.join.as_ref().is_some_and(|j| j.ssid == ssid) {
                    self.join = None;
                }
                if let Some((wlan, id)) = self.adapter() {
                    let profile = self.seen.iter().find(|s| s.network.ssid == ssid && !s.profile.is_empty());
                    wlan.delete_profile(&id, profile.map_or(&ssid, |s| &s.profile));
                    self.list();
                }
            }
            // Scan results, connection made or lost, adapter or profile changes.
            Msg::Wlan => self.list(),
            Msg::Attempt { profile, reason } => {
                if let Some(join) = self.join.as_mut().filter(|j| j.profile == profile) {
                    join.wrong_key |= wrong_key(reason);
                }
            }
            Msg::Joined { profile, reason } => {
                if self.join.as_ref().is_some_and(|j| j.profile == profile) {
                    if reason == WLAN_REASON_CODE_SUCCESS {
                        self.join = None;
                    } else {
                        let guessed = self.join.as_ref().is_some_and(|j| j.wrong_key);
                        self.error = Some(if guessed { WRONG_KEY } else { reason_text(reason) }.into());
                        self.give_up();
                    }
                }
                self.list();
            }
            Msg::Changed | Msg::Stop => {}
        }
    }

    /// Ends joining. A profile that was written for it goes too, or a wrong password would count as a saved network.
    fn give_up(&mut self) {
        if let Some(join) = self.join.take().filter(|j| j.created)
            && let Some((wlan, id)) = self.adapter()
        {
            wlan.delete_profile(&id, &join.profile);
        }
    }

    /// Windows never said how joining ended.
    fn timed_out(&mut self) {
        self.list();
        let connected = |j: &Join| self.seen.iter().any(|s| s.network.connected && s.network.ssid == j.ssid);
        if self.join.as_ref().is_some_and(connected) {
            self.join = None;
        } else {
            self.error = Some(FAILED.into());
            self.give_up();
            self.list();
        }
    }

    /// The first Wi-Fi interface.
    // shortcut: a second Wi-Fi adapter is ignored; add an interface choice if someone has two.
    fn adapter(&self) -> Option<(&Wlan, GUID)> {
        let wlan = self.wlan.as_ref()?;
        Some((wlan, wlan.interface()?))
    }

    fn list(&mut self) {
        if !self.listening || self.denied {
            return;
        }
        let result = match self.adapter() {
            Some((wlan, id)) if wlan.radio(&id) == Wifi::On => wlan.networks(&id),
            _ => Ok(Vec::new()),
        };
        match result {
            Ok(seen) => self.seen = merge(seen),
            Err(code) => {
                self.denied = code == ERROR_ACCESS_DENIED.0;
                self.seen.clear();
            }
        }
    }

    fn connect(&mut self, ssid: String, password: Option<Secret>) {
        self.give_up();
        self.error = None;
        match self.try_connect(&ssid, password) {
            Ok((profile, created)) => {
                self.join = Some(Join { ssid, profile, created, wrong_key: false, deadline: Instant::now() + JOIN_TIMEOUT })
            }
            Err(text) => self.error = Some(text.into()),
        }
    }

    /// Returns the profile name and whether this call created it.
    fn try_connect(&self, ssid: &str, password: Option<Secret>) -> Result<(String, bool), &'static str> {
        let (wlan, id) = self.adapter().ok_or("No Wi-Fi adapter")?;
        let seen = self.seen.iter().find(|s| s.network.ssid == ssid).ok_or("Network is not in range")?;
        let (profile, created) = if seen.network.known {
            (seen.profile.clone(), false)
        } else {
            let auth = profile_auth(seen.auth, seen.cipher).ok_or(IN_SETTINGS)?;
            let name = profile_name(ssid);
            let xml = profile_xml(&name, &seen.raw, auth, password.as_ref().map(|p| p.0.as_slice()))?;
            let created = wlan.set_profile(&id, &xml)?;
            (name, created)
        };
        if wlan.connect(&id, &profile) != ERROR_SUCCESS.0 {
            if created {
                wlan.delete_profile(&id, &profile);
            }
            return Err(FAILED);
        }
        Ok((profile, created))
    }

    fn snapshot(&mut self) -> NetworkState {
        let wifi = match self.adapter() {
            None => Wifi::NoAdapter,
            Some((wlan, id)) => match wlan.radio(&id) {
                Wifi::On if self.denied => Wifi::NeedsPermission,
                radio => radio,
            },
        };
        if wifi != Wifi::On {
            self.seen.clear();
        }
        let networks: Vec<Network> = self.seen.iter().map(|s| s.network.clone()).collect();
        let mut connection = connection().unwrap_or_default();
        if connection.link == Link::Wifi
            && let Some(network) = networks.iter().find(|n| n.connected)
        {
            connection.name.clone_from(&network.ssid);
        }
        NetworkState { connection, wifi, networks, joining: self.join.as_ref().map(|j| j.ssid.clone()), error: self.error.clone() }
    }
}

struct Candidate {
    profile: ConnectionProfile,
    id: GUID,
    row: Option<MIB_IF_ROW2>,
    level: NetworkConnectivityLevel,
    /// Hardware first, then the internet route, then internet access.
    rank: (bool, bool, bool),
}

/// The physical link, even under a VPN; a virtual one only if it carries the internet route.
fn connection() -> windows::core::Result<Connection> {
    let route = NetworkInformation::GetInternetConnectionProfile().ok();
    let route_id = route.as_ref().and_then(|p| p.NetworkAdapter().ok()?.NetworkAdapterId().ok());
    let mut best: Option<Candidate> = None;
    for profile in NetworkInformation::GetConnectionProfiles()? {
        let (Ok(level), Ok(adapter)) = (profile.GetNetworkConnectivityLevel(), profile.NetworkAdapter()) else { continue };
        if level == NetworkConnectivityLevel::None {
            continue;
        }
        let Ok(id) = adapter.NetworkAdapterId() else { continue };
        let row = interface_row(&id);
        // Bit 0 is `HardwareInterface`.
        let hardware = row.as_ref().is_some_and(|r| r.InterfaceAndOperStatusFlags._bitfield & 1 != 0);
        let routed = route_id == Some(id);
        let rank = (hardware, routed, level == NetworkConnectivityLevel::InternetAccess);
        if (hardware || routed) && best.as_ref().is_none_or(|b| rank > b.rank) {
            best = Some(Candidate { profile, id, row, level, rank });
        }
    }
    let Some(best) = best else { return Ok(Connection::default()) };

    let routed_internet =
        route.and_then(|p| p.GetNetworkConnectivityLevel().ok()).is_some_and(|l| l == NetworkConnectivityLevel::InternetAccess);
    let metered = best.profile.GetConnectionCost().is_ok_and(|c| {
        c.NetworkCostType().is_ok_and(|t| t == NetworkCostType::Fixed || t == NetworkCostType::Variable)
            || c.Roaming().unwrap_or(false)
            || c.OverDataLimit().unwrap_or(false)
    });
    Ok(Connection {
        link: link_of(best.profile.NetworkAdapter()?.IanaInterfaceType()?, best.rank.0),
        name: best.profile.ProfileName()?.to_string(),
        internet: best.level == NetworkConnectivityLevel::InternetAccess || routed_internet,
        metered,
        address: address(&best.id),
        speed_mbps: best.row.and_then(|r| mbps(r.TransmitLinkSpeed)),
    })
}

/// IANA types: 6 Ethernet, 71 Wi-Fi. A Hyper-V switch reports 6 without being hardware.
fn link_of(iana: u32, hardware: bool) -> Link {
    match iana {
        71 if hardware => Link::Wifi,
        6 => Link::Ethernet,
        _ => Link::Other,
    }
}

fn mbps(bits_per_second: u64) -> Option<u32> {
    // Windows reports all ones for an unknown speed.
    (bits_per_second != u64::MAX).then(|| u32::try_from(bits_per_second / 1_000_000).ok()).flatten().filter(|&m| m > 0)
}

fn interface_row(id: &GUID) -> Option<MIB_IF_ROW2> {
    let mut row = MIB_IF_ROW2::default();
    // SAFETY: both calls get a valid GUID and a row owned here.
    unsafe {
        ConvertInterfaceGuidToLuid(id, &mut row.InterfaceLuid).ok().ok()?;
        GetIfEntry2(&mut row).ok().ok()?;
    }
    Some(row)
}

fn address(id: &GUID) -> Option<String> {
    let mut best: Option<(u8, String)> = None;
    for host in NetworkInformation::GetHostNames().ok()? {
        let Ok(adapter) = host.IPInformation().and_then(|i| i.NetworkAdapter()) else { continue };
        if adapter.NetworkAdapterId().ok() != Some(*id) {
            continue;
        }
        let (Ok(kind), Ok(name)) = (host.Type(), host.DisplayName()) else { continue };
        let name = name.to_string();
        let rank = match kind {
            HostNameType::Ipv4 => 0,
            HostNameType::Ipv6 if !name.starts_with("fe80") => 1,
            HostNameType::Ipv6 => 2,
            _ => continue,
        };
        if best.as_ref().is_none_or(|(r, _)| rank < *r) {
            best = Some((rank, name));
        }
    }
    best.map(|(_, name)| name)
}

struct Seen {
    network: Network,
    raw: Vec<u8>,
    profile: String,
    auth: DOT11_AUTH_ALGORITHM,
    cipher: DOT11_CIPHER_ALGORITHM,
}

/// One entry per SSID, without hidden ones: connected first, then by signal.
fn merge(mut seen: Vec<Seen>) -> Vec<Seen> {
    // Hidden networks send an empty name or zeros.
    seen.retain(|s| s.network.ssid.chars().any(|c| c != '\0'));
    // The strongest entry decides the security.
    seen.sort_by(|a, b| b.network.signal.total_cmp(&a.network.signal));
    let mut list: Vec<Seen> = Vec::with_capacity(seen.len());
    for s in seen {
        match list.iter_mut().find(|l| l.network.ssid == s.network.ssid) {
            Some(l) => {
                l.network.connected |= s.network.connected;
                l.network.known |= s.network.known;
                if l.profile.is_empty() {
                    l.profile = s.profile;
                }
            }
            None => list.push(s),
        }
    }
    // Stable: the signal order stays within each half.
    list.sort_by_key(|s| !s.network.connected);
    list
}

fn signal(quality: u32) -> f32 {
    quality.min(100) as f32 / 100.0
}

fn security(secured: bool, auth: DOT11_AUTH_ALGORITHM) -> Security {
    match auth {
        _ if !secured => Security::Open,
        DOT11_AUTH_ALGO_OWE => Security::Open,
        DOT11_AUTH_ALGO_WPA | DOT11_AUTH_ALGO_RSNA | DOT11_AUTH_ALGO_WPA3 | DOT11_AUTH_ALGO_WPA3_ENT => Security::Enterprise,
        _ => Security::Personal,
    }
}

/// `authentication` and `encryption` of a profile we can write; `None` for WEP and enterprise.
fn profile_auth(auth: DOT11_AUTH_ALGORITHM, cipher: DOT11_CIPHER_ALGORITHM) -> Option<(&'static str, &'static str)> {
    let tkip_or_aes = if cipher == DOT11_CIPHER_ALGO_CCMP { "AES" } else { "TKIP" };
    match auth {
        DOT11_AUTH_ALGO_80211_OPEN if cipher == DOT11_CIPHER_ALGO_NONE => Some(("open", "none")),
        DOT11_AUTH_ALGO_OWE => Some(("OWE", "AES")),
        DOT11_AUTH_ALGO_WPA_PSK => Some(("WPAPSK", tkip_or_aes)),
        DOT11_AUTH_ALGO_RSNA_PSK => Some(("WPA2PSK", "AES")),
        DOT11_AUTH_ALGO_WPA3_SAE => Some(("WPA3SAE", "AES")),
        _ => None,
    }
}

/// The key type, if the password can be one. 64 hex digits are a raw key, which SAE does not take.
fn key_type(password: &[u8], sae: bool) -> Result<&'static str, &'static str> {
    if password.len() == 64 && password.iter().all(u8::is_ascii_hexdigit) && !sae {
        Ok("networkKey")
    } else if (8..=63).contains(&password.len()) && password.iter().all(|b| (b' '..=b'~').contains(b)) {
        Ok("passPhrase")
    } else {
        Err("The password must be 8 to 63 characters")
    }
}

fn escape(out: &mut Vec<u8>, text: &[u8]) {
    for &b in text {
        match b {
            b'&' => out.extend_from_slice(b"&amp;"),
            b'<' => out.extend_from_slice(b"&lt;"),
            b'>' => out.extend_from_slice(b"&gt;"),
            b'"' => out.extend_from_slice(b"&quot;"),
            b'\'' => out.extend_from_slice(b"&apos;"),
            _ => out.push(b),
        }
    }
}

/// XML 1.0 has no way to carry control characters; the hex form in the profile keeps the exact SSID.
fn profile_name(ssid: &str) -> String {
    ssid.chars().map(|c| if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') { '\u{fffd}' } else { c }).collect()
}

/// UTF-8 XML. It holds the password, hence `Secret` and a buffer that never reallocates.
/// `name` comes from [`profile_name`].
fn profile_xml(name: &str, raw: &[u8], (auth, cipher): (&str, &str), password: Option<&[u8]>) -> Result<Secret, &'static str> {
    let key = match password {
        _ if matches!(auth, "open" | "OWE") => None,
        Some(p) if !p.is_empty() => Some((key_type(p, auth == "WPA3SAE")?, p)),
        _ => return Err("Enter the password"),
    };
    let hex: String = raw.iter().map(|b| format!("{b:02X}")).collect();
    let mode = if key.is_some() { "auto" } else { "manual" };

    let mut xml = Secret(Vec::with_capacity(2048));
    let out = &mut xml.0;
    let mut put = |s: &str| out.extend_from_slice(s.as_bytes());
    put(r#"<?xml version="1.0"?><WLANProfile xmlns="http://www.microsoft.com/networking/WLAN/profile/v1"><name>"#);
    escape(out, name.as_bytes());
    let mut put = |s: &str| out.extend_from_slice(s.as_bytes());
    put("</name><SSIDConfig><SSID><hex>");
    put(&hex);
    put("</hex><name>");
    escape(out, name.as_bytes());
    let mut put = |s: &str| out.extend_from_slice(s.as_bytes());
    put("</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>");
    put(mode);
    put("</connectionMode><MSM><security><authEncryption><authentication>");
    put(auth);
    put("</authentication><encryption>");
    put(cipher);
    put("</encryption><useOneX>false</useOneX></authEncryption>");
    if let Some((kind, password)) = key {
        put("<sharedKey><keyType>");
        put(kind);
        put("</keyType><protected>false</protected><keyMaterial>");
        escape(out, password);
        out.extend_from_slice(b"</keyMaterial></sharedKey>");
    }
    out.extend_from_slice(b"</security></MSM></WLANProfile>");
    Ok(xml)
}

fn wrong_key(reason: u32) -> bool {
    matches!(reason, WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED | WLAN_REASON_CODE_MSMSEC_KEY_FORMAT)
}

fn reason_text(reason: u32) -> &'static str {
    match reason {
        r if wrong_key(r) => WRONG_KEY,
        WLAN_REASON_CODE_NETWORK_NOT_AVAILABLE => "Network is not in range",
        WLAN_REASON_CODE_NETWORK_NOT_COMPATIBLE => IN_SETTINGS,
        _ => FAILED,
    }
}

/// The radio over all PHYs, as (software on, hardware on).
fn radio_state(phys: impl Iterator<Item = (bool, bool)> + Clone) -> Wifi {
    if phys.clone().next().is_some() && phys.clone().all(|(_, hardware)| !hardware) {
        Wifi::HardwareOff
    } else if phys.clone().next().is_some() && phys.clone().all(|(software, hardware)| !software || !hardware) {
        Wifi::Off
    } else {
        Wifi::On
    }
}

fn wide_str(buffer: &[u16]) -> String {
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..len])
}

/// Memory that `wlanapi` allocated.
struct WlanMemory<T>(*mut T);

impl<T> Drop for WlanMemory<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: allocated by wlanapi and freed once.
            unsafe { WlanFreeMemory(self.0.cast()) };
        }
    }
}

/// An open client with notifications. Every method returns at once.
struct Wlan {
    handle: HANDLE,
    /// The callback's context, alive until the handle is closed.
    _events: Box<Sender<Msg>>,
}

impl Wlan {
    /// `None` when the WLAN service is not running.
    fn open(tx: &Sender<Msg>) -> Option<Self> {
        let (mut version, mut handle) = (0, HANDLE::default());
        // SAFETY: valid out pointers.
        if unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) } != ERROR_SUCCESS.0 {
            return None;
        }
        let events = Box::new(tx.clone());
        let context: *const Sender<Msg> = &*events;
        // SAFETY: `context` outlives the registration, which `Drop` ends before the box goes.
        unsafe {
            WlanRegisterNotification(
                handle,
                WLAN_NOTIFICATION_SOURCE_ACM | WLAN_NOTIFICATION_SOURCE_MSM,
                false,
                Some(notify),
                Some(context.cast()),
                None,
                None,
            );
        }
        Some(Self { handle, _events: events })
    }

    fn interface(&self) -> Option<GUID> {
        let mut list = WlanMemory::<WLAN_INTERFACE_INFO_LIST>(std::ptr::null_mut());
        // SAFETY: the list is read only after success and freed by `WlanMemory`.
        unsafe {
            if WlanEnumInterfaces(self.handle, None, &mut list.0) != ERROR_SUCCESS.0 || list.0.is_null() || (*list.0).dwNumberOfItems == 0 {
                return None;
            }
            Some((*list.0).InterfaceInfo[0].InterfaceGuid)
        }
    }

    fn radio_phys(&self, id: &GUID) -> Vec<WLAN_PHY_RADIO_STATE> {
        let (mut size, mut data) = (0, WlanMemory::<c_void>(std::ptr::null_mut()));
        // SAFETY: the data is checked for size before it is read as a radio state.
        unsafe {
            let code = WlanQueryInterface(self.handle, id, wlan_intf_opcode_radio_state, None, &mut size, &mut data.0, None);
            if code != ERROR_SUCCESS.0 || data.0.is_null() {
                return Vec::new();
            }
            // Windows may return only the entries in use instead of the whole array.
            let header = std::mem::offset_of!(WLAN_RADIO_STATE, PhyRadioState);
            let fit = (size as usize).saturating_sub(header) / size_of::<WLAN_PHY_RADIO_STATE>();
            if fit == 0 {
                return Vec::new();
            }
            let state = data.0.cast::<WLAN_RADIO_STATE>();
            let count = fit.min((*state).dwNumberOfPhys as usize);
            let first = (&raw const (*state).PhyRadioState).cast::<WLAN_PHY_RADIO_STATE>();
            std::slice::from_raw_parts(first, count).to_vec()
        }
    }

    fn radio(&self, id: &GUID) -> Wifi {
        radio_state(
            self.radio_phys(id)
                .iter()
                .map(|p| (p.dot11SoftwareRadioState != dot11_radio_state_off, p.dot11HardwareRadioState != dot11_radio_state_off)),
        )
    }

    /// Returns whether Windows accepted it for every part of the adapter.
    fn set_radio(&self, id: &GUID, on: bool) -> bool {
        let mut done = true;
        for mut phy in self.radio_phys(id) {
            phy.dot11SoftwareRadioState = if on { dot11_radio_state_on } else { dot11_radio_state_off };
            // SAFETY: the data is one `WLAN_PHY_RADIO_STATE` of the size given.
            let code = unsafe {
                WlanSetInterface(self.handle, id, wlan_intf_opcode_radio_state, size_of_val(&phy) as u32, (&raw const phy).cast(), None)
            };
            done &= code == ERROR_SUCCESS.0;
        }
        done
    }

    fn scan(&self, id: &GUID) -> u32 {
        // SAFETY: valid handle and GUID.
        unsafe { WlanScan(self.handle, id, None, None, None) }
    }

    fn networks(&self, id: &GUID) -> Result<Vec<Seen>, u32> {
        let mut list = WlanMemory::<WLAN_AVAILABLE_NETWORK_LIST>(std::ptr::null_mut());
        // SAFETY: after success the list holds `dwNumberOfItems` entries behind the first one.
        unsafe {
            let code = WlanGetAvailableNetworkList(self.handle, id, 0, None, &mut list.0);
            if code != ERROR_SUCCESS.0 || list.0.is_null() {
                return Err(code);
            }
            let first = (&raw const (*list.0).Network).cast::<WLAN_AVAILABLE_NETWORK>();
            let entries = std::slice::from_raw_parts(first, (*list.0).dwNumberOfItems as usize);
            Ok(entries.iter().map(seen).collect())
        }
    }

    /// `Ok(false)` if a profile of that name already exists; it is left as it is.
    fn set_profile(&self, id: &GUID, xml: &Secret) -> Result<bool, &'static str> {
        let text = std::str::from_utf8(&xml.0).map_err(|_| FAILED)?;
        let mut wide = Secret::<u16>(Vec::with_capacity(text.len() + 1));
        wide.0.extend(text.encode_utf16().chain([0]));
        let mut reason = 0;
        // SAFETY: `wide` is NUL terminated and lives through the call.
        let code = unsafe { WlanSetProfile(self.handle, id, 0, PCWSTR(wide.0.as_ptr()), PCWSTR::null(), false, None, &mut reason) };
        match code {
            c if c == ERROR_SUCCESS.0 => Ok(true),
            c if c == ERROR_ALREADY_EXISTS.0 => Ok(false),
            c if c == ERROR_ACCESS_DENIED.0 => Err(IN_SETTINGS),
            _ => Err(reason_text(reason)),
        }
    }

    fn connect(&self, id: &GUID, profile: &str) -> u32 {
        let name = HSTRING::from(profile);
        let parameters = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(name.as_ptr()),
            dot11BssType: dot11_BSS_type_any,
            ..Default::default()
        };
        // SAFETY: `name` outlives the call.
        unsafe { WlanConnect(self.handle, id, &parameters, None) }
    }

    fn disconnect(&self, id: &GUID) {
        // SAFETY: valid handle and GUID.
        unsafe { WlanDisconnect(self.handle, id, None) };
    }

    fn delete_profile(&self, id: &GUID, profile: &str) {
        // SAFETY: valid handle and GUID.
        unsafe { WlanDeleteProfile(self.handle, id, &HSTRING::from(profile), None) };
    }
}

impl Drop for Wlan {
    fn drop(&mut self) {
        // SAFETY: unregistering waits for running callbacks, so the context can go afterwards.
        unsafe {
            WlanRegisterNotification(self.handle, WLAN_NOTIFICATION_SOURCE_NONE, false, None, None, None, None);
            WlanCloseHandle(self.handle, None);
        }
    }
}

fn seen(entry: &WLAN_AVAILABLE_NETWORK) -> Seen {
    let ssid = &entry.dot11Ssid;
    let raw = ssid.ucSSID[..(ssid.uSSIDLength as usize).min(ssid.ucSSID.len())].to_vec();
    let auth = entry.dot11DefaultAuthAlgorithm;
    Seen {
        network: Network {
            ssid: String::from_utf8_lossy(&raw).into_owned(),
            signal: signal(entry.wlanSignalQuality),
            security: security(entry.bSecurityEnabled.as_bool(), auth),
            known: entry.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0,
            connected: entry.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
        },
        raw,
        profile: wide_str(&entry.strProfileName),
        auth,
        cipher: entry.dot11DefaultCipherAlgorithm,
    }
}

/// Runs on a `wlanapi` thread: it only sends.
unsafe extern "system" fn notify(data: *mut L2_NOTIFICATION_DATA, context: *mut c_void) {
    // SAFETY: both pointers are valid for the call; `context` is the sender given at registration.
    let (Some(data), Some(tx)) = (unsafe { data.as_ref() }, unsafe { context.cast::<Sender<Msg>>().as_ref() }) else {
        return;
    };
    let code = data.NotificationCode as i32;
    let msg = if data.NotificationSource == WLAN_NOTIFICATION_SOURCE_MSM {
        if code != wlan_notification_msm_radio_state_change.0 {
            return;
        }
        Msg::Wlan
    } else if code == wlan_notification_acm_connection_complete.0 || code == wlan_notification_acm_connection_attempt_fail.0 {
        let needed = std::mem::offset_of!(WLAN_CONNECTION_NOTIFICATION_DATA, strProfileXml);
        if data.pData.is_null() || (data.dwDataSize as usize) < needed {
            return;
        }
        let joined = data.pData.cast::<WLAN_CONNECTION_NOTIFICATION_DATA>();
        // SAFETY: the size covers both fields; no reference to the whole struct, which may be shorter.
        let (profile, reason) = unsafe { (wide_str(&(*joined).strProfileName), (*joined).wlanReasonCode) };
        if code == wlan_notification_acm_connection_complete.0 { Msg::Joined { profile, reason } } else { Msg::Attempt { profile, reason } }
    } else if [
        wlan_notification_acm_scan_complete,
        wlan_notification_acm_scan_fail,
        wlan_notification_acm_interface_arrival,
        wlan_notification_acm_interface_removal,
        wlan_notification_acm_profile_change,
        wlan_notification_acm_disconnected,
    ]
    .iter()
    .any(|c| c.0 == code)
    {
        Msg::Wlan
    } else {
        return;
    };
    let _ = tx.send(msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(ssid: &str, signal: f32, known: bool, connected: bool) -> Seen {
        Seen {
            network: Network { ssid: ssid.into(), signal, security: Security::Personal, known, connected },
            raw: ssid.into(),
            profile: if known { ssid.into() } else { String::new() },
            auth: DOT11_AUTH_ALGO_RSNA_PSK,
            cipher: DOT11_CIPHER_ALGO_CCMP,
        }
    }

    fn xml(ssid: &str, auth: (&str, &str), password: Option<&str>) -> Result<String, &'static str> {
        profile_xml(&profile_name(ssid), ssid.as_bytes(), auth, password.map(str::as_bytes))
            .map(|x| String::from_utf8(x.0.clone()).unwrap())
    }

    /// Windows' own XML parser.
    fn load(text: &str) -> windows::Data::Xml::Dom::XmlDocument {
        let document = windows::Data::Xml::Dom::XmlDocument::new().unwrap();
        document.LoadXml(&HSTRING::from(text)).unwrap();
        document
    }

    fn element(document: &windows::Data::Xml::Dom::XmlDocument, tag: &str) -> String {
        document.GetElementsByTagName(&HSTRING::from(tag)).unwrap().Item(0).unwrap().InnerText().unwrap().to_string()
    }

    #[test]
    fn profile_is_valid_xml_and_escaped() {
        let (ssid, password) = ("a<b>&\"'</name>", " p&<>\"'ss </keyMaterial> ");
        let text = xml(ssid, ("WPA2PSK", "AES"), Some(password)).unwrap();
        assert!(!text.contains("a<b>"));
        let document = load(&text);
        assert_eq!(element(&document, "name"), ssid);
        assert_eq!(element(&document, "keyMaterial"), password);
        assert_eq!(element(&document, "keyType"), "passPhrase");
        assert_eq!(element(&document, "protected"), "false");
        assert_eq!(element(&document, "connectionMode"), "auto");

        let text = xml("x\u{1}y", ("open", "none"), None).unwrap();
        assert!(!text.contains("sharedKey"));
        assert_eq!(element(&load(&text), "hex"), "780179");
        // Connecting and deleting use the same name as the profile.
        assert_eq!(element(&load(&text), "name"), profile_name("x\u{1}y"));
        assert_eq!(element(&load(&text), "connectionMode"), "manual");
    }

    #[test]
    fn password_rules() {
        let wpa2 = ("WPA2PSK", "AES");
        assert_eq!(xml("n", wpa2, None), Err("Enter the password"));
        assert_eq!(xml("n", wpa2, Some("")), Err("Enter the password"));
        assert!(xml("n", wpa2, Some("1234567")).is_err());
        assert!(xml("n", wpa2, Some("12345678")).is_ok());
        assert!(xml("n", wpa2, Some(&"x".repeat(63))).is_ok());
        assert!(xml("n", wpa2, Some(&"x".repeat(64))).is_err());
        assert!(xml("n", wpa2, Some("abcd\nefgh")).is_err());
        assert_eq!(key_type("a1".repeat(32).as_bytes(), false), Ok("networkKey"));
        assert!(key_type("a1".repeat(32).as_bytes(), true).is_err());
    }

    #[test]
    fn auth_and_security() {
        assert_eq!(profile_auth(DOT11_AUTH_ALGO_WPA3_SAE, DOT11_CIPHER_ALGO_CCMP), Some(("WPA3SAE", "AES")));
        assert_eq!(profile_auth(DOT11_AUTH_ALGO_80211_OPEN, DOT11_CIPHER_ALGO_WEP), None);
        assert_eq!(profile_auth(DOT11_AUTH_ALGO_RSNA, DOT11_CIPHER_ALGO_CCMP), None);
        assert_eq!(security(false, DOT11_AUTH_ALGO_80211_OPEN), Security::Open);
        assert_eq!(security(true, DOT11_AUTH_ALGO_80211_OPEN), Security::Personal);
        assert_eq!(security(true, DOT11_AUTH_ALGO_RSNA), Security::Enterprise);
        assert_eq!(security(true, DOT11_AUTH_ALGO_OWE), Security::Open);
    }

    #[test]
    fn merged_one_per_ssid_connected_first() {
        let list = merge(vec![
            entry("weak", 0.2, false, false),
            entry("strong", 0.9, false, false),
            entry("home", 0.5, true, true),
            entry("home", 0.7, false, false),
            entry("", 1.0, false, false),
            entry("\0\0", 1.0, false, false),
        ]);
        let names: Vec<&str> = list.iter().map(|s| s.network.ssid.as_str()).collect();
        assert_eq!(names, ["home", "strong", "weak"]);
        assert_eq!(list[0].network.signal, 0.7);
        assert!(list[0].network.known && list[0].network.connected);
        assert_eq!(list[0].profile, "home");
    }

    #[test]
    fn mappings() {
        assert_eq!((signal(0), signal(50), signal(200)), (0.0, 0.5, 1.0));
        assert_eq!(reason_text(WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED), "Wrong password");
        assert_eq!(reason_text(WLAN_REASON_CODE_NETWORK_NOT_AVAILABLE), "Network is not in range");
        assert_eq!(reason_text(12345), FAILED);
        assert_eq!(radio_state([(true, true)].into_iter()), Wifi::On);
        assert_eq!(radio_state([(false, true)].into_iter()), Wifi::Off);
        assert_eq!(radio_state([(true, false)].into_iter()), Wifi::HardwareOff);
        assert_eq!((link_of(6, false), link_of(71, true), link_of(53, false)), (Link::Ethernet, Link::Wifi, Link::Other));
        assert_eq!((mbps(1_000_000_000), mbps(u64::MAX), mbps(0)), (Some(1000), None, None));
    }
}
