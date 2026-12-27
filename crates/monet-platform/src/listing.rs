//! Contents of one folder: read on a thread of its own, sorted, filtered, and kept up to date.
//!
//! A folder on a network drive that is gone can block for half a minute, and Windows cannot be stopped in the middle.
//! So each folder that is opened gets a new thread, and the one for the last folder is left alone until it notices.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet, VecDeque},
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf, Prefix},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, FILETIME, HANDLE, WAIT_OBJECT_0},
        Globalization::{LCMAP_SORTKEY, LCMapStringEx, NORM_IGNORECASE, SORT_DIGITSASNUMBERS},
        Storage::FileSystem::*,
        System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects, WaitForSingleObject},
    },
    core::{Error, HRESULT, PCWSTR},
};

use crate::{Wake, archive, lists};

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: OsString,
    /// The name as text, for showing and searching. Of something found in a subfolder, `name` is the way there and this only the end.
    pub text: Box<str>,
    pub size: u64,
    /// UTC in seconds.
    pub modified: i64,
    pub attributes: u32,
    /// It is in the second folder of the list, see [`Lister::open_both`].
    pub elsewhere: bool,
    /// A symbolic link or a junction. Files of a cloud are no links, although Windows marks them in a similar way.
    link: bool,
    /// It is in an archive, so there is no file of its own yet.
    pub packed: bool,
    /// Where it was before it was deleted.
    pub origin: Option<Box<str>>,
    /// A folder that somebody has measured. `size` is that of everything in it then.
    pub measured: bool,
    /// Bytes that sort like the user expects: "file 2" before "file 10".
    key: Box<[u8]>,
}

impl Entry {
    fn has(&self, flag: FILE_FLAGS_AND_ATTRIBUTES) -> bool {
        self.attributes & flag.0 != 0
    }

    pub fn is_folder(&self) -> bool {
        self.has(FILE_ATTRIBUTE_DIRECTORY)
    }

    pub fn is_hidden(&self) -> bool {
        self.has(FILE_ATTRIBUTE_HIDDEN)
    }

    /// A symbolic link or a junction.
    pub fn is_link(&self) -> bool {
        self.link
    }

    /// In the cloud only: reading it would download it.
    pub fn is_online_only(&self) -> bool {
        self.has(FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS) || self.has(FILE_ATTRIBUTE_RECALL_ON_OPEN) || self.has(FILE_ATTRIBUTE_OFFLINE)
    }

    /// In lower case, without the dot. Folders have none.
    pub fn extension(&self) -> String {
        let dot = self.text.rfind('.').filter(|i| *i > 0 && !self.is_folder());
        dot.map_or_else(String::new, |i| self.text[i + 1..].to_lowercase())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Name,
    Modified,
    Kind,
    Size,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Order {
    pub by: SortBy,
    pub descending: bool,
    pub hidden: bool,
    /// Only names that contain this, or that look like it when it has `*` or `?`.
    pub filter: String,
    /// With a filter: looks into the folders below as well.
    pub deep: bool,
    /// Only files with these endings, and folders.
    pub kinds: Vec<String>,
    /// Folders lie between the files and not before them.
    pub mixed: bool,
    /// The files of a list that is no folder.
    pub only: Option<Arc<Vec<PathBuf>>>,
    /// Sizes of folders, as far as somebody asked for them.
    pub sizes: Arc<HashMap<OsString, u64>>,
}

impl Order {
    /// The list holds what was found in the folder and everything below it.
    pub fn is_search(&self) -> bool {
        self.deep && !self.filter.trim().is_empty()
    }
}

#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub path: PathBuf,
    pub entries: Arc<Vec<Entry>>,
    /// Entries before the filter and without hidden ones that are not shown.
    pub total: usize,
    /// All of the folder has been read.
    pub done: bool,
    /// The search found more than it keeps.
    pub capped: bool,
    /// The archive that the folder is in, or is.
    pub archive: Option<PathBuf>,
    pub error: Option<String>,
    /// Goes up with each change.
    pub version: u64,
}

struct Job {
    stop: AtomicBool,
    order: Mutex<Order>,
    /// Signalled when the order changed, for a new look, or to stop.
    event: HANDLE,
    again: AtomicBool,
}

// SAFETY: an event handle can be used from every thread.
unsafe impl Send for Job {}
// SAFETY: as above.
unsafe impl Sync for Job {}

impl Job {
    fn signal(&self) {
        // SAFETY: the handle lives as long as `self`.
        let _ = unsafe { SetEvent(self.event) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: closed once.
        let _ = unsafe { CloseHandle(self.event) };
    }
}

pub struct Lister {
    state: Arc<Mutex<Listing>>,
    job: Option<Arc<Job>>,
    order: Order,
    /// The folders that are open.
    place: Option<(PathBuf, Option<PathBuf>)>,
    wake: Wake,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Lister {
    pub fn new(wake: Wake) -> Self {
        Self { state: Arc::default(), job: None, order: Order::default(), place: None, wake }
    }

    pub fn listing(&self) -> Listing {
        lock(&self.state).clone()
    }

    pub fn order(&self) -> &Order {
        &self.order
    }

    pub fn open(&mut self, path: &Path) {
        self.open_both(path, None);
    }

    /// Shows two folders as one, as the desktop does with that of the user and that of everybody. Names of the second one that are
    /// also in the first are left out, so that a name always means one file.
    pub fn open_both(&mut self, path: &Path, also: Option<&Path>) {
        self.stop();
        let mut state = lock(&self.state);
        *state = Listing { path: path.to_owned(), version: state.version + 1, ..Default::default() };
        drop(state);
        self.place = Some((path.to_owned(), also.map(Path::to_owned)));
        self.begin();
    }

    fn begin(&mut self) {
        self.stop();
        let Some((path, also)) = self.place.clone() else { return };
        // SAFETY: an unnamed event that resets itself.
        let Ok(event) = (unsafe { CreateEventW(None, false, false, None) }) else { return };
        let job =
            Arc::new(Job { stop: AtomicBool::new(false), order: Mutex::new(self.order.clone()), event, again: AtomicBool::new(false) });
        self.job = Some(job.clone());
        let (state, wake) = (self.state.clone(), self.wake.clone());
        if self.order.is_search() {
            std::thread::spawn(move || search(&job, &state, &wake, &path));
        } else {
            std::thread::spawn(move || run(&job, &state, &wake, &path, also.as_deref()));
        }
    }

    pub fn set_order(&mut self, order: Order) {
        if self.order != order {
            let was = std::mem::replace(&mut self.order, order.clone());
            let other = was.is_search() != order.is_search()
                || was.only != order.only
                || order.is_search() && (was.filter.trim() != order.filter.trim() || was.hidden != order.hidden);
            if other {
                // The old list stays until the new one is there.
                let mut state = lock(&self.state);
                (state.done, state.version) = (false, state.version + 1);
                drop(state);
                self.begin();
                (self.wake)();
            } else if let Some(job) = &self.job {
                *lock(&job.order) = order;
                job.signal();
            }
        }
    }

    pub fn refresh(&self) {
        if let Some(job) = &self.job {
            job.again.store(true, Ordering::Release);
            job.signal();
        }
    }

    fn stop(&mut self) {
        if let Some(job) = self.job.take() {
            job.stop.store(true, Ordering::Release);
            job.signal();
        }
    }
}

impl Drop for Lister {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Changes come in groups, for example while an archive is unpacked.
const SETTLE: Duration = Duration::from_millis(200);
/// How often a large folder shows what has been read so far.
const PART: Duration = Duration::from_millis(250);

fn run(job: &Job, state: &Mutex<Listing>, wake: &Wake, path: &Path, also: Option<&Path>) {
    let archive = archive::around(path);
    let publish = |raw: &[Entry], done: bool, error: Option<String>| {
        let order = lock(&job.order).clone();
        let (entries, total) = arrange(raw, &order);
        let mut now = lock(state);
        // Checked under the lock, so that an old folder never replaces a new one.
        if !job.stop.load(Ordering::Acquire) {
            *now = Listing {
                path: path.to_owned(),
                entries: Arc::new(entries),
                total,
                done,
                capped: false,
                archive: archive.clone(),
                error,
                version: now.version + 1,
            };
            drop(now);
            wake();
        }
    };
    let folders: Vec<&Path> = [path].into_iter().chain(also).collect();
    let mut watches: Vec<Option<Watch>> = folders.iter().map(|_| None).collect();
    let mut first = true;
    loop {
        // Before reading, so that no change in between is missed.
        for (watch, folder) in watches.iter_mut().zip(&folders) {
            if watch.is_none() {
                *watch = Watch::new(folder);
            }
        }
        let mut shown = Instant::now();
        let mut raw = vec![];
        let only = lock(&job.order).only.clone();
        let result = read_in(archive.is_some(), path, only.as_deref(), |entry| {
            raw.push(entry);
            // Large folders show up in parts, but only the first time: later the old list is there.
            if first && raw.len().is_multiple_of(512) && shown.elapsed() > PART {
                publish(&raw, false, None);
                shown = Instant::now();
            }
            !job.stop.load(Ordering::Acquire)
        });
        first = false;
        let error = result.err().map(|e| e.message().trim().to_owned());
        if error.is_some() {
            raw.clear();
        }
        if let Some(also) = also {
            let own: HashSet<String> = raw.iter().map(|e| e.text.to_lowercase()).collect();
            // It may be missing, which is no reason to show nothing.
            let _ = read(also, |entry| {
                if !own.contains(&entry.text.to_lowercase()) {
                    raw.push(Entry { elsewhere: true, ..entry });
                }
                !job.stop.load(Ordering::Acquire)
            });
        }
        publish(&raw, true, error.clone());
        loop {
            let handles: Vec<HANDLE> = [job.event].into_iter().chain(watches.iter().flatten().map(|w| w.0)).collect();
            // SAFETY: both handles stay open during the wait.
            let woken = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
            if job.stop.load(Ordering::Acquire) {
                return;
            }
            if woken == WAIT_OBJECT_0 && !job.again.swap(false, Ordering::AcqRel) {
                publish(&raw, true, error.clone());
                continue;
            }
            if woken != WAIT_OBJECT_0 {
                std::thread::sleep(SETTLE);
                // A folder itself is gone: read once more to say so, and watch again from the next refresh on.
                for watch in &mut watches {
                    *watch = watch.take().filter(Watch::again);
                }
            }
            break;
        }
    }
}

/// Nobody reads more, and each one costs memory.
const MOST: usize = 10_000;

/// Looks for names in a folder and in all below it. Links are not followed, because they can lead in a circle, and folders that are only
/// online are not opened. What cannot be read is left out.
fn search(job: &Job, state: &Mutex<Listing>, wake: &Wake, path: &Path) {
    let stopped = || job.stop.load(Ordering::Acquire);
    let archive = archive::around(path);
    // Somebody is still typing.
    std::thread::sleep(SETTLE);
    while !stopped() {
        let order = lock(&job.order).clone();
        let wanted = order.filter.trim().to_lowercase();
        let publish = |raw: &[Entry], done: bool, error: Option<String>| {
            let (entries, total) = arrange(raw, &lock(&job.order).clone());
            let capped = raw.len() >= MOST;
            let mut now = lock(state);
            if !stopped() {
                *now = Listing {
                    path: path.to_owned(),
                    entries: Arc::new(entries),
                    total,
                    done,
                    capped,
                    archive: archive.clone(),
                    error,
                    version: now.version + 1,
                };
                drop(now);
                wake();
            }
        };
        let (mut raw, mut error, mut shown, mut published) = (Vec::new(), None, Instant::now(), 0);
        // Near ones first.
        let mut folders = VecDeque::from([PathBuf::new()]);
        while let Some(way) = folders.pop_front() {
            let result = read_in(archive.is_some(), &path.join(&way), None, |entry| {
                if order.hidden || !entry.is_hidden() {
                    let place = way.join(&entry.name);
                    let fits = fits(&entry.text.to_lowercase(), &wanted);
                    if entry.is_folder() && !entry.is_link() && !entry.is_online_only() {
                        folders.push_back(place.clone());
                    }
                    if fits {
                        raw.push(Entry { name: place.into_os_string(), ..entry });
                    }
                }
                !stopped() && raw.len() < MOST
            });
            if let (true, Err(e)) = (way.as_os_str().is_empty(), result) {
                error = Some(e.message().trim().to_owned());
            }
            if stopped() || raw.len() >= MOST {
                break;
            }
            if raw.len() > published && shown.elapsed() > PART {
                publish(&raw, false, None);
                (shown, published) = (Instant::now(), raw.len());
            }
        }
        publish(&raw, true, error.clone());
        while !stopped() {
            // SAFETY: the event lives as long as the job.
            unsafe { WaitForSingleObject(job.event, INFINITE) };
            if job.again.swap(false, Ordering::AcqRel) {
                break;
            }
            publish(&raw, true, error.clone());
        }
    }
}

/// Whether a name has this in it, or looks like it: `*` stands for anything, `?` for one letter. Both in lower case.
fn fits(name: &str, wanted: &str) -> bool {
    if !wanted.contains(['*', '?']) {
        return name.contains(wanted);
    }
    let (name, wanted): (Vec<char>, Vec<char>) = (name.chars().collect(), wanted.chars().collect());
    let (mut n, mut w) = (0, 0);
    // Where the last star was, and how much of the name it has taken.
    let mut star = None;
    while n < name.len() {
        match wanted.get(w) {
            Some('*') => {
                star = Some((w, n));
                w += 1;
            }
            Some(c) if *c == '?' || *c == name[n] => (n, w) = (n + 1, w + 1),
            _ => {
                let Some((at, taken)) = star else { return false };
                star = Some((at, taken + 1));
                (n, w) = (taken + 1, at + 1);
            }
        }
    }
    wanted[w..].iter().all(|c| *c == '*')
}

struct Watch(HANDLE);

impl Watch {
    /// Only on fixed drives: an open handle would keep Windows from ejecting a stick.
    fn new(path: &Path) -> Option<Self> {
        if !is_fixed(path) {
            return None;
        }
        let name = long(path);
        let kinds = FILE_NOTIFY_CHANGE_FILE_NAME
            | FILE_NOTIFY_CHANGE_DIR_NAME
            | FILE_NOTIFY_CHANGE_SIZE
            | FILE_NOTIFY_CHANGE_LAST_WRITE
            | FILE_NOTIFY_CHANGE_ATTRIBUTES;
        // SAFETY: the name is null-terminated and outlives the call.
        unsafe { FindFirstChangeNotificationW(PCWSTR(name.as_ptr()), false, kinds) }.ok().map(Self)
    }

    fn again(&self) -> bool {
        // SAFETY: the handle is open.
        unsafe {
            for _ in 0..8 {
                if FindNextChangeNotification(self.0).is_err() {
                    return false;
                }
                if WaitForSingleObject(self.0, 0) != WAIT_OBJECT_0 {
                    break;
                }
            }
        }
        true
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        // SAFETY: closed once.
        let _ = unsafe { FindCloseChangeNotification(self.0) };
    }
}

/// `C:\` of `C:\a\b`.
fn root(path: &Path) -> Option<Vec<u16>> {
    let Some(Component::Prefix(p)) = path.components().next() else { return None };
    let (Prefix::Disk(d) | Prefix::VerbatimDisk(d)) = p.kind() else { return None };
    Some(vec![u16::from(d), u16::from(b':'), u16::from(b'\\'), 0])
}

pub fn is_fixed(path: &Path) -> bool {
    const FIXED: u32 = 3;
    // SAFETY: a null-terminated root.
    root(path).is_some_and(|r| unsafe { GetDriveTypeW(PCWSTR(r.as_ptr())) } == FIXED)
}

/// Null-terminated, in the form that has no limit of 260 characters.
pub(crate) fn long(path: &Path) -> Vec<u16> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    let prefix = |p: &str| p.encode_utf16().collect::<Vec<u16>>();
    let (a, b) = (u16::from(b'\\'), u16::from(b':'));
    let mut out = match &wide[..] {
        [x, y, z, ..] if *x == a && *y == a && (*z == u16::from(b'?') || *z == u16::from(b'.')) => wide,
        [x, y, rest @ ..] if *x == a && *y == a => [prefix(r"\\?\UNC\"), rest.to_vec()].concat(),
        [_, y, ..] if *y == b => [prefix(r"\\?\"), wide].concat(),
        _ => wide,
    };
    // This form does not understand the other slash.
    out.iter_mut().filter(|c| **c == u16::from(b'/')).for_each(|c| *c = a);
    out.push(0);
    out
}

fn read_in(archive: bool, path: &Path, only: Option<&Vec<PathBuf>>, mut each: impl FnMut(Entry) -> bool) -> windows::core::Result<()> {
    if lists::tag_of(path).is_some() {
        use std::os::windows::fs::MetadataExt;
        for file in only.into_iter().flatten() {
            let Some(name) = file.file_name() else { continue };
            // A drive that is away would make everybody wait.
            let info = if is_fixed(file) { std::fs::metadata(file).ok() } else { None };
            if info.is_none() && is_fixed(file) {
                continue;
            }
            let time = info.as_ref().map_or(0, |i| i.last_write_time());
            let text = name.to_string_lossy();
            each(Entry {
                name: file.clone().into_os_string(),
                size: info.as_ref().filter(|i| !i.is_dir()).map_or(0, |i| i.len()),
                modified: unix(FILETIME { dwLowDateTime: time as u32, dwHighDateTime: (time >> 32) as u32 }),
                attributes: info.map_or(FILE_ATTRIBUTE_NORMAL.0, |i| i.file_attributes()),
                elsewhere: false,
                link: false,
                packed: false,
                origin: None,
                measured: false,
                key: sort_key(&text.encode_utf16().collect::<Vec<_>>()),
                text: text.into(),
            });
        }
        return Ok(());
    }
    if lists::is_bin(path) || lists::is_recent(path) {
        let all = if lists::is_bin(path) { lists::bin()? } else { lists::recent() };
        for l in all {
            let wide: Vec<u16> = l.name.encode_utf16().collect();
            each(Entry {
                name: l.path.into_os_string(),
                text: l.name.into(),
                size: l.size,
                modified: unix(l.time),
                attributes: if l.is_folder { FILE_ATTRIBUTE_DIRECTORY.0 } else { FILE_ATTRIBUTE_NORMAL.0 },
                elsewhere: false,
                link: false,
                packed: false,
                origin: l.origin.map(Into::into),
                measured: false,
                key: sort_key(&wide),
            });
        }
        return Ok(());
    }
    if !archive {
        return read(path, each);
    }
    archive::read(path, |m| {
        let wide: Vec<u16> = m.name.encode_utf16().collect();
        each(Entry {
            name: OsString::from(&m.name),
            text: m.name.into(),
            size: m.size,
            modified: unix(m.modified),
            attributes: m.attributes,
            elsewhere: false,
            link: false,
            packed: true,
            origin: None,
            measured: false,
            key: sort_key(&wide),
        })
    })
}

fn unix(time: FILETIME) -> i64 {
    let time = u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    // Not everything in an archive has a date.
    if time == 0 { 0 } else { time as i64 / 10_000_000 - 11_644_473_600 }
}

pub(crate) fn is_junction(info: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::{FileTypeExt, MetadataExt};
    let kind = info.file_type();
    // Junctions count as links to folders here.
    info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && (kind.is_symlink_dir() || kind.is_symlink())
}

/// What is in a folder with everything below it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measured {
    pub size: u64,
    pub files: u64,
    pub folders: u64,
    /// Folders that could not be read, so there may be more.
    pub unread: u64,
}

/// Adds up the sizes of all files, without following links. `None` when it was stopped.
pub fn measure(path: &Path, stop: &AtomicBool) -> Option<Measured> {
    let mut sum = Measured::default();
    let mut waiting = vec![path.to_owned()];
    while let Some(folder) = waiting.pop() {
        let result = read(&folder, |e| {
            if e.is_folder() {
                sum.folders += 1;
                if !e.is_link() {
                    waiting.push(folder.join(&e.name));
                }
            } else {
                sum.files += 1;
                sum.size += e.size;
            }
            !stop.load(Ordering::Relaxed)
        });
        sum.unread += u64::from(result.is_err());
        if stop.load(Ordering::Relaxed) {
            return None;
        }
    }
    Some(sum)
}

/// Calls `each` for each entry until it returns false.
pub(crate) fn read(path: &Path, mut each: impl FnMut(Entry) -> bool) -> windows::core::Result<()> {
    let mut pattern = long(path);
    pattern.pop();
    if pattern.last() != Some(&u16::from(b'\\')) {
        pattern.push(u16::from(b'\\'));
    }
    pattern.extend([u16::from(b'*'), 0]);
    let mut data = WIN32_FIND_DATAW::default();
    // SAFETY: the pattern is null-terminated, `data` lives through the loop, and the handle is closed at its end.
    unsafe {
        let found = FindFirstFileExW(
            PCWSTR(pattern.as_ptr()),
            FindExInfoBasic,
            (&raw mut data).cast(),
            FindExSearchNameMatch,
            None,
            FIND_FIRST_EX_LARGE_FETCH,
        );
        let handle = match found {
            Ok(handle) => handle,
            // The root of an empty drive has not even `.`.
            Err(e) if e.code() == HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0) => return Ok(()),
            Err(e) => return Err(e),
        };
        let mut result = Ok(());
        loop {
            let len = data.cFileName.iter().position(|c| *c == 0).unwrap_or(data.cFileName.len());
            let name = &data.cFileName[..len];
            if name != [46] && name != [46, 46] && !each(entry(name, &data)) {
                break;
            }
            if let Err(e) = FindNextFileW(handle, &mut data) {
                if e.code() != HRESULT::from_win32(ERROR_NO_MORE_FILES.0) {
                    result = Err(e);
                }
                break;
            }
        }
        let _ = FindClose(handle);
        result
    }
}

fn entry(name: &[u16], data: &WIN32_FIND_DATAW) -> Entry {
    Entry {
        name: OsString::from_wide(name),
        text: String::from_utf16_lossy(name).into(),
        size: u64::from(data.nFileSizeHigh) << 32 | u64::from(data.nFileSizeLow),
        modified: unix(data.ftLastWriteTime),
        attributes: data.dwFileAttributes,
        elsewhere: false,
        // Only links have this bit in their tag.
        link: data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 && data.dwReserved0 & 0x2000_0000 != 0,
        packed: false,
        origin: None,
        measured: false,
        key: sort_key(name),
    }
}

/// A key instead of a comparison by Windows, which is not a total order, and sorting would panic on that.
fn sort_key(name: &[u16]) -> Box<[u8]> {
    if name.is_empty() {
        return Box::default();
    }
    let flags = LCMAP_SORTKEY | NORM_IGNORECASE.0 | SORT_DIGITSASNUMBERS.0;
    // SAFETY: the second call gets room for as many units as the first one asked for in bytes, which is more than enough.
    unsafe {
        let len = LCMapStringEx(PCWSTR::null(), flags, name, None, None, None, windows::Win32::Foundation::LPARAM(0));
        let len = usize::try_from(len).unwrap_or(0);
        if len == 0 {
            return name.iter().flat_map(|c| c.to_be_bytes()).collect();
        }
        let mut key = vec![0u16; len];
        LCMapStringEx(PCWSTR::null(), flags, name, Some(&mut key), None, None, windows::Win32::Foundation::LPARAM(0));
        key.into_iter().flat_map(u16::to_ne_bytes).take(len).collect()
    }
}

/// Folders first, unless they are mixed with the files, then in the chosen order. Returns the number before the filter as well.
fn arrange(raw: &[Entry], order: &Order) -> (Vec<Entry>, usize) {
    let kind = |e: &Entry| order.kinds.is_empty() || e.is_folder() || order.kinds.contains(&e.extension());
    let shown = |e: &&Entry| (order.hidden || !e.is_hidden()) && kind(e);
    let filter = order.filter.trim().to_lowercase();
    let total = raw.iter().filter(shown).count();
    let mut out: Vec<Entry> =
        raw.iter().filter(shown).filter(|e| filter.is_empty() || fits(&e.text.to_lowercase(), &filter)).cloned().collect();
    let way = |o: std::cmp::Ordering| if order.descending { o.reverse() } else { o };
    if !order.sizes.is_empty() {
        for e in &mut out {
            if let Some(size) = order.sizes.get(&e.name).filter(|_| e.is_folder()) {
                (e.size, e.measured) = (*size, true);
            }
        }
    }
    // What was found can have the same name in several folders.
    out.sort_unstable_by(|a, b| a.key.cmp(&b.key).then_with(|| a.name.cmp(&b.name)));
    // Stable as well, so that what is equal stays in the order of the names.
    match order.by {
        SortBy::Name if order.descending => out.reverse(),
        SortBy::Name => {}
        SortBy::Modified => out.sort_by(|a, b| way(a.modified.cmp(&b.modified))),
        // Folders that nobody measured count as empty and keep the order of their names.
        SortBy::Size => out.sort_by(|a, b| way(a.size.cmp(&b.size))),
        SortBy::Kind if order.descending => out.sort_by_cached_key(|e| Reverse(e.extension())),
        SortBy::Kind => out.sort_by_cached_key(Entry::extension),
    }
    // Stable, so the order stays within both groups.
    if !order.mixed {
        out.sort_by_key(|e| !e.is_folder());
    }
    (out, total)
}

/// Text of a Windows error code.
pub fn error_text(code: HRESULT) -> String {
    use windows::Win32::UI::Shell::*;
    // Windows has no words for these, or those of something else that has the same number.
    let words = match code {
        COPYENGINE_E_FILE_IS_FLD_DEST => "There is a folder with this name",
        COPYENGINE_E_FLD_IS_FILE_DEST => "There is a file with this name",
        COPYENGINE_E_SHARING_VIOLATION_SRC | COPYENGINE_E_SHARING_VIOLATION_DEST => "Another program uses it",
        COPYENGINE_E_ACCESS_DENIED_SRC | COPYENGINE_E_ACCESS_DENIED_DEST | COPYENGINE_E_REQUIRES_ELEVATION => "Windows does not allow it",
        COPYENGINE_E_PATH_NOT_FOUND_SRC => "It is not there any more",
        COPYENGINE_E_PATH_NOT_FOUND_DEST => "The folder to put it into is not there any more",
        COPYENGINE_E_DISK_FULL | COPYENGINE_E_DISK_FULL_CLEAN | COPYENGINE_E_REMOVABLE_FULL => "There is not enough room on the drive",
        COPYENGINE_E_FILE_TOO_LARGE => "It is too large for this drive",
        COPYENGINE_E_DEST_SUBTREE | COPYENGINE_E_DEST_SAME_TREE => "A folder cannot be put into itself",
        COPYENGINE_E_SAME_FILE => "It is there already",
        COPYENGINE_E_PATH_TOO_DEEP_SRC | COPYENGINE_E_PATH_TOO_DEEP_DEST => "The path is too long",
        COPYENGINE_E_NEWFILE_NAME_TOO_LONG | COPYENGINE_E_NEWFOLDER_NAME_TOO_LONG => "The name is too long",
        COPYENGINE_E_NET_DISCONNECT_SRC | COPYENGINE_E_NET_DISCONNECT_DEST => "The network drive does not answer",
        COPYENGINE_E_DIR_NOT_EMPTY => "The folder is not empty",
        _ => "",
    };
    if !words.is_empty() {
        return words.to_owned();
    }
    let text = if (code.0 as u32) >> 16 == 0x8027 { String::new() } else { Error::from_hresult(code).message().trim().to_owned() };
    if text.is_empty() { format!("Windows could not do this (0x{:08X})", code.0) } else { text }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(name: &str, size: u64, modified: i64, attributes: FILE_FLAGS_AND_ATTRIBUTES) -> Entry {
        let wide: Vec<u16> = name.encode_utf16().collect();
        Entry {
            name: name.into(),
            text: name.into(),
            size,
            modified,
            attributes: attributes.0,
            elsewhere: false,
            link: false,
            packed: false,
            origin: None,
            measured: false,
            key: sort_key(&wide),
        }
    }

    fn names(list: &[Entry]) -> Vec<&str> {
        list.iter().map(|e| &*e.text).collect()
    }

    #[test]
    fn numbers_sort_as_numbers_and_folders_come_first() {
        let n = FILE_ATTRIBUTE_NORMAL;
        let raw = [
            make("file 10.txt", 5, 3, n),
            make("File 2.txt", 9, 1, n),
            make("zoo", 0, 0, FILE_ATTRIBUTE_DIRECTORY),
            make("ähre.md", 1, 2, n),
            make(".secret", 1, 2, FILE_ATTRIBUTE_HIDDEN),
        ];
        let show = |order: Order| arrange(&raw, &order);
        let (list, total) = show(Order::default());
        assert_eq!((names(&list), total), (vec!["zoo", "ähre.md", "File 2.txt", "file 10.txt"], 4));
        assert_eq!(names(&show(Order { descending: true, ..Default::default() }).0), ["zoo", "file 10.txt", "File 2.txt", "ähre.md"]);
        assert_eq!(
            names(&show(Order { by: SortBy::Size, descending: true, ..Default::default() }).0),
            ["zoo", "File 2.txt", "file 10.txt", "ähre.md"]
        );
        assert_eq!(
            names(&show(Order { by: SortBy::Modified, descending: true, ..Default::default() }).0),
            ["zoo", "file 10.txt", "ähre.md", "File 2.txt"]
        );
        assert_eq!(names(&show(Order { by: SortBy::Kind, ..Default::default() }).0), ["zoo", "ähre.md", "File 2.txt", "file 10.txt"]);
        let (list, total) = show(Order { hidden: true, filter: " FILE ".into(), ..Default::default() });
        assert_eq!((names(&list), total), (vec!["File 2.txt", "file 10.txt"], 5));
    }

    #[test]
    fn long_names_get_the_form_without_a_limit() {
        let show = |p: &str| String::from_utf16_lossy(&long(Path::new(p))).trim_end_matches('\0').to_owned();
        assert_eq!(show(r"C:\a/b"), r"\\?\C:\a\b");
        assert_eq!(show(r"\\server\share\x"), r"\\?\UNC\server\share\x");
        assert_eq!(show(r"\\?\C:\a"), r"\\?\C:\a");
        assert_eq!(show(r"\\.\pipe"), r"\\.\pipe");
    }

    #[test]
    fn names_with_stars() {
        for (name, wanted) in [("report.pdf", "por"), ("report.pdf", "*.pdf"), ("a.b.pdf", "*.pdf"), ("img 1.png", "img ?.*"), ("x", "**")]
        {
            assert!(fits(name, wanted), "{name} {wanted}");
        }
        for (name, wanted) in [("report.pdfx", "*.pdf"), ("img 12.png", "img ?.*"), ("", "?"), ("ab", "a")] {
            assert!(wanted == "a" || !fits(name, wanted), "{name} {wanted}");
        }
    }

    #[test]
    fn a_search_goes_into_folders_but_not_through_links() {
        let base = std::env::temp_dir().join(format!("monet search {}", std::process::id()));
        std::fs::create_dir_all(base.join("a").join("b")).unwrap();
        std::fs::write(base.join("top note.txt"), "").unwrap();
        std::fs::write(base.join("a").join("b").join("Note 2.txt"), "").unwrap();
        std::fs::write(base.join("a").join("other.txt"), "").unwrap();
        // A junction back to the top, which would never end.
        let link = std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(base.join("a").join("loop note")).arg(&base).output();
        assert!(link.unwrap().status.success());
        let mut lister = Lister::new(Arc::new(|| ()));
        lister.open(&base);
        let ready = |lister: &Lister, count: usize| {
            let end = Instant::now() + Duration::from_secs(5);
            while !(lister.listing().done && lister.listing().entries.len() == count) {
                assert!(Instant::now() < end, "{:?}", names(&lister.listing().entries));
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        ready(&lister, 2);
        lister.set_order(Order { filter: "note".into(), deep: true, ..Default::default() });
        ready(&lister, 3);
        let list = lister.listing();
        assert_eq!(names(&list.entries), ["loop note", "Note 2.txt", "top note.txt"]);
        assert!(list.entries[0].is_link() && base.join(&list.entries[1].name).is_file());
        lister.set_order(Order { deep: true, ..Default::default() });
        ready(&lister, 2);
        drop(lister);
        std::fs::remove_dir(base.join("a").join("loop note")).unwrap();
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn folders_are_measured_and_sorted_by_it() {
        let base = std::env::temp_dir().join(format!("monet measure {}", std::process::id()));
        std::fs::create_dir_all(base.join("a").join("b")).unwrap();
        std::fs::write(base.join("a").join("x"), "12345").unwrap();
        std::fs::write(base.join("a").join("b").join("y"), "123").unwrap();
        let sum = measure(&base, &AtomicBool::new(false));
        assert_eq!(sum, Some(Measured { size: 8, files: 2, folders: 2, unread: 0 }));
        assert_eq!(measure(&base, &AtomicBool::new(true)), None);
        assert_eq!(measure(&base.join("gone"), &AtomicBool::new(false)).unwrap().unread, 1);
        std::fs::remove_dir_all(&base).unwrap();
        let d = FILE_ATTRIBUTE_DIRECTORY;
        let raw = [make("small", 0, 0, d), make("large", 0, 0, d), make("not known", 0, 0, d)];
        let sizes = Arc::new(HashMap::from([("small".into(), 1), ("large".into(), 9)]));
        let list = arrange(&raw, &Order { by: SortBy::Size, descending: true, sizes, ..Default::default() }).0;
        assert_eq!(names(&list), ["large", "small", "not known"]);
        assert!(list[1].measured && !list[2].measured);
    }

    #[test]
    fn extensions() {
        let ext = |name: &str, a| make(name, 0, 0, a).extension();
        let n = FILE_ATTRIBUTE_NORMAL;
        assert_eq!((ext("a.TXT", n), ext("a.tar.gz", n), ext(".git", n)), ("txt".into(), "gz".into(), String::new()));
        assert_eq!((ext("v1.2", FILE_ATTRIBUTE_DIRECTORY), ext("ä.", n)), (String::new(), String::new()));
    }

    #[test]
    fn a_folder_is_read_and_followed() {
        let base = std::env::temp_dir().join(format!("monet listing {}", std::process::id()));
        // Deeper than 260 characters.
        let deep = (0..6).fold(base.clone(), |p, i| p.join(format!("{i}{}", "x".repeat(60))));
        std::fs::create_dir_all(Path::new(&OsString::from_wide(&long(&deep)[..long(&deep).len() - 1]))).unwrap();
        std::fs::write(base.join("b.txt"), "12345").unwrap();
        std::fs::create_dir(base.join("empty")).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let mut lister = Lister::new(Arc::new(move || _ = tx.send(())));
        let wait = |lister: &Lister, test: &dyn Fn(&Listing) -> bool| {
            let end = Instant::now() + Duration::from_secs(5);
            while Instant::now() < end {
                if test(&lister.listing()) {
                    return true;
                }
                let _ = rx.recv_timeout(Duration::from_millis(50));
            }
            false
        };
        lister.open(&base);
        assert!(wait(&lister, &|l| l.done && l.entries.len() == 3));
        let list = lister.listing();
        assert_eq!((list.entries[2].size, list.entries[2].is_folder()), (5, false));
        std::fs::write(base.join("a new one.txt"), "").unwrap();
        assert!(wait(&lister, &|l| l.entries.iter().any(|e| &*e.text == "a new one.txt")), "changes show up");
        lister.set_order(Order { filter: "NEW".into(), ..Default::default() });
        assert!(wait(&lister, &|l| l.entries.len() == 1 && l.total == 4));
        lister.set_order(Order::default());
        lister.open(&deep);
        assert!(wait(&lister, &|l| l.done && l.path == deep && l.entries.is_empty() && l.error.is_none()));
        lister.open(&base.join("not there"));
        assert!(wait(&lister, &|l| l.error.is_some()));
        // A folder that is deleted while it is open, and then made again.
        let gone = base.join("gone");
        std::fs::create_dir(&gone).unwrap();
        std::fs::write(gone.join("a"), "").unwrap();
        lister.open(&gone);
        assert!(wait(&lister, &|l| l.done && l.entries.len() == 1));
        std::fs::remove_dir_all(&gone).unwrap();
        assert!(wait(&lister, &|l| l.error.is_some() && l.entries.is_empty()), "it says that it is gone");
        let version = lister.listing().version;
        lister.set_order(Order { hidden: true, ..Default::default() });
        assert!(wait(&lister, &|l| l.version > version) && lister.listing().error.is_some(), "and does not forget it");
        std::fs::create_dir(&gone).unwrap();
        lister.refresh();
        assert!(wait(&lister, &|l| l.error.is_none() && l.done));
        std::fs::write(gone.join("b"), "").unwrap();
        assert!(wait(&lister, &|l| l.entries.len() == 1), "it is watched again");
        drop(lister);
        let whole = long(&base);
        std::fs::remove_dir_all(OsString::from_wide(&whole[..whole.len() - 1])).unwrap();
    }
}
