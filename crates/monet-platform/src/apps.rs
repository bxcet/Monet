//! Installed apps (the shell's `AppsFolder`), launching, and the user's current taskbar pins.

use std::path::{Path, PathBuf};

use windows::Win32::Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize};
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, ILFree, IShellItem, IShellItem2, KF_FLAG_DEFAULT, SEE_MASK_FLAG_NO_UI,
    SEE_MASK_NOASYNC, SHCreateItemFromParsingName, SHELLEXECUTEINFOW, SHGetKnownFolderItem, SHOpenFolderAndSelectItems, SHParseDisplayName,
    SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOWNORMAL};
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, Result, w};

#[derive(Clone, Debug)]
pub struct App {
    /// `shell:AppsFolder` parsing name, which is the AppUserModelID.
    pub id: String,
    pub name: String,
    pub target: Option<PathBuf>,
}

/// COM for the current thread, for as long as the guard lives. A thread that is already in another
/// apartment is left as it is.
pub(crate) struct Com(bool);

impl Com {
    pub(crate) fn init() -> Self {
        // SAFETY: balanced by CoUninitialize in Drop only when this call succeeded.
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() }
        }
    }
}

/// Copies and frees a string the shell allocated.
pub(crate) fn take_string(s: Result<PWSTR>) -> Option<String> {
    let s = s.ok()?;
    // SAFETY: a successful shell call returns a NUL-terminated CoTaskMem string that we own.
    unsafe {
        let out = s.to_string().ok();
        CoTaskMemFree(Some(s.0 as *const _));
        out.filter(|s| !s.is_empty())
    }
}

fn display_name(item: &IShellItem, form: SIGDN) -> Option<String> {
    take_string(unsafe { item.GetDisplayName(form) })
}

pub fn installed() -> Vec<App> {
    let _com = Com::init();
    let mut apps = enumerate().unwrap_or_default();
    apps.sort_by_cached_key(|a| a.name.to_lowercase());
    apps
}

fn enumerate() -> Result<Vec<App>> {
    let mut apps = Vec::new();
    // SAFETY: plain COM calls; every out-pointer is a local.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut next = [None];
            items.Next(&mut next, None)?;
            let Some(item) = next[0].take() else { break };
            let (Some(name), Some(id)) = (display_name(&item, SIGDN_NORMALDISPLAY), display_name(&item, SIGDN_PARENTRELATIVEPARSING))
            else {
                continue;
            };
            let target =
                item.cast::<IShellItem2>().ok().and_then(|i| take_string(i.GetString(&PKEY_Link_TargetParsingPath))).map(PathBuf::from);
            // Some shortcut names carry stray spaces, which would break the sort order.
            apps.push(App { id, name: name.trim().to_owned(), target });
        }
    }
    Ok(apps)
}

fn execute(file: &str, verb: PCWSTR) -> Result<()> {
    let _com = Com::init();
    // Programs expect to begin where their file is. A script that deletes "build" must not do so where Monet was started.
    let folder = HSTRING::from(Path::new(file).parent().filter(|_| Path::new(file).is_absolute()).unwrap_or(Path::new("")));
    let file = HSTRING::from(file);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb,
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: if folder.is_empty() { PCWSTR::null() } else { PCWSTR(folder.as_ptr()) },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: `file`, `folder` and `verb` outlive the synchronous call.
    unsafe { ShellExecuteExW(&mut info) }
}

pub fn launch(id: &str) -> Result<()> {
    execute(&format!(r"shell:AppsFolder\{id}"), PCWSTR::null())
}

pub fn launch_as_admin(id: &str) -> Result<()> {
    execute(&format!(r"shell:AppsFolder\{id}"), w!("runas"))
}

/// Runs a program of Windows with the rights of an administrator, without a window. Windows asks the user first.
pub(crate) fn run_as_admin(program: &str, arguments: &str) -> Result<()> {
    let (file, arguments) = (HSTRING::from(program), HSTRING::from(arguments));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the synchronous call.
    unsafe { ShellExecuteExW(&mut info) }
}

pub fn open(path_or_uri: &str) -> Result<()> {
    execute(path_or_uri, PCWSTR::null())
}

pub fn show_in_folder(path: &Path) -> Result<()> {
    let _com = Com::init();
    // SAFETY: the item list is allocated by SHParseDisplayName and freed here.
    unsafe {
        let mut pidl = std::ptr::null_mut();
        SHParseDisplayName(&HSTRING::from(path), None, &mut pidl, 0, None)?;
        let result = SHOpenFolderAndSelectItems(pidl, None, 0);
        ILFree(Some(pidl));
        result
    }
}

/// The order of the pins is only recorded in this shell-owned blob.
fn taskband_blob() -> Vec<u8> {
    let mut data = vec![0u8; 64 * 1024];
    let mut len = data.len() as u32;
    // SAFETY: `len` is the size of `data`.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband"),
            w!("Favorites"),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut len),
        )
    };
    data.truncate(if status.is_ok() { len as usize } else { 0 });
    data
}

/// Byte offset of `name` (as UTF-16) in the blob; unknown names sort last.
fn position_in(blob: &[u8], name: &str) -> usize {
    let needle: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    blob.windows(needle.len().max(1)).position(|w| w == needle).unwrap_or(usize::MAX)
}

pub fn taskbar_pins(installed: &[App]) -> Vec<String> {
    let _com = Com::init();
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return Vec::new();
    };
    let dir = PathBuf::from(appdata).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut links: Vec<PathBuf> =
        entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk"))).collect();
    let blob = taskband_blob();
    links.sort_by_cached_key(|p| position_in(&blob, &p.file_name().unwrap_or_default().to_string_lossy()));

    let mut ids = Vec::new();
    for link in links {
        // SAFETY: plain COM calls on a local item.
        let Ok(item) = (unsafe { SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(link.as_path()), None) }) else {
            continue;
        };
        let aumid = take_string(unsafe { item.GetString(&PKEY_AppUserModel_ID) });
        let target = take_string(unsafe { item.GetString(&PKEY_Link_TargetParsingPath) });
        if let Some(app) = find_app(installed, aumid.as_deref(), target.as_deref().map(Path::new))
            && !ids.contains(&app.id)
        {
            ids.push(app.id.clone());
        }
    }
    ids
}

fn same_path(a: &Path, b: &Path) -> bool {
    a.as_os_str().to_string_lossy().to_lowercase() == b.as_os_str().to_string_lossy().to_lowercase()
}

/// AUMID match first, then exe path == target, then exe file name if only one app has it.
pub(crate) fn find_app<'a>(installed: &'a [App], aumid: Option<&str>, exe: Option<&Path>) -> Option<&'a App> {
    if let Some(app) = aumid.and_then(|id| installed.iter().find(|a| a.id.eq_ignore_ascii_case(id))) {
        return Some(app);
    }
    // The programs of Monet share one file. By its name all of them would be the same.
    if aumid.is_some_and(|id| id.starts_with("Monet.")) {
        return None;
    }
    let exe = exe?;
    if let Some(app) = installed.iter().find(|a| a.target.as_deref().is_some_and(|t| same_path(t, exe))) {
        return Some(app);
    }
    let name = exe.file_name()?;
    let mut named =
        installed.iter().filter(|a| a.target.as_deref().and_then(Path::file_name).is_some_and(|n| n.eq_ignore_ascii_case(name)));
    named.next().filter(|_| named.next().is_none())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, target: &str) -> App {
        App { id: id.into(), name: id.into(), target: (!target.is_empty()).then(|| target.into()) }
    }

    #[test]
    fn matches_aumid_then_path_then_unique_name() {
        let apps = [app("Vendor.App", ""), app("one", r"C:\A\tool.exe"), app("two", r"C:\B\dup.exe"), app("three", r"C:\C\dup.exe")];
        let id = |aumid, exe: &str| find_app(&apps, aumid, Some(Path::new(exe))).map(|a| a.id.as_str());
        assert_eq!(id(Some("vendor.app"), r"C:\A\tool.exe"), Some("Vendor.App"));
        assert_eq!(id(Some("unknown"), r"c:\a\TOOL.exe"), Some("one"));
        assert_eq!(id(None, r"D:\moved\Tool.exe"), Some("one"));
        assert_eq!(id(None, r"C:\C\dup.exe"), Some("three"));
        assert_eq!(id(None, r"D:\dup.exe"), None);
    }

    #[test]
    fn pin_order_follows_blob() {
        let blob: Vec<u8> = "..b.lnk..a.lnk".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(position_in(&blob, "b.lnk") < position_in(&blob, "a.lnk"));
        assert_eq!(position_in(&blob, "c.lnk"), usize::MAX);
    }
}
