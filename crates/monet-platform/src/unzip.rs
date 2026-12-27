//! Unpacks ordinary ZIP files with all processors. Windows does it with one, and slowly for many small files. Whatever is out of the
//! ordinary is left to Windows: a password, another method, links, and names that lead elsewhere or that Windows does not allow.
//!
//! Everything goes into one new folder that is made here, so nothing of the user can be replaced or lost.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    os::windows::fs::FileExt,
    path::{Component, Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
};

use windows::{Win32::Storage::FileSystem::GetDiskFreeSpaceExW, core::HSTRING};
use zip::{CompressionMethod, ZipArchive};

use crate::{fileops::free_name, talk::Talk};

/// A file that several threads read at places of their own.
#[derive(Clone)]
struct Shared {
    file: Arc<File>,
    at: u64,
    len: u64,
    buffer: Vec<u8>,
    /// Where in the file the buffer begins.
    start: u64,
}

impl Shared {
    fn open(path: &Path) -> io::Result<Self> {
        let file = File::open(path)?;
        let len = file.metadata()?.len();
        Ok(Self { file: Arc::new(file), at: 0, len, buffer: vec![], start: 0 })
    }
}

impl Read for Shared {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let inside = self.at.checked_sub(self.start).filter(|i| *i < self.buffer.len() as u64);
        let from = match inside {
            Some(i) => i as usize,
            None if out.len() >= 64 * 1024 => {
                let count = self.file.seek_read(out, self.at)?;
                self.at += count as u64;
                return Ok(count);
            }
            None => {
                self.buffer.resize(64 * 1024, 0);
                let count = self.file.seek_read(&mut self.buffer, self.at)?;
                self.buffer.truncate(count);
                self.start = self.at;
                0
            }
        };
        let count = out.len().min(self.buffer.len() - from);
        out[..count].copy_from_slice(&self.buffer[from..from + count]);
        self.at += count as u64;
        Ok(count)
    }
}

impl Seek for Shared {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

/// The path in an archive as a path below a folder. `None` when it could lead out of it, or when Windows would read it differently.
fn inside(name: &str) -> Option<PathBuf> {
    const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
    let path = PathBuf::from(name.replace('/', "\\"));
    for part in path.components() {
        let Component::Normal(part) = part else { return None };
        let part = part.to_str()?;
        let before = part.split('.').next().unwrap_or_default().trim_end().to_uppercase();
        let port = (before.starts_with("COM") || before.starts_with("LPT")) && before.chars().count() == 4;
        if port || DEVICES.contains(&&*before) || part.ends_with(['.', ' ']) || part.contains(|c: char| c < ' ' || r#"<>:"|?*"#.contains(c))
        {
            return None;
        }
    }
    (path.components().next().is_some()).then_some(path)
}

struct Job {
    index: usize,
    path: PathBuf,
    size: u64,
}

struct Plan {
    folders: Vec<PathBuf>,
    files: Vec<Job>,
    bytes: u64,
}

/// What there is to do. `None` when Windows has to do it.
fn plan(archive: &mut ZipArchive<Shared>) -> Option<Plan> {
    let mut plan = Plan { folders: vec![], files: vec![], bytes: 0 };
    let mut seen = HashSet::new();
    for index in 0..archive.len() {
        let file = archive.by_index_raw(index).ok()?;
        let known = matches!(file.compression(), CompressionMethod::Stored | CompressionMethod::Deflated);
        if file.encrypted() || file.is_symlink() || !known {
            return None;
        }
        let path = inside(&file.name().ok()?)?;
        if file.is_dir() {
            plan.folders.push(path);
            continue;
        }
        if !seen.insert(path.to_string_lossy().to_lowercase()) {
            return None;
        }
        plan.bytes = plan.bytes.checked_add(file.size())?;
        plan.files.push(Job { index, path, size: file.size() });
    }
    (!plan.files.is_empty()).then_some(plan)
}

/// The one folder that everything is in.
fn root(plan: &Plan) -> Option<String> {
    let first = |p: &Path| p.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned());
    let name = first(&plan.files[0].path)?;
    let deep = |p: &PathBuf| p.components().count() > 1;
    let all = plan.files.iter().all(|f| deep(&f.path) && first(&f.path).as_ref() == Some(&name))
        && plan.folders.iter().all(|f| first(f).as_ref() == Some(&name));
    all.then_some(name)
}

fn free_space(folder: &Path) -> Option<u64> {
    let mut free = 0;
    // SAFETY: plain query with a live pointer.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// Unpacks everything into a new folder in `to`, called `name` or like the one folder that the archive has. Returns that folder.
/// `None` when this archive is one for Windows; nothing has been made then.
pub(crate) fn extract(archive: &Path, to: &Path, name: &str, talk: &Talk) -> Option<Result<PathBuf, String>> {
    if !archive.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        return None;
    }
    let mut zip = ZipArchive::new(Shared::open(archive).ok()?).ok()?;
    let mut plan = plan(&mut zip)?;
    if free_space(to).is_some_and(|free| free < plan.bytes) {
        return Some(Err("There is not enough space on this drive".into()));
    }
    let root = root(&plan);
    if root.is_some() {
        let below = |p: &Path| p.components().skip(1).collect::<PathBuf>();
        plan.files.iter_mut().for_each(|f| f.path = below(&f.path));
        plan.folders.iter_mut().for_each(|f| *f = below(f));
    }
    let folder = to.join(free_name(to, root.as_deref().unwrap_or(name)));
    if let Err(error) = fs::create_dir(&folder) {
        return Some(Err(error.to_string()));
    }
    let result = run(archive, &zip, &plan, &folder, talk);
    if result.is_err() {
        // Only what was made here a moment ago.
        let _ = fs::remove_dir_all(&folder);
    }
    Some(result.map(|()| folder))
}

fn run(archive: &Path, zip: &ZipArchive<Shared>, plan: &Plan, folder: &Path, talk: &Talk) -> Result<(), String> {
    let folders: HashSet<&Path> =
        plan.folders.iter().map(PathBuf::as_path).chain(plan.files.iter().filter_map(|f| f.path.parent())).collect();
    for f in folders {
        fs::create_dir_all(folder.join(f)).map_err(|e| format!("{}: {e}", f.display()))?;
    }
    let mark = fs::read(note(archive)).ok();
    let (next, bytes, items) = (AtomicUsize::new(0), AtomicU64::new(0), AtomicU64::new(0));
    let (failed, error) = (AtomicBool::new(false), Mutex::new(None));
    let threads = std::thread::available_parallelism().map_or(4, usize::from).min(16).min(plan.files.len());
    let work = || {
        let (mut zip, mut buffer) = (zip.clone(), vec![0; 256 * 1024]);
        while !failed.load(Relaxed)
            && let Some(job) = plan.files.get(next.fetch_add(1, Relaxed))
        {
            let result = one(&mut zip, job, folder, mark.as_deref(), &mut buffer, |count| {
                let done = bytes.fetch_add(count, Relaxed) + count;
                talk.wait_while_paused();
                talk.advance((done, plan.bytes), (items.load(Relaxed), plan.files.len() as u64), &job.path);
                !failed.load(Relaxed) && !talk.is_cancelled()
            });
            items.fetch_add(1, Relaxed);
            if let Err(e) = result {
                failed.store(true, Relaxed);
                error.lock().unwrap().get_or_insert(format!("Nothing was extracted. {}: {e}", job.path.display()));
            }
        }
    };
    std::thread::scope(|scope| (0..threads).for_each(|_| _ = scope.spawn(work)));
    if talk.is_cancelled() {
        // Not worth a message.
        return Err(String::new());
    }
    error.into_inner().unwrap().map_or(Ok(()), Err)
}

fn one(
    zip: &mut ZipArchive<Shared>,
    job: &Job,
    folder: &Path,
    mark: Option<&[u8]>,
    buffer: &mut [u8],
    mut go: impl FnMut(u64) -> bool,
) -> io::Result<()> {
    let mut from = zip.by_index(job.index).map_err(io::Error::other)?;
    let path = folder.join(&job.path);
    let mut to = File::create_new(&path)?;
    let mut left = job.size;
    loop {
        // The sum of the contents is checked by the reader at the end.
        let count = from.read(buffer)?;
        if count == 0 {
            break;
        }
        // More than the archive said, so more than there was room for.
        left = left.checked_sub(count as u64).ok_or_else(|| io::Error::other("the archive is damaged"))?;
        to.write_all(&buffer[..count])?;
        if !go(count as u64) {
            return Err(io::Error::other("stopped"));
        }
    }
    if let Some(mark) = mark {
        fs::write(note(&path), mark)?;
    }
    if let Some(time) = from.last_modified().and_then(crate::archive::time_from) {
        let _ = to.set_modified(time);
    }
    Ok(())
}

/// Where Windows keeps that a file came from the internet.
fn note(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(":Zone.Identifier");
    name.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stay_in_the_folder() {
        assert_eq!(inside("a/b c/d.txt"), Some(r"a\b c\d.txt".into()));
        assert_eq!(inside("a/"), Some("a".into()));
        for bad in ["../a", "a/../../b", "/a", "C:/a", "C:a", r"\\server\x\a", "a:b", "nul", "a/COM1.txt", "a.", "a ", "a?b", ""] {
            assert_eq!(inside(bad), None, "{bad}");
        }
        assert!(inside("console/common.txt").is_some());
    }
}
