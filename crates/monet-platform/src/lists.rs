//! Two lists that look like folders and are none: the Recycle Bin and the files that were used last.
//!
//! Their entries carry the real path of the file, so that everything else can work with it.

use std::path::{Path, PathBuf};

use windows::{
    Win32::{
        Foundation::{FILETIME, PROPERTYKEY},
        Storage::{EnhancedStorage::PKEY_Size, FileSystem::WIN32_FIND_DATAW},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IBindCtx, IPersistFile,
                STGM_READ,
            },
            SystemServices::SFGAO_FOLDER,
        },
        UI::Shell::*,
    },
    core::{GUID, HSTRING, Interface, Result},
};

use crate::{apps::take_string, listing::is_fixed};

/// `System.Recycle.DeletedFrom` and `System.Recycle.DateDeleted` of propkey.h, which the bindings leave out.
const RECYCLED: GUID = GUID::from_u128(0x9b174b33_40ff_11d2_a27e_00c04fc30871);
const DELETED_FROM: PROPERTYKEY = PROPERTYKEY { fmtid: RECYCLED, pid: 2 };
const DATE_DELETED: PROPERTYKEY = PROPERTYKEY { fmtid: RECYCLED, pid: 3 };

/// Stands for the Recycle Bin where a path is expected.
pub const BIN: &str = "::bin";
/// Stands for the files that were used last.
pub const RECENT: &str = "::recent";

/// `::tag Work` stands for the files with a tag. Which ones these are is told by [`crate::listing::Order::only`].
pub fn tag_of(path: &Path) -> Option<&str> {
    path.to_str()?.strip_prefix("::tag ")
}

pub fn of_tag(name: &str) -> PathBuf {
    PathBuf::from(format!("::tag {name}"))
}

/// Whether files can be dropped there. Recent files and tags are only lists.
pub fn takes_files(path: &Path) -> bool {
    !path.as_os_str().is_empty() && !is_recent(path) && tag_of(path).is_none()
}

pub fn is_bin(path: &Path) -> bool {
    path == Path::new(BIN)
}

pub fn is_recent(path: &Path) -> bool {
    path == Path::new(RECENT)
}

pub(crate) struct Listed {
    pub path: PathBuf,
    pub name: String,
    /// Where it was before it was deleted.
    pub origin: Option<String>,
    pub size: u64,
    /// When it was deleted, or used last.
    pub time: FILETIME,
    pub is_folder: bool,
}

/// Runs with COM as the shell wants it. For threads of our own.
fn with_com<T>(work: impl FnOnce() -> T) -> T {
    // SAFETY: balanced below.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let out = work();
    if com {
        // SAFETY: matches the successful call.
        unsafe { CoUninitialize() };
    }
    out
}

/// Everything in the Recycle Bin, with the path under which the file is kept. Needs COM on this thread.
pub(crate) fn bin_items() -> Result<Vec<(IShellItem2, PathBuf)>> {
    // SAFETY: plain COM calls; strings are freed by `take_string`.
    unsafe {
        let bin: IShellItem = SHGetKnownFolderItem(&FOLDERID_RecycleBinFolder, KF_FLAG_DEFAULT, None)?;
        let list: IEnumShellItems = bin.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
        let mut all = vec![];
        loop {
            let (mut one, mut count) = ([None], 0);
            list.Next(&mut one, Some(&mut count))?;
            let Some(item) = one[0].take().filter(|_| count > 0) else { return Ok(all) };
            if let Some(path) = take_string(item.GetDisplayName(SIGDN_FILESYSPATH)) {
                all.push((item.cast()?, PathBuf::from(path)));
            }
        }
    }
}

pub(crate) fn origin(item: &IShellItem2) -> Option<String> {
    // SAFETY: the string is freed by `take_string`.
    take_string(unsafe { item.GetString(&DELETED_FROM) })
}

/// The name that it had, with its ending even when Explorer hides those.
pub(crate) fn old_name(item: &IShellItem2) -> Option<String> {
    // SAFETY: as above.
    let shown = take_string(unsafe { item.GetDisplayName(SIGDN_PARENTRELATIVEEDITING) })?;
    // SAFETY: as above.
    let kept = PathBuf::from(take_string(unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) })?);
    // SAFETY: plain call.
    let is_folder = unsafe { item.GetAttributes(SFGAO_FOLDER) }.is_ok_and(|a| a.0 != 0);
    let ending = kept.extension().filter(|_| !is_folder || kept.is_file()).map(|e| e.to_string_lossy().into_owned());
    Some(match ending {
        Some(e) if !shown.to_lowercase().ends_with(&format!(".{}", e.to_lowercase())) => format!("{shown}.{e}"),
        _ => shown,
    })
}

pub(crate) fn bin() -> Result<Vec<Listed>> {
    with_com(|| {
        let listed = |(item, path): (IShellItem2, PathBuf)| {
            let is_folder = path.is_dir();
            Some(Listed {
                name: old_name(&item)?,
                origin: origin(&item),
                // SAFETY: plain calls.
                size: if is_folder { 0 } else { unsafe { item.GetUInt64(&PKEY_Size) }.unwrap_or(0) },
                // SAFETY: as above.
                time: unsafe { item.GetFileTime(&DATE_DELETED) }.unwrap_or_default(),
                is_folder,
                path,
            })
        };
        Ok(bin_items()?.into_iter().filter_map(listed).collect())
    })
}

/// The files that Windows has noted as used last. It keeps none when the user has switched that off, and then there are none here.
pub(crate) fn recent() -> Vec<Listed> {
    // For tests: another folder with links.
    let folder = std::env::var_os("MONET_RECENT").map(PathBuf::from).or_else(|| {
        // SAFETY: a constant id; the string is freed by `take_string`.
        take_string(unsafe { SHGetKnownFolderPath(&FOLDERID_Recent, KF_FLAG_DEFAULT, None) }).map(PathBuf::from)
    });
    with_com(|| folder.map_or_else(Vec::new, |f| recent_in(&f)))
}

fn recent_in(folder: &Path) -> Vec<Listed> {
    const MOST: usize = 200;
    let links = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut links: Vec<_> = links
        .filter(|e| e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    links.sort_by(|a, b| b.cmp(a));
    let mut out: Vec<Listed> = vec![];
    for (used, link) in links {
        let Some(path) = target(&link) else { continue };
        // A drive that is away would make everybody wait, so only fixed ones are asked.
        let info = if is_fixed(&path) { std::fs::metadata(&path).ok() } else { None };
        if info.is_none() && is_fixed(&path) || info.as_ref().is_some_and(|i| i.is_dir()) || out.iter().any(|o| o.path == path) {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else { continue };
        let ticks = used.duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos() as u64 / 100 + 116_444_736_000_000_000;
        let time = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
        out.push(Listed { size: info.map_or(0, |i| i.len()), path, name, origin: None, time, is_folder: false });
        if out.len() == MOST {
            break;
        }
    }
    out
}

/// What a shortcut leads to, as it is written there. Does not look for it.
fn target(link: &Path) -> Option<PathBuf> {
    // SAFETY: plain COM calls; the buffer has its size.
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shell.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        let (mut name, mut data) = ([0u16; 1024], WIN32_FIND_DATAW::default());
        shell.GetPath(&mut name, &mut data, 0).ok()?;
        let end = name.iter().position(|c| *c == 0)?;
        (end > 0).then(|| PathBuf::from(String::from_utf16_lossy(&name[..end])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_files_come_from_links() {
        let base = std::env::temp_dir().join(format!("monet recent {}", std::process::id()));
        let links = base.join("links");
        std::fs::create_dir_all(&links).unwrap();
        std::fs::write(base.join("ü.txt"), "123").unwrap();
        with_com(|| {
            for (name, to) in
                [("a", base.join("ü.txt")), ("same", base.join("ü.txt")), ("folder", base.clone()), ("gone", base.join("gone.txt"))]
            {
                // SAFETY: plain COM calls; strings outlive them.
                unsafe {
                    let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                    shell.SetPath(&HSTRING::from(to.as_path())).unwrap();
                    let file: IPersistFile = shell.cast().unwrap();
                    file.Save(&HSTRING::from(links.join(format!("{name}.lnk")).as_path()), true).unwrap();
                }
            }
            let all = recent_in(&links);
            assert_eq!(all.iter().map(|l| (&*l.name, l.size)).collect::<Vec<_>>(), [("ü.txt", 3)]);
        });
        std::fs::remove_dir_all(&base).unwrap();
    }
}
