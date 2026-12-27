//! Places to begin: the folders of the user and the drives.

use std::path::PathBuf;

use windows::{
    Win32::{
        Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW},
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos,
            KF_FLAG_DEFAULT, SHGetKnownFolderPath,
        },
    },
    core::{GUID, PCWSTR},
};

use crate::apps::take_string;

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
    fn there_is_a_home_and_a_system_drive() {
        let all = folders();
        assert!(all.iter().any(|p| p.kind == PlaceKind::Home && p.path.is_dir()));
        let system = PathBuf::from(format!("{}\\", std::env::var("SystemDrive").unwrap()));
        let drive = drives().into_iter().find(|d| d.path == system).unwrap();
        assert!(drive.kind == DriveKind::Fixed && drive.space.is_some_and(|(free, total)| free < total));
    }
}
