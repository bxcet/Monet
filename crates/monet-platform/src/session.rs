//! The signed-in user and the power actions of their session.

use std::path::PathBuf;

use windows::Win32::Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::*;
use windows::Win32::System::Power::{GetPwrCapabilities, SYSTEM_POWER_CAPABILITIES, SetSuspendState};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::Win32::System::Shutdown::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::System::WindowsProgramming::GetUserNameW;
use windows::core::{PCWSTR, PWSTR, w};

#[derive(Clone, Debug)]
pub struct User {
    /// Display name, or the account name when none is set.
    pub name: String,
    /// The largest available account picture.
    pub picture: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAction {
    Lock,
    SignOut,
    Sleep,
    Hibernate,
    Restart,
    ShutDown,
}

pub fn current_user() -> User {
    User { name: display_name().or_else(account_name).unwrap_or_default(), picture: picture() }
}

fn text(buffer: &[u16]) -> Option<String> {
    let len = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    (len > 0).then(|| String::from_utf16_lossy(&buffer[..len]))
}

fn display_name() -> Option<String> {
    let mut buffer = [0u16; 512];
    let mut size = buffer.len() as u32;
    let ok = unsafe { GetUserNameExW(NameDisplay, Some(PWSTR(buffer.as_mut_ptr())), &mut size) };
    ok.then(|| text(&buffer)).flatten()
}

fn account_name() -> Option<String> {
    let mut buffer = [0u16; 512];
    let mut size = buffer.len() as u32;
    unsafe { GetUserNameW(Some(PWSTR(buffer.as_mut_ptr())), &mut size) }.ok()?;
    text(&buffer)
}

fn process_token(access: TOKEN_ACCESS_MASK) -> windows::core::Result<HANDLE> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut token)? };
    Ok(token)
}

fn user_sid() -> Option<String> {
    let token = process_token(TOKEN_QUERY).ok()?;
    // u64 elements keep TOKEN_USER aligned; a SID is at most 68 bytes.
    let mut buffer = [0u64; 16];
    let mut size = 0;
    unsafe {
        let got = GetTokenInformation(token, TokenUser, Some(buffer.as_mut_ptr().cast()), size_of_val(&buffer) as u32, &mut size);
        let _ = CloseHandle(token);
        got.ok()?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        let mut string = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut string).ok()?;
        let sid = string.to_string().ok();
        LocalFree(Some(HLOCAL(string.0.cast())));
        sid
    }
}

fn picture() -> Option<PathBuf> {
    let key: Vec<u16> =
        format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AccountPicture\\Users\\{}\0", user_sid()?).encode_utf16().collect();
    [1080, 448, 424, 240, 208, 192, 96, 64, 48, 40, 32].into_iter().find_map(|px| {
        let value: Vec<u16> = format!("Image{px}\0").encode_utf16().collect();
        let mut buffer = [0u16; 1024];
        let mut size = size_of_val(&buffer) as u32;
        unsafe {
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(key.as_ptr()),
                PCWSTR(value.as_ptr()),
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&mut size),
            )
        }
        .ok()
        .ok()?;
        Some(PathBuf::from(text(&buffer)?)).filter(|path| path.is_file())
    })
}

/// The actions this machine supports.
pub fn available_actions() -> Vec<PowerAction> {
    use PowerAction::*;
    let mut caps = SYSTEM_POWER_CAPABILITIES::default();
    // On failure the zeroed struct offers neither sleep state.
    let _ = unsafe { GetPwrCapabilities(&mut caps) };
    let sleep = caps.SystemS1 || caps.SystemS2 || caps.SystemS3 || caps.AoAc;
    let hibernate = caps.SystemS4 && caps.HiberFilePresent;
    [Lock, SignOut, Sleep, Hibernate, Restart, ShutDown]
        .into_iter()
        .filter(|action| match action {
            Sleep => sleep,
            Hibernate => hibernate,
            _ => true,
        })
        .collect()
}

/// Performs `action`. Apps are never forced closed, so one with unsaved work can block it.
pub fn perform(action: PowerAction) -> windows::core::Result<()> {
    let reason = SHTDN_REASON_FLAG_PLANNED;
    unsafe {
        match action {
            PowerAction::Lock => LockWorkStation(),
            PowerAction::SignOut => ExitWindowsEx(EWX_LOGOFF, reason),
            PowerAction::Sleep | PowerAction::Hibernate => {
                enable_shutdown_privilege()?;
                if SetSuspendState(action == PowerAction::Hibernate, false, false) {
                    Ok(())
                } else {
                    Err(windows::core::Error::from_thread())
                }
            }
            PowerAction::Restart => {
                enable_shutdown_privilege()?;
                ExitWindowsEx(EWX_REBOOT, reason)
            }
            PowerAction::ShutDown => {
                enable_shutdown_privilege()?;
                ExitWindowsEx(EWX_SHUTDOWN | EWX_POWEROFF, reason)
            }
        }
    }
}

fn enable_shutdown_privilege() -> windows::core::Result<()> {
    let token = process_token(TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY)?;
    let mut privileges = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES { Attributes: SE_PRIVILEGE_ENABLED, ..Default::default() }],
    };
    let result = unsafe {
        LookupPrivilegeValueW(None, w!("SeShutdownPrivilege"), &mut privileges.Privileges[0].Luid)
            .and_then(|()| AdjustTokenPrivileges(token, false, Some(&privileges), 0, None, None))
            // Succeeds even when nothing was granted; the last error says so.
            .and_then(|()| match GetLastError() {
                ERROR_NOT_ALL_ASSIGNED => Err(ERROR_NOT_ALL_ASSIGNED.into()),
                _ => Ok(()),
            })
    };
    let _ = unsafe { CloseHandle(token) };
    result
}
