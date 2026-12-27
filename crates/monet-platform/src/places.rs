//! Places to begin: the folders of the user and the drives.

use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetLongPathNameW, GetVolumeInformationW},
        System::Com::IBindCtx,
        UI::Shell::{
            BHID_LinkTargetItem, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures,
            FOLDERID_Profile, FOLDERID_Videos, IShellItem, KF_FLAG_DEFAULT, SHCreateItemFromParsingName, SHGetKnownFolderPath,
            SIGDN_FILESYSPATH,
        },
    },
    core::{GUID, HSTRING, PCWSTR},
};

use crate::apps::{Com, take_string};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlaceKind {
    Home,
    Desktop,
    Downloads,
    Documents,
    Pictures,
    Music,
    Videos,
    Cloud,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub kind: PlaceKind,
    pub name: String,
    pub path: PathBuf,
}

/// The folders of the user, wherever they were moved to. Quick.
pub fn folders() -> Vec<Place> {
    let known = [
        (PlaceKind::Home, "Home", FOLDERID_Profile),
        (PlaceKind::Desktop, "Desktop", FOLDERID_Desktop),
        (PlaceKind::Downloads, "Downloads", FOLDERID_Downloads),
        (PlaceKind::Documents, "Documents", FOLDERID_Documents),
        (PlaceKind::Pictures, "Pictures", FOLDERID_Pictures),
        (PlaceKind::Music, "Music", FOLDERID_Music),
        (PlaceKind::Videos, "Videos", FOLDERID_Videos),
    ];
    let cloud = std::env::var_os("OneDrive").filter(|p| !p.is_empty()).map(PathBuf::from);
    let cloud = cloud.map(|path| Place { kind: PlaceKind::Cloud, name: "OneDrive".into(), path });
    known
        .iter()
        .filter_map(|(kind, name, id)| Some(Place { kind: *kind, name: (*name).into(), path: known_folder(id)? }))
        .chain(cloud)
        .map(|mut p| {
            // Named after the user, because "Home" is the start page.
            if let (PlaceKind::Home, Some(name)) = (p.kind, p.path.file_name()) {
                p.name = name.to_string_lossy().into_owned();
            }
            p
        })
        .collect()
}

/// The path with long names instead of short ones such as `PROGRA~1`, as Windows reports it. Unchanged when it is not there.
pub fn long_name(path: &Path) -> PathBuf {
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: the name is null-terminated; the buffer carries its length.
    unsafe {
        let mut buffer = vec![0u16; GetLongPathNameW(PCWSTR(name.as_ptr()), None) as usize];
        let len = GetLongPathNameW(PCWSTR(name.as_ptr()), Some(&mut buffer)) as usize;
        if len == 0 || len >= buffer.len() {
            return path.to_owned();
        }
        if buffer[1] == u16::from(b':') {
            buffer[0] = u16::from((buffer[0] as u8).to_ascii_uppercase());
        }
        OsString::from_wide(&buffer[..len]).into()
    }
}

/// The folder that a shortcut leads to. Can take long when that is on a network.
pub fn folder_of_link(link: &Path) -> Option<PathBuf> {
    let _com = Com::init();
    // SAFETY: plain COM calls; the string is freed by `take_string`.
    let target = unsafe {
        let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(link), None::<&IBindCtx>).ok()?;
        let target: IShellItem = item.BindToHandler(None::<&IBindCtx>, &BHID_LinkTargetItem).ok()?;
        target.GetDisplayName(SIGDN_FILESYSPATH)
    };
    take_string(target).map(PathBuf::from).filter(|p| p.is_dir())
}

fn known_folder(id: &GUID) -> Option<PathBuf> {
    // SAFETY: a constant id; the string is freed by `take_string`.
    take_string(unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) }).map(PathBuf::from)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Disc,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub path: PathBuf,
    /// Its label, or what it is.
    pub name: String,
    pub kind: DriveKind,
    /// Bytes free and in total. Unknown when nothing is inserted or the network is away.
    pub space: Option<(u64, u64)>,
}

/// Asks each drive for its name and space, which can take long for one that is away. Not for the UI thread.
pub fn drives() -> Vec<Drive> {
    // SAFETY: no arguments.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|i| mask >> i & 1 == 1).filter_map(|i| drive(b'A' + i)).collect()
}

fn drive(letter: u8) -> Option<Drive> {
    let root = [u16::from(letter), u16::from(b':'), u16::from(b'\\'), 0];
    let root = PCWSTR(root.as_ptr());
    // SAFETY: a null-terminated root and buffers with their sizes.
    unsafe {
        let (kind, name) = match GetDriveTypeW(root) {
            2 => (DriveKind::Removable, "Removable drive"),
            3 | 6 => (DriveKind::Fixed, "Local drive"),
            4 => (DriveKind::Network, "Network drive"),
            5 => (DriveKind::Disc, "Disc drive"),
            _ => return None,
        };
        let mut label = [0u16; 64];
        let known = GetVolumeInformationW(root, Some(&mut label), None, None, None, None).is_ok();
        let end = label.iter().position(|c| *c == 0).unwrap_or(label.len());
        let label = String::from_utf16_lossy(&label[..end]);
        let (mut free, mut total) = (0, 0);
        let space = known && GetDiskFreeSpaceExW(root, Some(&mut free), Some(&mut total), None).is_ok() && total > 0;
        Some(Drive {
            path: PathBuf::from(format!("{}:\\", letter as char)),
            name: if label.is_empty() { name.to_owned() } else { label },
            kind,
            space: space.then_some((free, total)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_names_become_long() {
        let temp = long_name(&std::env::temp_dir());
        assert!(temp.is_dir() && !temp.to_string_lossy().contains('~'));
        let small = temp.to_string_lossy().to_lowercase();
        assert_eq!(long_name(Path::new(&small)), temp);
        assert_eq!(long_name(Path::new(r"C:\not there~1\x")), Path::new(r"C:\not there~1\x"));
    }

    #[test]
    fn there_is_a_home_and_a_system_drive() {
        let all = folders();
        assert!(all.iter().any(|p| p.kind == PlaceKind::Home && p.path.is_dir()));
        let system = PathBuf::from(format!("{}\\", std::env::var("SystemDrive").unwrap()));
        let drive = drives().into_iter().find(|d| d.path == system).unwrap();
        assert!(drive.kind == DriveKind::Fixed && drive.space.is_some_and(|(free, total)| free < total));
    }
}
