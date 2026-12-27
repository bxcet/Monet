//! Services, network connections and what starts with Windows, for the task manager. All of this is only read.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::PathBuf,
};

use windows::{
    Win32::{
        NetworkManagement::IpHelper::*,
        System::{
            Registry::{HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegEnumValueW, RegOpenKeyExW},
            Services::*,
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

// ---- services ----------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ServiceState {
    Running,
    Changing,
    Paused,
    Stopped,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    pub name: String,
    pub title: String,
    pub state: ServiceState,
    /// 0 when it does not run.
    pub pid: u32,
    pub can_stop: bool,
}

/// All services by title.
pub fn services() -> Vec<Service> {
    let mut list = vec![];
    // SAFETY: the buffer is as large as the call asks for, and the strings point into it.
    unsafe {
        let Ok(manager) = OpenSCManagerW(None, None, SC_MANAGER_ENUMERATE_SERVICE) else { return list };
        let (mut need, mut count) = (0, 0);
        let mut buffer: Vec<u64> = vec![];
        for _ in 0..4 {
            let mut resume = 0;
            let bytes = (!buffer.is_empty()).then(|| std::slice::from_raw_parts_mut(buffer.as_mut_ptr().cast::<u8>(), buffer.len() * 8));
            let kind = SERVICE_WIN32;
            let all = SERVICE_STATE_ALL;
            let result =
                EnumServicesStatusExW(manager, SC_ENUM_PROCESS_INFO, kind, all, bytes, &mut need, &mut count, Some(&mut resume), None);
            if result.is_ok() {
                break;
            }
            count = 0;
            buffer = vec![0; (need as usize + 16 * 1024) / 8];
        }
        let items = buffer.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>();
        for i in 0..count as usize {
            let item = &*items.add(i);
            let status = &item.ServiceStatusProcess;
            let state = match status.dwCurrentState {
                SERVICE_RUNNING => ServiceState::Running,
                SERVICE_STOPPED => ServiceState::Stopped,
                SERVICE_PAUSED => ServiceState::Paused,
                _ => ServiceState::Changing,
            };
            list.push(Service {
                name: item.lpServiceName.to_string().unwrap_or_default(),
                title: item.lpDisplayName.to_string().unwrap_or_default(),
                state,
                pid: status.dwProcessId,
                can_stop: status.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
            });
        }
        let _ = CloseServiceHandle(manager);
    }
    list.sort_by_cached_key(|s| s.title.to_lowercase());
    list
}

/// Starts or stops a service. Windows asks for the rights of an administrator.
pub fn control(name: &str, start: bool) -> windows::core::Result<()> {
    // Quotes are the only thing that could end the name in a command line, and no service has them.
    if name.is_empty() || name.contains(['"', '\\', '/']) {
        return Ok(());
    }
    let words = format!("{} \"{name}\"", if start { "start" } else { "stop" });
    crate::apps::run_as_admin(&format!(r"{}\System32\sc.exe", std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into())), &words)
}

// ---- connections -------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Connection {
    pub pid: u32,
    pub tcp: bool,
    pub local: (IpAddr, u16),
    pub remote: Option<(IpAddr, u16)>,
    /// Empty for UDP, which has none.
    pub state: &'static str,
}

fn port(raw: u32) -> u16 {
    u16::from_be(raw as u16)
}

fn state_text(state: u32) -> &'static str {
    const STATES: [&str; 12] = [
        "Closed",
        "Listening",
        "Connecting",
        "Connecting",
        "Connected",
        "Closing",
        "Closing",
        "Waits to close",
        "Closing",
        "Closing",
        "Waiting",
        "Closing",
    ];
    STATES.get(state.wrapping_sub(1) as usize).copied().unwrap_or("")
}

/// Calls one of the two table functions until the buffer is large enough.
fn table(call: impl Fn(Option<*mut core::ffi::c_void>, &mut u32) -> u32) -> Vec<u32> {
    let mut size = 0;
    call(None, &mut size);
    for _ in 0..5 {
        size += 4096;
        let mut buffer = vec![0u32; size as usize / 4 + 1];
        if call(Some(buffer.as_mut_ptr().cast()), &mut size) == 0 {
            return buffer;
        }
    }
    vec![0]
}

pub fn connections() -> Vec<Connection> {
    const V4: u32 = 2;
    const V6: u32 = 23;
    let mut list = vec![];
    let v4 = |raw: u32| IpAddr::V4(Ipv4Addr::from(raw.to_ne_bytes()));
    let v6 = |raw: [u8; 16]| IpAddr::V6(Ipv6Addr::from(raw));
    // SAFETY: each table starts with the number of its rows, and the rows follow. All have an alignment of four bytes.
    unsafe {
        fn rows<T>(table: &[u32]) -> &[T] {
            let count = (table[0] as usize).min((table.len() - 1) * 4 / size_of::<T>());
            // SAFETY: that many rows fit into the table; see above.
            unsafe { std::slice::from_raw_parts(table.as_ptr().add(1).cast(), count) }
        }
        let tcp = |family| table(|out, size| GetExtendedTcpTable(out, size, false, family, TCP_TABLE_OWNER_PID_ALL, 0));
        let udp = |family| table(|out, size| GetExtendedUdpTable(out, size, false, family, UDP_TABLE_OWNER_PID, 0));
        for r in rows::<MIB_TCPROW_OWNER_PID>(&tcp(V4)) {
            let remote = (r.dwState != 2).then(|| (v4(r.dwRemoteAddr), port(r.dwRemotePort)));
            let local = (v4(r.dwLocalAddr), port(r.dwLocalPort));
            list.push(Connection { pid: r.dwOwningPid, tcp: true, local, remote, state: state_text(r.dwState) });
        }
        for r in rows::<MIB_TCP6ROW_OWNER_PID>(&tcp(V6)) {
            let remote = (r.dwState != 2).then(|| (v6(r.ucRemoteAddr), port(r.dwRemotePort)));
            let local = (v6(r.ucLocalAddr), port(r.dwLocalPort));
            list.push(Connection { pid: r.dwOwningPid, tcp: true, local, remote, state: state_text(r.dwState) });
        }
        for r in rows::<MIB_UDPROW_OWNER_PID>(&udp(V4)) {
            let local = (v4(r.dwLocalAddr), port(r.dwLocalPort));
            list.push(Connection { pid: r.dwOwningPid, tcp: false, local, remote: None, state: "" });
        }
        for r in rows::<MIB_UDP6ROW_OWNER_PID>(&udp(V6)) {
            let local = (v6(r.ucLocalAddr), port(r.dwLocalPort));
            list.push(Connection { pid: r.dwOwningPid, tcp: false, local, remote: None, state: "" });
        }
    }
    list
}

// ---- what starts with Windows --------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Startup {
    pub name: String,
    /// The command line, or the shortcut.
    pub command: String,
    pub program: Option<PathBuf>,
    pub on: bool,
    pub all_users: bool,
}

/// Programs from the registry and the Startup folders. Apps from the Store keep theirs elsewhere.
pub fn startup() -> Vec<Startup> {
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const RUN_32: &str = r"Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
    let mut list = vec![];
    let approved = |root, name: &str| -> Vec<(String, Vec<u8>)> { values(root, &format!(r"{APPROVED}\{name}")) };
    // The first byte is odd for one that was switched off.
    let is_on = |all: &[(String, Vec<u8>)], name: &str| {
        all.iter().find(|v| v.0.eq_ignore_ascii_case(name)).is_none_or(|v| v.1.first().is_none_or(|b| b % 2 == 0))
    };
    for (root, key, switches, all_users) in
        [(HKEY_CURRENT_USER, RUN, "Run", false), (HKEY_LOCAL_MACHINE, RUN, "Run", true), (HKEY_LOCAL_MACHINE, RUN_32, "Run32", true)]
    {
        let switches = approved(root, switches);
        for (name, data) in values(root, key) {
            let wide: Vec<u16> = data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).take_while(|c| *c != 0).collect();
            let command = String::from_utf16_lossy(&wide);
            let on = is_on(&switches, &name);
            list.push(Startup { program: program_of(&command), name, command, on, all_users });
        }
    }
    for (root, variable, all_users) in [(HKEY_CURRENT_USER, "APPDATA", false), (HKEY_LOCAL_MACHINE, "ProgramData", true)] {
        let Some(base) = std::env::var_os(variable) else { continue };
        let switches = approved(root, "StartupFolder");
        let folder = PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
        for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let (path, name) = (file.path(), file.file_name().to_string_lossy().into_owned());
            if name.eq_ignore_ascii_case("desktop.ini") {
                continue;
            }
            let title = path.file_stem().map_or(name.clone(), |s| s.to_string_lossy().into_owned());
            let command = path.to_string_lossy().into_owned();
            list.push(Startup { name: title, command, on: is_on(&switches, &name), program: Some(path), all_users });
        }
    }
    list.sort_by_cached_key(|s| s.name.to_lowercase());
    list
}

/// The program at the beginning of a command line.
fn program_of(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let end = |text: &str| text.to_ascii_lowercase().find(".exe").map(|i| i + 4);
    let path = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        // Spaces are allowed without quotes.
        None => &command[..end(command)?],
    };
    let path = match path.strip_prefix('%').and_then(|p| p.split_once('%')) {
        Some((name, rest)) => format!("{}{rest}", std::env::var(name).ok()?),
        None => path.to_owned(),
    };
    Some(PathBuf::from(path))
}

/// Names and raw data of all values of a key.
fn values(root: HKEY, path: &str) -> Vec<(String, Vec<u8>)> {
    let mut list = vec![];
    // SAFETY: the key is closed after use, and the buffers have the sizes that are given.
    unsafe {
        let mut key = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(HSTRING::from(path).as_ptr()), None, KEY_READ, &mut key).is_err() {
            return list;
        }
        for i in 0.. {
            let (mut name, mut data) = (vec![0u16; 1024], vec![0u8; 16 * 1024]);
            let (mut name_len, mut data_len) = (name.len() as u32, data.len() as u32);
            let result = RegEnumValueW(
                key,
                i,
                Some(PWSTR(name.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                Some(data.as_mut_ptr()),
                Some(&mut data_len),
            );
            if result.is_err() {
                break;
            }
            name.truncate(name_len as usize);
            data.truncate(data_len as usize);
            list.push((String::from_utf16_lossy(&name), data));
        }
        let _ = RegCloseKey(key);
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_in_command_lines() {
        let program = |c: &str| program_of(c).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(program(r#""C:\A b\c.exe" --x "y""#).as_deref(), Some(r"C:\A b\c.exe"));
        assert_eq!(program(r"C:\A b\c.EXE /x").as_deref(), Some(r"C:\A b\c.EXE"));
        assert_eq!(program("rundll32 something"), None);
        assert!(
            program(r"%SystemRoot%\system32\a.exe").is_some_and(|p| p.to_lowercase().ends_with(r"\system32\a.exe") && !p.contains('%'))
        );
    }

    #[test]
    fn own_connection_is_seen() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let client = std::net::TcpStream::connect(at).unwrap();
        let mine: Vec<_> = connections().into_iter().filter(|c| c.pid == std::process::id() && c.tcp).collect();
        assert!(mine.iter().any(|c| c.local == (at.ip(), at.port()) && c.state == "Listening" && c.remote.is_none()));
        assert!(mine.iter().any(|c| c.remote == Some((at.ip(), at.port())) && c.state == "Connected"));
        drop(client);
    }

    #[test]
    fn services_have_names() {
        let all = services();
        assert!(all.len() > 20 && all.iter().all(|s| !s.name.is_empty()));
        assert!(all.iter().any(|s| s.name.eq_ignore_ascii_case("RpcSs") && s.state == ServiceState::Running && s.pid != 0));
        startup();
    }
}
