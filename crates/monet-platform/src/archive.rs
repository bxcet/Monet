//! Archives. Windows shows what is in them as folders, for ZIP files and since Windows 11 23H2 also for 7z, RAR, TAR and others, and
//! `fileops.rs` copies out of them like from any folder. Only packing is done here, and that makes one new file.

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use windows::Win32::Storage::EnhancedStorage::{PKEY_DateModified, PKEY_Size};
use windows::Win32::{
    Foundation::FILETIME,
    Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL},
    System::{
        Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, IBindCtx},
        SystemServices::SFGAO_FOLDER,
    },
    UI::Shell::*,
};
use windows::core::{HSTRING, Interface, Result};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::{apps::take_string, listing::is_junction};

/// By the end of the name. A lone `.gz` is one packed file and no folder.
pub fn is_archive(name: &str) -> bool {
    let name = name.to_lowercase();
    [".zip", ".7z", ".rar", ".tar", ".tgz", ".tbz2", ".txz", ".tzst", ".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"]
        .iter()
        .any(|e| name.len() > e.len() && name.ends_with(e))
}

/// The archive that a path is, or that it leads into. Looks at the disk only when a part of it has the name of one.
pub fn around(path: &Path) -> Option<PathBuf> {
    let named = |p: &&Path| p.file_name().is_some_and(|n| is_archive(&n.to_string_lossy()));
    path.ancestors().filter(named).find(|p| p.is_file()).map(Path::to_owned)
}

/// The name without the ending: "trip" of "trip.tar.gz".
pub fn stem(archive: &Path) -> String {
    let name = archive.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let cut = name.rfind('.').unwrap_or(name.len());
    let cut = if name[..cut].to_lowercase().ends_with(".tar") { cut - 4 } else { cut };
    name[..cut].to_owned()
}

/// One thing in an archive.
pub(crate) struct Member {
    pub name: String,
    pub size: u64,
    pub modified: FILETIME,
    pub attributes: u32,
}

/// What is in a folder of an archive, or directly in the archive. Calls `each` until it returns false.
pub(crate) fn read(path: &Path, mut each: impl FnMut(Member) -> bool) -> Result<()> {
    // SAFETY: plain COM calls. The thread is one of ours, and this is balanced below.
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| {
            for item in items(path)? {
                let item: IShellItem2 = item.cast()?;
                let Some(name) = take_string(item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)) else { continue };
                let is_folder = item.GetAttributes(SFGAO_FOLDER).is_ok_and(|a| a.0 != 0);
                let member = Member {
                    name,
                    size: if is_folder { 0 } else { item.GetUInt64(&PKEY_Size).unwrap_or(0) },
                    modified: item.GetFileTime(&PKEY_DateModified).unwrap_or_default(),
                    attributes: if is_folder { FILE_ATTRIBUTE_DIRECTORY.0 } else { FILE_ATTRIBUTE_NORMAL.0 },
                };
                if !each(member) {
                    break;
                }
            }
            Ok(())
        })();
        if com {
            CoUninitialize();
        }
        result
    }
}

/// Needs COM on this thread.
pub(crate) fn items(path: &Path) -> Result<Vec<IShellItem>> {
    // SAFETY: plain COM calls; the name outlives them.
    unsafe {
        let folder: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(path), None::<&IBindCtx>)?;
        let list: IEnumShellItems = folder.BindToHandler(None::<&IBindCtx>, &BHID_EnumItems)?;
        let mut all = vec![];
        loop {
            let mut one = [None];
            let mut count = 0;
            list.Next(&mut one, Some(&mut count))?;
            match one[0].take() {
                Some(item) if count > 0 => all.push(item),
                _ => return Ok(all),
            }
        }
    }
}

/// Files that came from the internet have a note about it, and Windows warns before it opens them. What comes out of an archive has to
/// have the note of the archive, or it would be a way around that warning.
pub(crate) fn pass_on_mark(archive: &Path, made: &[PathBuf]) {
    let note = |p: &Path| {
        let mut name = p.as_os_str().to_owned();
        name.push(":Zone.Identifier");
        PathBuf::from(name)
    };
    let Ok(mark) = fs::read(note(archive)) else { return };
    let mut waiting = made.to_vec();
    while let Some(path) = waiting.pop() {
        let Ok(info) = fs::symlink_metadata(&path) else { continue };
        if info.is_dir() && !is_junction(&info) {
            waiting.extend(fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path()));
        } else if info.is_file() && fs::symlink_metadata(note(&path)).is_err() {
            let _ = fs::write(note(&path), &mark);
        }
    }
}

/// Packs files and folders into a new ZIP file. Stops at the first one that cannot be read, because an archive with something missing
/// is worse than none. Links are left out: they could lead in a circle.
pub fn pack(files: &[PathBuf], to: &Path, stop: &AtomicBool) -> std::result::Result<(), String> {
    // It would read what it writes, until the drive is full.
    if files.iter().any(|f| to.starts_with(f)) {
        return Err("The archive cannot be inside of what it holds".into());
    }
    let file = File::create_new(to).map_err(|e| e.to_string())?;
    let result = write(files, file, stop);
    if result.is_err() {
        // Only what was made here a moment ago.
        let _ = fs::remove_file(to);
    }
    result
}

/// One thing to pack.
struct Part {
    path: PathBuf,
    name: String,
    is_folder: bool,
    size: u64,
    time: zip::DateTime,
}

impl Part {
    fn options(&self) -> SimpleFileOptions {
        // These are packed already. Trying again takes long and gains nothing.
        const PACKED: [&str; 30] = [
            "7z", "aac", "apk", "avif", "br", "bz2", "cab", "docx", "flac", "gz", "heic", "jpeg", "jpg", "m4a", "mkv", "mov", "mp3", "mp4",
            "msix", "ogg", "opus", "png", "pptx", "rar", "webm", "webp", "woff2", "xlsx", "xz", "zip",
        ];
        let packed = self.path.extension().is_some_and(|e| PACKED.contains(&&*e.to_string_lossy().to_lowercase()));
        SimpleFileOptions::default()
            .compression_method(if packed { CompressionMethod::Stored } else { CompressionMethod::Deflated })
            .last_modified_time(self.time)
            .large_file(self.size >= 0xFFFF_0000)
    }
}

/// Everything in the order in which it goes into the archive.
fn parts(files: &[PathBuf], stop: &AtomicBool) -> std::result::Result<Vec<Part>, String> {
    let mut parts = vec![];
    let mut waiting: Vec<(PathBuf, String)> =
        files.iter().rev().filter_map(|f| Some((f.clone(), f.file_name()?.to_string_lossy().into_owned()))).collect();
    while let Some((path, name)) = waiting.pop() {
        if stop.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
        let info = fs::symlink_metadata(&path).map_err(|e| not_packed(&name, &e))?;
        if is_junction(&info) || info.file_type().is_symlink() {
            continue;
        }
        if info.is_dir() {
            let mut inside = vec![];
            for entry in fs::read_dir(&path).map_err(|e| not_packed(&name, &e))? {
                let entry = entry.map_err(|e| not_packed(&name, &e))?;
                inside.push((entry.path(), format!("{name}/{}", entry.file_name().to_string_lossy())));
            }
            waiting.extend(inside.into_iter().rev());
        }
        let time = info.modified().ok().and_then(time_of).unwrap_or_default();
        parts.push(Part { path, name, is_folder: info.is_dir(), size: info.len(), time });
    }
    Ok(parts)
}

fn not_packed(name: &str, error: &dyn std::fmt::Display) -> String {
    format!("Nothing was packed. {name}: {error}")
}

/// Copies a file into an archive that has just been told its name.
fn fill<W: Write + io::Seek>(zip: &mut ZipWriter<W>, part: &Part, buffer: &mut [u8], stop: &AtomicBool) -> std::result::Result<(), String> {
    let tell = |e: &dyn std::fmt::Display| not_packed(&part.name, e);
    let mut from = File::open(&part.path).map_err(|e| tell(&e))?;
    zip.start_file(&*part.name, part.options()).map_err(|e| tell(&e))?;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
        let count = from.read(buffer).map_err(|e| tell(&e))?;
        if count == 0 {
            return Ok(());
        }
        zip.write_all(&buffer[..count]).map_err(|e| tell(&e))?;
    }
}

/// Up to this size a file is packed in memory by one of the helpers. A larger one goes straight into the archive, on one processor.
const SMALL: u64 = 16 << 20;

/// The helpers pack files into small archives in memory, and this thread puts what is in those into the real one, in order.
fn write(files: &[PathBuf], to: File, stop: &AtomicBool) -> std::result::Result<(), String> {
    use std::sync::{Condvar, Mutex, atomic::AtomicUsize};
    let parts = parts(files, stop)?;
    let helped: Vec<usize> = (0..parts.len()).filter(|i| !parts[*i].is_folder && parts[*i].size <= SMALL).collect();
    let threads = std::thread::available_parallelism().map_or(4, usize::from).min(16).min(helped.len());
    // How far the helpers may be ahead, which limits the memory.
    let ahead = threads * 4;
    let next = AtomicUsize::new(0);
    // What is ready, and how many the archive has got.
    let (ready, changed) = (Mutex::new((std::collections::HashMap::new(), 0usize)), Condvar::new());
    let ended = AtomicBool::new(false);
    let help = || {
        let mut buffer = vec![0; 256 * 1024];
        loop {
            let turn = next.fetch_add(1, Ordering::Relaxed);
            let Some(&index) = helped.get(turn) else { return };
            let mut state = ready.lock().unwrap();
            while turn >= state.1 + ahead && !ended.load(Ordering::Relaxed) {
                state = changed.wait(state).unwrap();
            }
            drop(state);
            if ended.load(Ordering::Relaxed) {
                return;
            }
            let part = &parts[index];
            let mut one = ZipWriter::new(io::Cursor::new(Vec::new()));
            let result = fill(&mut one, part, &mut buffer, stop).and_then(|()| one.finish().map_err(|e| not_packed(&part.name, &e)));
            ready.lock().unwrap().0.insert(index, result);
            changed.notify_all();
        }
    };
    let collect = || {
        let mut zip = ZipWriter::new(io::BufWriter::with_capacity(1 << 20, to));
        let mut buffer = vec![0; 256 * 1024];
        for (index, part) in parts.iter().enumerate() {
            let tell = |e: &dyn std::fmt::Display| not_packed(&part.name, e);
            if part.is_folder {
                zip.add_directory(&*part.name, part.options()).map_err(|e| tell(&e))?;
            } else if part.size > SMALL {
                fill(&mut zip, part, &mut buffer, stop)?;
            } else {
                let mut state = ready.lock().unwrap();
                let one = loop {
                    if let Some(one) = state.0.remove(&index) {
                        state.1 += 1;
                        break one;
                    }
                    state = changed.wait(state).unwrap();
                };
                drop(state);
                changed.notify_all();
                let mut one = zip::ZipArchive::new(one?).map_err(|e| tell(&e))?;
                zip.raw_copy_file(one.by_index_raw(0).map_err(|e| tell(&e))?).map_err(|e| tell(&e))?;
            }
        }
        let mut out = zip.finish().map_err(|e| e.to_string())?;
        out.flush().map_err(|e| e.to_string())
    };
    std::thread::scope(|scope| {
        (0..threads).for_each(|_| _ = scope.spawn(help));
        let result = collect();
        // Under the lock, so that no helper goes to sleep after having looked.
        let state = ready.lock().unwrap();
        ended.store(true, Ordering::Relaxed);
        drop(state);
        changed.notify_all();
        result
    })
}

/// ZIP files keep local time.
fn time_of(time: std::time::SystemTime) -> Option<zip::DateTime> {
    use windows::Win32::{
        Foundation::SYSTEMTIME,
        System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime},
    };
    let ticks = time.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos() as u64 / 100 + 116_444_736_000_000_000;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut t) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: plain conversions with live pointers.
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut t).ok()?;
    }
    zip::DateTime::from_date_and_time(t.wYear, t.wMonth as u8, t.wDay as u8, t.wHour as u8, t.wMinute as u8, t.wSecond as u8).ok()
}

/// The other way.
pub(crate) fn time_from(time: zip::DateTime) -> Option<std::time::SystemTime> {
    use windows::Win32::{
        Foundation::SYSTEMTIME,
        System::Time::{SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime},
    };
    let local = SYSTEMTIME {
        wYear: time.year(),
        wMonth: time.month().into(),
        wDay: time.day().into(),
        wHour: time.hour().into(),
        wMinute: time.minute().into(),
        wSecond: time.second().into(),
        ..Default::default()
    };
    let (mut utc, mut file) = (SYSTEMTIME::default(), FILETIME::default());
    // SAFETY: plain conversions with live pointers.
    unsafe {
        TzSpecificLocalTimeToSystemTime(None, &local, &mut utc).ok()?;
        SystemTimeToFileTime(&utc, &mut file).ok()?;
    }
    let ticks = (u64::from(file.dwHighDateTime) << 32 | u64::from(file.dwLowDateTime)).checked_sub(116_444_736_000_000_000)?;
    Some(std::time::UNIX_EPOCH + std::time::Duration::from_nanos(ticks.checked_mul(100)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_archives() {
        assert!(is_archive("a.ZIP") && is_archive("a.tar.gz") && !is_archive("a.gz") && !is_archive(".zip") && !is_archive("zip"));
        assert_eq!((stem(Path::new(r"C:\a.b.zip")), stem(Path::new("x.TAR.gz"))), ("a.b".into(), "x".into()));
        assert_eq!(around(Path::new(r"C:\nothing.zip\a")), None);
    }
}
