//! What Windows knows about files, folders and drives: for the window "Properties". Reads only; changes are in `fileops`.

use std::{
    collections::BTreeMap,
    ffi::c_void,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use windows::{
    Win32::{
        Foundation::{GetLastError, HLOCAL, HWND, LocalFree, NO_ERROR, PROPERTYKEY},
        Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL,
            Authorization::{GetNamedSecurityInfoW, SE_FILE_OBJECT},
            DACL_SECURITY_INFORMATION, GetAce, INHERIT_ONLY_ACE, INHERITED_ACE, LookupAccountSidW, OWNER_SECURITY_INFORMATION,
            PSECURITY_DESCRIPTOR, PSID, SID_NAME_USE,
        },
        Storage::FileSystem::{GetCompressedFileSizeW, GetDiskFreeSpaceW, GetVolumeInformationW},
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, IBindCtx},
        UI::Shell::{
            ASSOCF_NONE, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW, IShellItem2, PropertiesSystem::*, SHCreateItemFromParsingName,
            SHOP_FILEPATH, SHObjectProperties,
        },
    },
    core::{GUID, HSTRING, PCWSTR, PWSTR, Result},
};

use crate::{apps::take_string, listing};

pub const READ_ONLY: u32 = 1;
pub const HIDDEN: u32 = 2;
pub const NOT_INDEXED: u32 = 0x2000;
const COMPRESSED: u32 = 0x800;
const SPARSE: u32 = 0x200;
const OFFLINE: u32 = 0x1000;
const REPARSE: u32 = 0x400;

/// Everything that is quick to find out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub folders: bool,
    /// Seconds since 1970, of a single thing. 0 when unknown.
    pub created: i64,
    pub modified: i64,
    pub opened: i64,
    /// `None` when they do not agree, and for "read-only" when it depends on what is in a folder.
    pub read_only: Option<bool>,
    pub hidden: Option<bool>,
    pub indexed: Option<bool>,
    /// Windows remembers that it came from another computer.
    pub blocked: bool,
    pub opens_with: Option<String>,
    /// Name and value, in the words of Windows.
    pub details: Vec<(String, String)>,
    pub owner: String,
    pub access: Vec<Access>,
    pub drive: Option<DriveFacts>,
}

/// What somebody may do.
#[derive(Clone, Debug, PartialEq)]
pub struct Access {
    pub who: String,
    pub rights: &'static str,
    pub denied: bool,
    /// It comes from the folder above.
    pub inherited: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DriveFacts {
    pub label: String,
    pub system: String,
    pub serial: u32,
    pub cluster: u32,
}

/// What is only known after looking at every file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sum {
    pub size: u64,
    pub on_disk: u64,
    pub files: u64,
    pub folders: u64,
    pub read_only: u64,
    /// Could not be read, so there may be more.
    pub unread: u64,
}

fn agree(mut all: impl Iterator<Item = bool>) -> Option<bool> {
    let first = all.next()?;
    all.all(|b| b == first).then_some(first)
}

/// Can take a moment. Not for the UI thread.
pub fn look(files: &[PathBuf]) -> Facts {
    let infos: Vec<_> = files.iter().filter_map(|f| std::fs::symlink_metadata(f).ok()).collect();
    let has = |bit: u32| agree(infos.iter().map(|i| i.file_attributes() & bit != 0));
    let folders = infos.iter().any(|i| i.is_dir());
    let mut facts = Facts {
        folders,
        read_only: if folders { None } else { has(READ_ONLY) },
        hidden: has(HIDDEN),
        indexed: has(NOT_INDEXED).map(|b| !b),
        ..Default::default()
    };
    let [file] = files else { return facts };
    if let Some(info) = infos.first() {
        let unix = |t: u64| if t == 0 { 0 } else { (t / 10_000_000) as i64 - 11_644_473_600 };
        facts.created = unix(info.creation_time());
        facts.modified = unix(info.last_write_time());
        facts.opened = unix(info.last_access_time());
    }
    if file.parent().is_none() {
        facts.drive = drive(file);
    } else if !folders {
        facts.blocked = std::fs::read_to_string(zone(file)).is_ok_and(|t| is_foreign(&t));
        facts.opens_with = file.extension().and_then(|e| program_of(&e.to_string_lossy()));
        facts.details = details(file).unwrap_or_default();
    }
    (facts.owner, facts.access) = access(file).unwrap_or_default();
    facts
}

/// Where Windows writes down from where a file came.
pub(crate) fn zone(file: &Path) -> PathBuf {
    let mut path = file.as_os_str().to_owned();
    path.push(":Zone.Identifier");
    path.into()
}

/// 3 is the internet, 4 are the sites that Windows warns of.
fn is_foreign(zone: &str) -> bool {
    zone.lines().any(|l| matches!(l.trim(), "ZoneId=3" | "ZoneId=4"))
}

/// Adds everything up without following links. `None` when it was stopped.
pub fn measure(files: &[PathBuf], stop: &AtomicBool) -> Option<Sum> {
    let mut sum = Sum::default();
    let cluster = files.first().and_then(|f| f.ancestors().last()).map_or(4096, cluster_of);
    let mut add = |path: &dyn Fn() -> PathBuf, size: u64, bits: u32| {
        sum.files += 1;
        sum.size += size;
        sum.read_only += u64::from(bits & READ_ONLY != 0);
        // Only for these Windows has another answer than whole clusters.
        let odd = bits & (COMPRESSED | SPARSE | OFFLINE | REPARSE) != 0;
        sum.on_disk += odd.then(|| stored(&path())).flatten().unwrap_or_else(|| size.div_ceil(cluster) * cluster);
    };
    let (mut waiting, mut folders, mut unread) = (vec![], 0, 0);
    for file in files {
        match std::fs::symlink_metadata(file) {
            Ok(i) if i.is_dir() => waiting.push(file.clone()),
            Ok(i) => add(&|| file.clone(), i.len(), i.file_attributes()),
            Err(_) => unread += 1,
        }
    }
    while let Some(folder) = waiting.pop() {
        let result = listing::read(&folder, |e| {
            if e.is_folder() {
                folders += 1;
                if !e.is_link() {
                    waiting.push(folder.join(&e.name));
                }
            } else {
                add(&|| folder.join(&e.name), e.size, e.attributes);
            }
            !stop.load(Ordering::Relaxed)
        });
        unread += u64::from(result.is_err());
        if stop.load(Ordering::Relaxed) {
            return None;
        }
    }
    (sum.folders, sum.unread) = (folders, unread);
    Some(sum)
}

fn cluster_of(root: &Path) -> u64 {
    let (mut sectors, mut bytes) = (0, 0);
    // SAFETY: a null-terminated root and live pointers.
    let known = unsafe { GetDiskFreeSpaceW(&HSTRING::from(root), Some(&mut sectors), Some(&mut bytes), None, None) }.is_ok();
    let cluster = u64::from(sectors) * u64::from(bytes);
    if known && cluster > 0 { cluster } else { 4096 }
}

fn stored(file: &Path) -> Option<u64> {
    let mut high = 0;
    // SAFETY: a null-terminated path and a live pointer. The error is read right after the call.
    unsafe {
        let low = GetCompressedFileSizeW(&HSTRING::from(file), Some(&mut high));
        (low != u32::MAX || GetLastError() == NO_ERROR).then_some(u64::from(high) << 32 | u64::from(low))
    }
}

fn drive(root: &Path) -> Option<DriveFacts> {
    let (mut label, mut system, mut serial) = ([0u16; 64], [0u16; 64], 0);
    // SAFETY: buffers with their sizes and a live pointer.
    unsafe { GetVolumeInformationW(&HSTRING::from(root), Some(&mut label), Some(&mut serial), None, None, Some(&mut system)) }.ok()?;
    let text = |b: &[u16]| String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
    Some(DriveFacts { label: text(&label), system: text(&system), serial, cluster: cluster_of(root) as u32 })
}

/// The program that opens files with this ending.
fn program_of(ending: &str) -> Option<String> {
    let ending = HSTRING::from(format!(".{ending}"));
    let mut name = [0u16; 260];
    let mut len = name.len() as u32;
    // SAFETY: a buffer with its size.
    let result = unsafe {
        AssocQueryStringW(ASSOCF_NONE, ASSOCSTR_FRIENDLYAPPNAME, &ending, PCWSTR::null(), Some(PWSTR(name.as_mut_ptr())), &mut len)
    };
    let name = String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(0)]);
    (result.is_ok() && !name.is_empty()).then_some(name)
}

/// The list that Windows itself has under "Details": pixels, length, artist, version and so on.
fn details(file: &Path) -> Result<Vec<(String, String)>> {
    const FULL: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xc9944a21_a406_48fe_8225_aec7e24c211b), pid: 2 };
    /// What "General" shows already.
    const KNOWN: [&str; 10] = [
        "System.ItemNameDisplay",
        "System.ItemType",
        "System.ItemTypeText",
        "System.ItemFolderPathDisplay",
        "System.DateCreated",
        "System.DateModified",
        "System.Size",
        "System.FileAttributes",
        "System.ComputerName",
        "System.FileOwner",
    ];
    // SAFETY: COM is started for this thread and ended after everything of it is gone. Every string is freed by `take_string`.
    unsafe {
        let started = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let read = || -> Result<Vec<(String, String)>> {
            let item: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(file), None::<&IBindCtx>)?;
            let list: IPropertyDescriptionList = item.GetPropertyDescriptionList(&FULL)?;
            let store: IPropertyStore = item.GetPropertyStore(GPS_BESTEFFORT)?;
            let mut out = vec![];
            for i in 0..list.GetCount()? {
                let Ok(about) = list.GetAt::<IPropertyDescription>(i) else { continue };
                if take_string(about.GetCanonicalName()).is_some_and(|n| KNOWN.contains(&&*n)) {
                    continue;
                }
                let mut key = PROPERTYKEY::default();
                about.GetPropertyKey(&mut key)?;
                let Ok(value) = store.GetValue(&key) else { continue };
                let (Some(name), Some(text)) =
                    (take_string(about.GetDisplayName()), take_string(about.FormatForDisplay(&value, PDFF_DEFAULT)))
                else {
                    continue;
                };
                // Windows marks the direction of dates and numbers in it.
                let text: String = text.chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}')).collect();
                if !text.trim().is_empty() {
                    out.push((name, text));
                }
            }
            Ok(out)
        };
        let result = read();
        if started {
            CoUninitialize();
        }
        result
    }
}

/// Words for what is allowed, as Windows groups it.
fn rights(mask: u32) -> &'static str {
    let has = |all: u32| mask & all == all;
    match () {
        () if has(0x001F_01FF) || has(0x1000_0000) => "Everything",
        () if has(0x0013_01BF) => "Read, run and change",
        () if has(0x0012_00A9) => "Read and run",
        () if has(0x0012_0089) => "Read",
        () if mask & 0x0000_0116 != 0 => "Write",
        () => "Something special",
    }
}

/// The owner, and who may do what.
fn access(file: &Path) -> Option<(String, Vec<Access>)> {
    let (mut owner, mut list, mut about) = (PSID::default(), std::ptr::null_mut::<ACL>(), PSECURITY_DESCRIPTOR::default());
    let wanted = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    // SAFETY: everything that is pointed to lies in `about`, which is freed at the end. An entry begins with its header, and only
    // the two kinds that have a mask and an identity after it are read as such.
    unsafe {
        let name = HSTRING::from(file);
        let result = GetNamedSecurityInfoW(&name, SE_FILE_OBJECT, wanted, Some(&mut owner), None, Some(&mut list), None, &mut about);
        if result != NO_ERROR {
            return None;
        }
        // One line for each, with all that several entries give.
        let mut all: BTreeMap<(String, bool, bool), u32> = BTreeMap::new();
        for i in 0..list.as_ref().map_or(0, |l| u32::from(l.AceCount)) {
            let mut ace: *mut c_void = std::ptr::null_mut();
            if GetAce(list, i, &mut ace).is_err() {
                continue;
            }
            let head = *ace.cast::<ACE_HEADER>();
            if head.AceType > 1 || u32::from(head.AceFlags) & INHERIT_ONLY_ACE.0 != 0 {
                continue;
            }
            let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
            let who = account(PSID((&raw mut (*ace).SidStart).cast()));
            let key = (who, head.AceType == 1, u32::from(head.AceFlags) & INHERITED_ACE.0 != 0);
            *all.entry(key).or_default() |= (*ace).Mask;
        }
        let owner = account(owner);
        let _ = LocalFree(Some(HLOCAL(about.0)));
        let one = |((who, denied, inherited), mask): ((String, bool, bool), u32)| Access { who, rights: rights(mask), denied, inherited };
        Some((owner, all.into_iter().map(one).collect()))
    }
}

fn account(sid: PSID) -> String {
    if sid.is_invalid() {
        return String::new();
    }
    let (mut name, mut domain) = ([0u16; 256], [0u16; 256]);
    let (mut n, mut d, mut kind) = (256, 256, SID_NAME_USE::default());
    // SAFETY: buffers with their sizes; the identity is alive in its descriptor.
    let known = unsafe {
        LookupAccountSidW(None, sid, Some(PWSTR(name.as_mut_ptr())), &mut n, Some(PWSTR(domain.as_mut_ptr())), &mut d, &mut kind)
    };
    if known.is_ok() { String::from_utf16_lossy(&name[..n as usize]) } else { "Unknown account".to_owned() }
}

/// Opens the window of Windows, with one of its pages in front. `page` is its English name.
pub fn open_page(window: isize, file: &Path, page: &str) -> bool {
    // SAFETY: plain call with strings that outlive it.
    unsafe { SHObjectProperties(Some(HWND(window as _)), SHOP_FILEPATH, &HSTRING::from(file), &HSTRING::from(page)) }.as_bool()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_and_its_folder() {
        let folder = std::env::temp_dir().join(format!("monet-props-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("in")).unwrap();
        let (a, b) = (folder.join("a.txt"), folder.join("in").join("b.txt"));
        std::fs::write(&a, [7; 5000]).unwrap();
        std::fs::write(&b, "x").unwrap();
        std::fs::write(zone(&a), "[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
        let facts = look(std::slice::from_ref(&a));
        assert!(facts.blocked && !facts.owner.is_empty() && !facts.access.is_empty() && facts.modified > 1_600_000_000, "{facts:?}");
        assert_eq!((facts.read_only, facts.hidden, facts.folders), (Some(false), Some(false), false));
        let go = AtomicBool::new(false);
        let sum = measure(std::slice::from_ref(&folder), &go).unwrap();
        assert_eq!((sum.size, sum.files, sum.folders, sum.unread), (5001, 2, 1, 0));
        assert!(sum.on_disk >= sum.size);

        use crate::fileops::{Marks, set_marks, unblock};
        let marks = Marks { read_only: Some(true), hidden: Some(true), indexed: None };
        assert_eq!(set_marks(std::slice::from_ref(&folder), marks, false), 0);
        assert!(look(std::slice::from_ref(&folder)).hidden == Some(true) && look(std::slice::from_ref(&b)).hidden == Some(false));
        assert_eq!(measure(std::slice::from_ref(&folder), &go).unwrap().read_only, 2);
        let marks = Marks { read_only: Some(false), hidden: Some(true), indexed: Some(false) };
        assert_eq!(set_marks(std::slice::from_ref(&folder), marks, true), 0);
        let facts = look(&[a.clone(), b]);
        assert_eq!((facts.hidden, facts.read_only, facts.indexed), (Some(true), Some(false), Some(false)));
        unblock(&a).unwrap();
        assert!(!look(std::slice::from_ref(&a)).blocked && std::fs::read(&a).unwrap().len() == 5000);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_program_and_the_system_drive() {
        let windows = PathBuf::from(std::env::var("SystemRoot").unwrap());
        let facts = look(&[windows.join("explorer.exe")]);
        assert!(facts.details.len() > 2, "{facts:?}");
        let root = windows.ancestors().last().unwrap().to_owned();
        let drive = look(&[root]).drive.unwrap();
        assert!(!drive.system.is_empty() && drive.cluster >= 512);
    }

    #[test]
    fn words_for_rights() {
        let words = [0x1F01FF, 0x1301BF, 0x1200A9, 0x120089, 0x100116, 0x100000].map(rights);
        assert_eq!(words, ["Everything", "Read, run and change", "Read and run", "Read", "Write", "Something special"]);
        assert!(is_foreign("[ZoneTransfer]\r\nZoneId=3") && !is_foreign("ZoneId=2"));
    }
}
