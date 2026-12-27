//! Processes and the load of the computer, for the task manager.
//!
//! One thread takes a sample at a time. All processes come from a single call, so a sample costs about the same with 100 and with 500
//! of them. Names, descriptions and paths are looked up once for each process. Nothing runs while the window is hidden.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{RecvTimeoutError, Sender, channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use windows::{
    Wdk::System::SystemInformation::{NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS},
    Win32::{
        Foundation::{CloseHandle, HANDLE, HWND, LPARAM, STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING, WPARAM},
        NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2},
        Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW},
        System::{
            Performance::*,
            SystemInformation::{GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::*,
        },
        UI::WindowsAndMessaging::{EnumWindows, IsHungAppWindow, PostMessageW, WM_CLOSE},
    },
    core::{BOOL, HSTRING, PCWSTR, w},
};

use crate::{
    Wake,
    windows_list::{process_info, process_of, task_title},
};

/// `SYSTEM_PROCESS_INFORMATION` with the names of all its fields. Only what is used here has one that says what it is.
#[repr(C)]
#[derive(Clone, Copy)]
struct Raw {
    next: u32,
    threads: u32,
    private_set: i64,
    _a: [u32; 2],
    _cycles: u64,
    created: i64,
    user: i64,
    kernel: i64,
    name: UNICODE_STRING,
    priority: i32,
    pid: usize,
    parent: usize,
    handles: u32,
    session: u32,
    _key: usize,
    _virtual: [usize; 2],
    _faults: u32,
    _peak: usize,
    working_set: usize,
    _pools: [usize; 4],
    _pagefile: [usize; 2],
    private: usize,
    _operations: [i64; 3],
    read: i64,
    written: i64,
    _other: i64,
}

/// `SYSTEM_THREAD_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy)]
struct RawThread {
    _times: [i64; 3],
    _wait: u32,
    _start: usize,
    _id: [usize; 2],
    _priority: [i32; 2],
    _switches: u32,
    state: u32,
    reason: u32,
}

const _: () = assert!(size_of::<Raw>() == 256 && size_of::<RawThread>() == 80);

/// What stays the same for as long as a process lives.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// The file name.
    pub name: String,
    /// What the maker calls it, or the file name.
    pub title: String,
    pub path: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub pid: u32,
    pub parent: u32,
    pub created: i64,
    pub session: u32,
    pub facts: Arc<Facts>,
    /// Share of all processors, 0..1.
    pub cpu: f32,
    /// Memory that nobody else uses and that is in RAM.
    pub memory: u64,
    pub committed: u64,
    /// Bytes in a second that are read and written, from anywhere.
    pub io: f64,
    /// 0..1 of the busiest part of the graphics card.
    pub gpu: f32,
    pub threads: u32,
    pub handles: u32,
    pub priority: i32,
    pub suspended: bool,
    /// One of its windows does not answer.
    pub hung: bool,
    /// Its windows on the taskbar, with their titles.
    pub windows: Vec<(isize, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disk {
    pub name: String,
    /// 0..1 of the time.
    pub busy: f32,
    pub read: f64,
    pub written: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub processes: Vec<Process>,
    pub cpu: f32,
    pub cores: Vec<f32>,
    /// In MHz, as it runs now.
    pub speed: f32,
    pub memory_used: u64,
    pub memory_total: u64,
    pub committed: (u64, u64),
    pub cached: u64,
    pub disks: Vec<Disk>,
    /// Bytes in a second: received and sent.
    pub network: (f64, f64),
    pub gpu: f32,
    pub gpu_memory: u64,
    pub threads: u32,
    pub handles: u32,
    pub up: Duration,
}

enum Order {
    Every(Option<Duration>),
    Now,
    Stop,
}

pub struct Monitor {
    send: Sender<Order>,
    sample: Arc<Mutex<Arc<Sample>>>,
    thread: Option<JoinHandle<()>>,
}

impl Monitor {
    pub fn start(every: Duration, wake: Wake) -> Self {
        let (send, receive) = channel();
        let sample = Arc::new(Mutex::new(Arc::new(Sample::default())));
        let out = sample.clone();
        let thread = std::thread::Builder::new()
            .name("monet-processes".into())
            .spawn(move || {
                let mut sampler = Sampler::new();
                let mut every = Some(every);
                // Load is a difference, so the first sample is only good for names and memory.
                let mut next = Some(Duration::from_millis(300));
                loop {
                    let new = Arc::new(sampler.sample());
                    *out.lock().unwrap_or_else(PoisonError::into_inner) = new;
                    wake();
                    let wait = next.take().or(every).unwrap_or(Duration::MAX);
                    let began = Instant::now();
                    loop {
                        match receive.recv_timeout(wait.saturating_sub(began.elapsed())) {
                            Ok(Order::Every(new)) if new == every => {}
                            Ok(Order::Every(new)) => {
                                every = new;
                                next = every.map(|e| e.min(Duration::from_millis(300)));
                                if every.is_none() {
                                    // Nobody looks. Sleeps until told otherwise.
                                    match receive.recv() {
                                        Ok(Order::Every(new)) => every = new,
                                        Ok(Order::Now) => {}
                                        _ => return,
                                    }
                                }
                                break;
                            }
                            Ok(Order::Now) | Err(RecvTimeoutError::Timeout) => break,
                            Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
            })
            .ok();
        Self { send, sample, thread }
    }

    pub fn latest(&self) -> Arc<Sample> {
        self.sample.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// How often, or not at all.
    pub fn set_every(&self, every: Option<Duration>) {
        let _ = self.send.send(Order::Every(every));
    }

    pub fn look_now(&self) {
        let _ = self.send.send(Order::Now);
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        let _ = self.send.send(Order::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Before {
    created: i64,
    time: i64,
    io: i64,
    facts: Arc<Facts>,
}

struct Sampler {
    buffer: Vec<u64>,
    before: HashMap<u32, Before>,
    at: Instant,
    /// Idle and all time of each processor.
    cores: Vec<(i64, i64)>,
    network: Option<(u64, u64)>,
    counters: Option<Counters>,
    titles: HashMap<PathBuf, String>,
    base_speed: f32,
}

/// Fills a buffer with what the call returns, and makes it larger as needed. Returns the number of bytes.
fn query(class: i32, buffer: &mut Vec<u64>) -> Option<usize> {
    for _ in 0..8 {
        let mut need = 0;
        let size = (buffer.len() * 8) as u32;
        // SAFETY: the buffer has the size that is given and is aligned to eight bytes.
        let status = unsafe { NtQuerySystemInformation(SYSTEM_INFORMATION_CLASS(class), buffer.as_mut_ptr().cast(), size, &mut need) };
        if status == STATUS_INFO_LENGTH_MISMATCH {
            // Some more, because new ones can start in between.
            buffer.resize((need as usize + 64 * 1024) / 8, 0);
            continue;
        }
        return status.is_ok().then_some((need as usize).min(buffer.len() * 8));
    }
    None
}

impl Sampler {
    fn new() -> Self {
        Self {
            buffer: vec![0; 64 * 1024],
            before: HashMap::new(),
            at: Instant::now(),
            cores: vec![],
            network: None,
            counters: Counters::new(),
            titles: HashMap::new(),
            base_speed: base_speed(),
        }
    }

    fn sample(&mut self) -> Sample {
        let seconds = self.at.elapsed().as_secs_f64().max(0.001);
        self.at = Instant::now();
        let mut sample = Sample::default();
        self.processors(&mut sample);
        let counted = self.counters.as_mut().map(|c| c.read()).unwrap_or_default();
        self.processes(&mut sample, seconds, &counted.gpu);
        memory(&mut sample);
        sample.gpu = counted.gpu_all;
        sample.gpu_memory = counted.gpu_memory;
        sample.disks = counted.disks;
        sample.speed = self.base_speed * counted.speed.unwrap_or(1.0);
        if let Some(now) = network() {
            if let Some(before) = self.network {
                let rate = |a: u64, b: u64| a.saturating_sub(b) as f64 / seconds;
                sample.network = (rate(now.0, before.0), rate(now.1, before.1));
            }
            self.network = Some(now);
        }
        // SAFETY: plain call.
        sample.up = Duration::from_millis(unsafe { GetTickCount64() });
        sample
    }

    fn processors(&mut self, sample: &mut Sample) {
        /// `SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION`: idle, kernel with idle, user, and more.
        type Core = [i64; 6];
        const PROCESSORS: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(8);
        // This one refuses a buffer that does not hold a whole number of entries.
        let mut cores = vec![Core::default(); std::thread::available_parallelism().map_or(1, usize::from).max(64)];
        let mut need = 0;
        // SAFETY: the buffer has the size that is given.
        let status = unsafe { NtQuerySystemInformation(PROCESSORS, cores.as_mut_ptr().cast(), size_of_val(&cores[..]) as u32, &mut need) };
        if status.is_err() {
            return;
        }
        cores.truncate(need as usize / size_of::<Core>());
        let now: Vec<(i64, i64)> = cores.iter().map(|c| (c[0], c[1] + c[2])).collect();
        if self.cores.len() == now.len() {
            sample.cores = self.cores.iter().zip(&now).map(|(a, b)| busy(*a, *b)).collect();
            let sum = |all: &[(i64, i64)]| all.iter().fold((0, 0), |s, c| (s.0 + c.0, s.1 + c.1));
            sample.cpu = busy(sum(&self.cores), sum(&now));
        }
        self.cores = now;
    }

    fn processes(&mut self, sample: &mut Sample, seconds: f64, gpu: &HashMap<u32, f32>) {
        const PROCESSES: i32 = 5;
        let Some(size) = query(PROCESSES, &mut self.buffer) else { return };
        let mut windows = windows();
        let ticks = seconds * 1e7 * std::thread::available_parallelism().map_or(1, usize::from).max(self.cores.len()) as f64;
        let mut now = HashMap::with_capacity(self.before.len());
        let mut at = 0;
        while at + size_of::<Raw>() <= size {
            // SAFETY: inside of what the call has filled; the entries are aligned to eight bytes.
            let raw = unsafe { self.buffer.as_ptr().cast::<u8>().add(at).cast::<Raw>().read() };
            let first = at + size_of::<Raw>();
            let pid = raw.pid as u32;
            sample.threads += raw.threads;
            sample.handles += raw.handles;
            // Number 0 is the time in which nothing happens.
            if pid != 0 {
                let before = self.before.remove(&pid).filter(|b| b.created == raw.created);
                let (time, io) = (raw.user + raw.kernel, raw.read + raw.written);
                let (cpu, rate) = before
                    .as_ref()
                    .map_or((0.0, 0.0), |b| (((time - b.time) as f64 / ticks).clamp(0.0, 1.0) as f32, (io - b.io).max(0) as f64 / seconds));
                let facts = before.map_or_else(|| self.facts(pid, &raw), |b| b.facts);
                // SAFETY: the threads follow their process, and the call says how many there are.
                let threads = unsafe {
                    let count = (raw.threads as usize).min((size - first) / size_of::<RawThread>());
                    std::slice::from_raw_parts(self.buffer.as_ptr().cast::<u8>().add(first).cast::<RawThread>(), count)
                };
                sample.processes.push(Process {
                    pid,
                    parent: raw.parent as u32,
                    created: raw.created,
                    session: raw.session,
                    facts: facts.clone(),
                    cpu,
                    memory: raw.private_set.max(0) as u64,
                    committed: raw.private as u64,
                    io: rate,
                    gpu: gpu.get(&pid).copied().unwrap_or(0.0),
                    threads: raw.threads,
                    handles: raw.handles,
                    priority: raw.priority,
                    // Waiting, and for being resumed.
                    suspended: !threads.is_empty() && threads.iter().all(|t| t.state == 5 && t.reason == 5),
                    // SAFETY: plain query.
                    hung: windows.get(&pid).is_some_and(|w| w.iter().any(|w| unsafe { IsHungAppWindow(HWND(w.0 as _)) }.as_bool())),
                    windows: windows.remove(&pid).unwrap_or_default(),
                });
                now.insert(pid, Before { created: raw.created, time, io, facts });
            }
            if raw.next == 0 {
                break;
            }
            at += raw.next as usize;
        }
        self.before = now;
    }

    fn facts(&mut self, pid: u32, raw: &Raw) -> Arc<Facts> {
        let name = if raw.name.Buffer.is_null() {
            "System".to_owned()
        } else {
            // SAFETY: the name is in the buffer that was just filled; its length is in bytes.
            String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(raw.name.Buffer.0, usize::from(raw.name.Length) / 2) })
        };
        let path = process_info(pid).map(|i| i.0);
        let title = path.as_ref().and_then(|p| {
            let title = self.titles.entry(p.clone()).or_insert_with(|| description(p).unwrap_or_default());
            (!title.is_empty()).then(|| title.clone())
        });
        let title = title.unwrap_or_else(|| name.strip_suffix(".exe").unwrap_or(&name).to_owned());
        Arc::new(Facts { name, title, path })
    }
}

fn busy(a: (i64, i64), b: (i64, i64)) -> f32 {
    let all = b.1 - a.1;
    if all <= 0 { 0.0 } else { (1.0 - (b.0 - a.0) as f64 / all as f64).clamp(0.0, 1.0) as f32 }
}

fn memory(sample: &mut Sample) {
    let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: plain queries with live pointers.
    unsafe {
        if GlobalMemoryStatusEx(&mut m).is_ok() {
            sample.memory_total = m.ullTotalPhys;
            sample.memory_used = m.ullTotalPhys.saturating_sub(m.ullAvailPhys);
        }
        let mut p = windows::Win32::System::ProcessStatus::PERFORMANCE_INFORMATION::default();
        let size = size_of_val(&p) as u32;
        if windows::Win32::System::ProcessStatus::K32GetPerformanceInfo(&mut p, size).as_bool() {
            let page = p.PageSize as u64;
            sample.committed = (p.CommitTotal as u64 * page, p.CommitLimit as u64 * page);
            sample.cached = p.SystemCache as u64 * page;
        }
    }
}

/// Bytes received and sent by the network cards since the start of Windows.
fn network() -> Option<(u64, u64)> {
    let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    // SAFETY: the table is freed after its rows were read.
    unsafe {
        GetIfTable2(&mut table).ok().ok()?;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        // Only real cards, bit 0. Filters and tunnels count the same bytes again.
        let real = rows.iter().filter(|r| r.InterfaceAndOperStatusFlags._bitfield & 1 != 0);
        let sum = real.fold((0u64, 0u64), |s, r| (s.0 + r.InOctets, s.1 + r.OutOctets));
        FreeMibTable(table.cast());
        Some(sum)
    }
}

/// The speed that is printed on the processor, in MHz.
fn base_speed() -> f32 {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
    let (mut value, mut size) = (0u32, 4u32);
    let key = w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    // SAFETY: the value has the size that is given.
    let result = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("~MHz"), RRF_RT_REG_DWORD, None, Some((&raw mut value).cast()), Some(&mut size))
    };
    if result.is_ok() { value as f32 } else { 0.0 }
}

/// The name of the processor.
pub fn processor_name() -> String {
    use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let mut name = [0u16; 128];
    let mut size = size_of_val(&name) as u32;
    let key = w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0");
    // SAFETY: the buffer has the size that is given.
    let result = unsafe {
        let out = Some(name.as_mut_ptr().cast());
        RegGetValueW(HKEY_LOCAL_MACHINE, key, w!("ProcessorNameString"), RRF_RT_REG_SZ, None, out, Some(&mut size))
    };
    if result.is_err() {
        return String::new();
    }
    let end = name.iter().position(|c| *c == 0).unwrap_or(0);
    String::from_utf16_lossy(&name[..end]).trim().to_owned()
}

/// `FileDescription` of a program.
fn description(path: &Path) -> Option<String> {
    let name = HSTRING::from(path);
    // SAFETY: the buffer has the size that was asked for, and lives longer than the pointers into it.
    unsafe {
        let size = GetFileVersionInfoSizeW(&name, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&name, None, size, data.as_mut_ptr().cast()).ok()?;
        let (mut at, mut len) = (std::ptr::null_mut(), 0);
        let find = |key: PCWSTR, at: &mut *mut _, len: &mut u32| VerQueryValueW(data.as_ptr().cast(), key, at, len).as_bool() && *len > 0;
        if !find(w!(r"\VarFileInfo\Translation"), &mut at, &mut len) || len < 4 {
            return None;
        }
        let [language, page] = at.cast::<[u16; 2]>().read_unaligned();
        let key = HSTRING::from(format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription"));
        if !find(PCWSTR(key.as_ptr()), &mut at, &mut len) {
            return None;
        }
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(at.cast::<u16>(), len as usize));
        Some(text.trim_end_matches('\0').trim().to_owned()).filter(|t| !t.is_empty())
    }
}

/// The windows on the taskbar by process.
fn windows() -> HashMap<u32, Vec<(isize, String)>> {
    extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the map below, which outlives the enumeration.
        let list = unsafe { &mut *(list.0 as *mut HashMap<u32, Vec<(isize, String)>>) };
        if let Some(title) = task_title(window) {
            list.entry(process_of(window)).or_default().push((window.0 as isize, title));
        }
        BOOL(1)
    }
    let mut list = HashMap::new();
    // SAFETY: see `add`.
    let _ = unsafe { EnumWindows(Some(add), LPARAM(&raw mut list as isize)) };
    list
}

// ---- counters of Windows ---------------------------------------------------------------------

struct Counters {
    query: PDH_HQUERY,
    engines: PDH_HCOUNTER,
    gpu_memory: PDH_HCOUNTER,
    idle: PDH_HCOUNTER,
    read: PDH_HCOUNTER,
    written: PDH_HCOUNTER,
    speed: PDH_HCOUNTER,
    buffer: Vec<u64>,
}

#[derive(Default)]
struct Counted {
    gpu: HashMap<u32, f32>,
    gpu_all: f32,
    gpu_memory: u64,
    disks: Vec<Disk>,
    speed: Option<f32>,
}

impl Counters {
    fn new() -> Option<Self> {
        // SAFETY: the query is closed in `Drop`. A counter that this computer does not have stays empty and reads as nothing.
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            let add = |path: PCWSTR| {
                let mut counter = PDH_HCOUNTER::default();
                PdhAddEnglishCounterW(query, path, 0, &mut counter);
                counter
            };
            let new = Self {
                query,
                engines: add(w!(r"\GPU Engine(*)\Utilization Percentage")),
                gpu_memory: add(w!(r"\GPU Adapter Memory(*)\Dedicated Usage")),
                idle: add(w!(r"\PhysicalDisk(*)\% Idle Time")),
                read: add(w!(r"\PhysicalDisk(*)\Disk Read Bytes/sec")),
                written: add(w!(r"\PhysicalDisk(*)\Disk Write Bytes/sec")),
                speed: add(w!(r"\Processor Information(_Total)\% Processor Performance")),
                buffer: vec![],
            };
            PdhCollectQueryData(query);
            Some(new)
        }
    }

    /// Calls `each` with the name and the value of every instance.
    fn each(&mut self, counter: PDH_HCOUNTER, mut each: impl FnMut(&str, f64)) {
        if counter.is_invalid() {
            return;
        }
        // SAFETY: the buffer is as large as the first call asks for. Names point into it.
        unsafe {
            let (mut size, mut count) = (0, 0);
            let format = PDH_FMT_DOUBLE;
            PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, None);
            self.buffer.resize((size as usize).div_ceil(8), 0);
            let items = self.buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if size == 0 || PdhGetFormattedCounterArrayW(counter, format, &mut size, &mut count, Some(items)) != 0 {
                return;
            }
            for item in std::slice::from_raw_parts(items, count as usize) {
                // 0 and 1: valid.
                if item.FmtValue.CStatus <= 1
                    && let Ok(name) = item.szName.to_string()
                {
                    each(&name, item.FmtValue.Anonymous.doubleValue);
                }
            }
        }
    }

    fn read(&mut self) -> Counted {
        // SAFETY: an open query.
        unsafe { PdhCollectQueryData(self.query) };
        let mut out = Counted::default();
        // A process uses several parts of the card, and what counts is the busiest one.
        let (mut by_process, mut by_part) = (HashMap::<(u32, String), f64>::new(), HashMap::<String, f64>::new());
        self.each(self.engines, |name, value| {
            if value > 0.0
                && let Some((pid, part)) = engine(name)
            {
                *by_process.entry((pid, part.to_owned())).or_default() += value;
                *by_part.entry(part.to_owned()).or_default() += value;
            }
        });
        for ((pid, _), value) in by_process {
            let most = out.gpu.entry(pid).or_default();
            *most = most.max((value / 100.0).min(1.0) as f32);
        }
        out.gpu_all = (by_part.into_values().fold(0.0, f64::max) / 100.0).min(1.0) as f32;
        let mut memory = 0.0;
        self.each(self.gpu_memory, |_, value| memory += value);
        out.gpu_memory = memory as u64;
        let mut disks: Vec<Disk> = vec![];
        self.each(self.idle, |name, idle| {
            if name != "_Total" {
                disks.push(Disk { name: name.into(), busy: (1.0 - idle / 100.0).clamp(0.0, 1.0) as f32, ..Default::default() });
            }
        });
        self.each(self.read, |name, v| disks.iter_mut().filter(|d| d.name == name).for_each(|d| d.read = v));
        self.each(self.written, |name, v| disks.iter_mut().filter(|d| d.name == name).for_each(|d| d.written = v));
        disks.sort_by(|a, b| a.name.cmp(&b.name));
        out.disks = disks;
        self.each(self.speed, |_, value| out.speed = Some(value as f32 / 100.0));
        out
    }
}

impl Drop for Counters {
    fn drop(&mut self) {
        // SAFETY: opened once, closed once.
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// `pid_1234_luid_0x0_0xC3F1_phys_0_eng_0_engtype_3D`: the process and the part of the card.
fn engine(name: &str) -> Option<(u32, &str)> {
    let rest = name.strip_prefix("pid_")?;
    let (pid, part) = rest.split_once('_')?;
    Some((pid.parse().ok()?, part))
}

// ---- actions -----------------------------------------------------------------------------------

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened once, closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Opens a process only if it is still the one that was shown. Windows gives numbers of ended ones to new ones.
fn open(pid: u32, created: i64, access: PROCESS_ACCESS_RIGHTS) -> Result<Handle, String> {
    use windows::Win32::Foundation::FILETIME;
    // SAFETY: the handle is closed by `Handle`; plain queries with live pointers.
    unsafe {
        let process = OpenProcess(access | PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map(Handle).map_err(|e| tell(&e))?;
        let mut t = [FILETIME::default(); 4];
        let [a, b, c, d] = &mut t;
        GetProcessTimes(process.0, a, b, c, d).map_err(|e| tell(&e))?;
        let began = (i64::from(t[0].dwHighDateTime) << 32) | i64::from(t[0].dwLowDateTime);
        if began == created { Ok(process) } else { Err("It has ended already".into()) }
    }
}

fn tell(error: &windows::core::Error) -> String {
    use windows::Win32::Foundation::{E_ACCESSDENIED, E_INVALIDARG};
    match error.code() {
        E_ACCESSDENIED => "Windows does not allow it. It belongs to the system or runs as administrator".into(),
        E_INVALIDARG => "It has ended already".into(),
        _ => error.message().trim().to_owned(),
    }
}

/// Ending one of these ends Windows or the session of the user.
pub fn is_vital(process: &Process) -> bool {
    const VITAL: [&str; 11] = [
        "system",
        "registry",
        "memory compression",
        "secure system",
        "smss.exe",
        "csrss.exe",
        "wininit.exe",
        "winlogon.exe",
        "services.exe",
        "lsass.exe",
        "dwm.exe",
    ];
    if VITAL.contains(&&*process.facts.name.to_lowercase()) {
        return true;
    }
    let Ok(handle) = open(process.pid, process.created, PROCESS_QUERY_LIMITED_INFORMATION) else { return false };
    let mut critical = BOOL(0);
    // SAFETY: plain query with a live pointer.
    unsafe { IsProcessCritical(handle.0, &mut critical) }.is_ok() && critical.as_bool()
}

/// Asks its windows to close, as their button does.
pub fn close_windows(process: &Process) {
    for (window, _) in &process.windows {
        // SAFETY: posting to a window that is gone fails harmlessly.
        let _ = unsafe { PostMessageW(Some(HWND(*window as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// Ends it at once. What it has not saved is lost.
pub fn end(process: &Process) -> Result<(), String> {
    if is_vital(process) {
        return Err(format!("{} is a part of Windows. Without it the computer would stop", process.facts.title));
    }
    let handle = open(process.pid, process.created, PROCESS_TERMINATE)?;
    // SAFETY: plain call.
    unsafe { TerminateProcess(handle.0, 1) }.map_err(|e| tell(&e))
}

/// A process and everything that it has started, the last ones first.
pub fn tree<'a>(all: &'a [Process], root: &Process) -> Vec<&'a Process> {
    let mut found: Vec<&Process> = all.iter().filter(|p| p.pid == root.pid && p.created == root.created).collect();
    let mut seen: HashSet<u32> = found.iter().map(|p| p.pid).collect();
    let mut i = 0;
    while let Some(parent) = found.get(i).copied() {
        // An older one cannot be a child: its parent has ended, and the number is that of another process now.
        let children = all.iter().filter(|p| p.parent == parent.pid && p.created >= parent.created);
        for child in children {
            if seen.insert(child.pid) {
                found.push(child);
            }
        }
        i += 1;
    }
    found.reverse();
    found
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Priority {
    High,
    AboveNormal,
    Normal,
    BelowNormal,
    Low,
}

impl Priority {
    /// From the number in [`Process::priority`].
    pub fn of(base: i32) -> Self {
        match base {
            11.. => Self::High,
            9..=10 => Self::AboveNormal,
            7..=8 => Self::Normal,
            5..=6 => Self::BelowNormal,
            _ => Self::Low,
        }
    }
}

pub fn set_priority(process: &Process, priority: Priority) -> Result<(), String> {
    let class = match priority {
        Priority::High => HIGH_PRIORITY_CLASS,
        Priority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
        Priority::Normal => NORMAL_PRIORITY_CLASS,
        Priority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
        Priority::Low => IDLE_PRIORITY_CLASS,
    };
    let handle = open(process.pid, process.created, PROCESS_SET_INFORMATION)?;
    // SAFETY: plain call.
    unsafe { SetPriorityClass(handle.0, class) }.map_err(|e| tell(&e))
}

/// Efficiency mode: low priority, on the slow and thrifty processors.
pub fn set_efficient(process: &Process, on: bool) -> Result<(), String> {
    let handle = open(process.pid, process.created, PROCESS_SET_INFORMATION)?;
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 },
    };
    // SAFETY: the structure has the size that is given.
    unsafe {
        SetProcessInformation(handle.0, ProcessPowerThrottling, (&raw const state).cast(), size_of_val(&state) as u32)
            .map_err(|e| tell(&e))?;
        SetPriorityClass(handle.0, if on { IDLE_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS }).map_err(|e| tell(&e))
    }
}

pub fn is_efficient(process: &Process) -> bool {
    let Ok(handle) = open(process.pid, process.created, PROCESS_QUERY_LIMITED_INFORMATION) else { return false };
    let mut state = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ..Default::default() };
    // SAFETY: the structure has the size that is given.
    let result = unsafe { GetProcessInformation(handle.0, ProcessPowerThrottling, (&raw mut state).cast(), size_of_val(&state) as u32) };
    result.is_ok() && state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_graphics_engines() {
        let name = "pid_12_luid_0x0_0xC3_phys_0_eng_3_engtype_VideoDecode";
        assert_eq!(engine(name), Some((12, "luid_0x0_0xC3_phys_0_eng_3_engtype_VideoDecode")));
        assert_eq!(engine("luid_0x0"), None);
    }

    #[test]
    fn this_process_is_seen_and_a_child_can_be_ended() {
        use std::process::{Command, Stdio};
        let mut child = Command::new("cmd.exe").args(["/c", "pause"]).stdin(Stdio::piped()).stdout(Stdio::null()).spawn().unwrap();
        let mut sampler = Sampler::new();
        sampler.sample();
        // Work, so that there is a load to see.
        let began = Instant::now();
        while began.elapsed() < Duration::from_millis(200) {
            std::hint::black_box(began.elapsed());
        }
        let sample = sampler.sample();
        let me = sample.processes.iter().find(|p| p.pid == std::process::id()).unwrap();
        assert!(me.cpu > 0.001 && me.cpu <= 1.0 && me.memory > 100_000 && me.facts.path.is_some(), "{me:?}");
        assert!(sample.cpu > 0.0 && !sample.cores.is_empty(), "{} {:?}", sample.cpu, sample.cores);
        assert!(sample.memory_used > 0 && sample.memory_used < sample.memory_total);
        let other = sample.processes.iter().find(|p| p.pid == child.id()).unwrap();
        assert!(!other.suspended && other.parent == me.pid);
        let below: Vec<u32> = tree(&sample.processes, me).iter().map(|p| p.pid).collect();
        assert!(below.contains(&other.pid) && below.last() == Some(&me.pid));
        // Another process with the same number is left alone.
        assert!(end(&Process { created: other.created - 1, ..other.clone() }).is_err());
        set_priority(other, Priority::BelowNormal).unwrap();
        set_efficient(other, true).unwrap();
        assert!(is_efficient(other) && !is_efficient(me));
        end(other).unwrap();
        assert_eq!(child.wait().unwrap().code(), Some(1));
        let vital = sample.processes.iter().find(|p| p.facts.name.eq_ignore_ascii_case("csrss.exe")).unwrap();
        assert!(is_vital(vital) && !is_vital(me));
    }
}
