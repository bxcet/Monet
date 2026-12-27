//! The top-level windows a taskbar shows, tracked from shell hook and WinEvent notifications.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWM_CLOAKED_APP, DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_MOUSE, SendInput};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

use crate::Wake;
use crate::apps::{App, Com, find_app, take_string};

#[derive(Clone, Debug, PartialEq)]
pub struct OpenWindow {
    pub hwnd: isize,
    pub title: String,
    /// AUMID of the window or its process, else the lower-cased exe path.
    pub app_id: String,
    pub exe: PathBuf,
    pub minimized: bool,
    pub attention: bool,
    pub monitor: isize,
    /// It covers a part of the strip at the lower edge of its display, see [`set_strip`].
    pub is_low: bool,
}

static STRIP: AtomicI32 = AtomicI32::new(0);

/// How high the strip is that a taskbar takes which hides from windows, in pixels. 0 when nobody asks.
pub fn set_strip(height: i32) {
    STRIP.store(height, Relaxed);
}

fn is_low(window: HWND, monitor: HMONITOR) -> bool {
    let strip = STRIP.load(Relaxed);
    if strip == 0 {
        return false;
    }
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    let mut r = RECT::default();
    // SAFETY: queries with correctly sized out-structures. Cloaked windows are on another virtual desktop.
    unsafe {
        GetMonitorInfoW(monitor, &mut info).as_bool()
            && GetWindowRect(window, &mut r).is_ok()
            && !IsIconic(window).as_bool()
            && cloak_flags(window) == 0
            && r.bottom > info.rcMonitor.bottom - strip
            && r.top < info.rcMonitor.bottom
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowList {
    /// In the order the windows first appeared.
    pub windows: Vec<OpenWindow>,
    /// The same windows, the one used last first.
    pub recent: Vec<isize>,
    pub foreground: Option<isize>,
    /// Monitor fully covered by the foreground window, unless that is the desktop or the shell.
    pub fullscreen_monitor: Option<isize>,
}

pub fn resolve_app_id(window: &OpenWindow, installed: &[App]) -> Option<String> {
    find_app(installed, Some(&window.app_id), Some(&window.exe)).map(|a| a.id.clone())
}

fn handle(hwnd: isize) -> HWND {
    HWND(hwnd as *mut _)
}

fn class_name(window: HWND) -> String {
    let mut buffer = [0u16; 256];
    let len = unsafe { GetClassNameW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

/// Reads the title without messaging the window, so a hung one cannot block.
fn title_of(window: HWND) -> String {
    let mut buffer = [0u16; 512];
    let len = unsafe { InternalGetWindowText(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..len.max(0) as usize])
}

pub(crate) fn is_frame_host(window: HWND) -> bool {
    class_name(window) == "ApplicationFrameWindow"
}

pub(crate) fn window_aumid(window: HWND) -> Option<String> {
    let _com = Com::init();
    // SAFETY: plain COM calls; the store and the value are released when dropped.
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(window).ok()?;
        let value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        take_string(PropVariantToStringAlloc(&value))
    }
}

pub(crate) fn process_of(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

/// Exe path and, for packaged processes, AUMID.
pub(crate) fn process_info(pid: u32) -> Option<(PathBuf, Option<String>)> {
    // SAFETY: the handle is closed before returning; lengths match the buffers.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buffer = [0u16; 1024];
        let mut len = buffer.len() as u32;
        let path = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buffer.as_mut_ptr()), &mut len)
            .ok()
            .map(|()| PathBuf::from(String::from_utf16_lossy(&buffer[..len as usize])));
        let mut len = buffer.len() as u32;
        let aumid = GetApplicationUserModelId(process, &mut len, Some(PWSTR(buffer.as_mut_ptr())))
            .is_ok()
            .then(|| String::from_utf16_lossy(&buffer[..(len as usize).saturating_sub(1)]));
        let _ = CloseHandle(process);
        Some((path?, aumid))
    }
}

/// The app's own window of a UWP frame: a child of it, except while minimised, when it is a
/// top-level window with the same title.
fn core_window(frame: HWND) -> Option<HWND> {
    let class = w!("Windows.UI.Core.CoreWindow");
    // SAFETY: the title outlives the call that borrows it.
    unsafe {
        FindWindowExW(Some(frame), None, class, PCWSTR::null()).ok().or_else(|| {
            let title = HSTRING::from(title_of(frame));
            IsIconic(frame).as_bool().then(|| FindWindowExW(None, None, class, &title).ok()).flatten()
        })
    }
}

pub(crate) fn window_exe(window: HWND) -> Option<PathBuf> {
    let owner = if is_frame_host(window) { core_window(window).unwrap_or(window) } else { window };
    Some(process_info(process_of(owner))?.0)
}

fn cloak_flags(window: HWND) -> u32 {
    let mut cloaked = 0u32;
    // SAFETY: the out-pointer matches the size given.
    let result = unsafe { DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4) };
    if result.is_ok() { cloaked } else { 0 }
}

const NOT_TASKS: [&str; 9] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Windows.Internal.Shell.TabProxyWindow",
    "ForegroundStaging",
    "ApplicationManager_DesktopShellWindow",
    "XamlExplorerHostIslandWindow_WASDK",
    "#32768",
];

/// The taskbar's rules. Returns the title of a window that belongs on it.
pub(crate) fn task_title(window: HWND) -> Option<String> {
    // SAFETY: queries on a window handle; a destroyed window makes them return nothing.
    unsafe {
        if !IsWindowVisible(window).as_bool() || !GetPropW(window, w!("ITaskList_Deleted")).is_invalid() {
            return None;
        }
        let ex = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        if ex & WS_EX_APPWINDOW.0 == 0
            && (GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_CHILD.0 != 0
                || ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0
                || GetWindow(window, GW_OWNER).is_ok_and(|o| !o.is_invalid())
                || process_of(window) == std::process::id())
        {
            return None;
        }
        let class = class_name(window);
        if NOT_TASKS.contains(&class.as_str()) {
            return None;
        }
        // Any cloak other than the app's own (other virtual desktop, shell) hides the window. An
        // app-cloaked window only counts if it is a real UWP frame.
        let cloak = cloak_flags(window);
        let frame = class == "ApplicationFrameWindow";
        if cloak & !DWM_CLOAKED_APP != 0 || (cloak != 0 && !frame) {
            return None;
        }
        if frame && core_window(window).is_none() && (cloak != 0 || !IsIconic(window).as_bool()) {
            return None;
        }
        Some(title_of(window)).filter(|t| !t.is_empty())
    }
}

fn fullscreen_monitor(window: HWND) -> Option<isize> {
    // SAFETY: queries with correctly sized out-structures.
    unsafe {
        if window == GetShellWindow() || !IsWindowVisible(window).as_bool() || IsIconic(window).as_bool() {
            return None;
        }
        if NOT_TASKS.contains(&class_name(window).as_str()) {
            return None;
        }
        let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32;
        // A maximised window covers the whole monitor when the taskbar auto-hides.
        if (IsZoomed(window).as_bool() && style & WS_CAPTION.0 == WS_CAPTION.0)
            || (process_of(window) == std::process::id() && ex & WS_EX_APPWINDOW.0 == 0)
        {
            return None;
        }
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let mut rect = RECT::default();
        if !GetMonitorInfoW(monitor, &mut info).as_bool() || GetWindowRect(window, &mut rect).is_err() {
            return None;
        }
        let m = info.rcMonitor;
        (rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom).then_some(monitor.0 as isize)
    }
}

#[derive(Default)]
struct State {
    order: Vec<isize>,
    recent: Vec<isize>,
    /// Keyed by window and process id; survives a UWP app detaching its window when minimised.
    processes: HashMap<(isize, u32), (PathBuf, Option<String>)>,
    attention: HashSet<isize>,
}

impl State {
    fn snapshot(&mut self) -> WindowList {
        unsafe extern "system" fn collect(window: HWND, out: LPARAM) -> BOOL {
            // SAFETY: `out` is the vector below, alive for the whole enumeration.
            (*(out.0 as *mut Vec<isize>)).push(window.0 as isize);
            true.into()
        }
        let mut all: Vec<isize> = Vec::new();
        // SAFETY: the callback runs only during this call.
        let _ = unsafe { EnumWindows(Some(collect), LPARAM((&raw mut all) as isize)) };
        let titles: HashMap<isize, String> = all.iter().filter_map(|&h| Some((h, task_title(handle(h))?))).collect();

        self.order.retain(|h| titles.contains_key(h));
        // EnumWindows lists the top window first; the oldest is more likely at the bottom.
        for h in all.iter().rev() {
            if titles.contains_key(h) && !self.order.contains(h) {
                self.order.push(*h);
            }
        }
        self.recent.retain(|h| titles.contains_key(h));
        // Windows that were open before are in the order in which they lie on top of each other.
        for h in &all {
            if titles.contains_key(h) && !self.recent.contains(h) {
                self.recent.push(*h);
            }
        }
        self.attention.retain(|h| titles.contains_key(h));
        self.processes.retain(|k, _| titles.contains_key(&k.0));

        // SAFETY: handle queries only.
        let front = unsafe { GetForegroundWindow() };
        let root = unsafe { GetAncestor(front, GA_ROOTOWNER) }.0 as isize;
        let foreground = [front.0 as isize, root].into_iter().find(|h| titles.contains_key(h));
        if let Some(h) = foreground {
            self.attention.remove(&h);
            self.recent.retain(|r| *r != h);
            self.recent.insert(0, h);
        }

        let order = std::mem::take(&mut self.order);
        let mut windows: Vec<OpenWindow> = order.iter().map(|&h| self.describe(h, titles[&h].clone())).collect();
        self.order = order;
        // The search overlay is part of the shell, not a task.
        windows.retain(|w| !w.exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case("SearchHost.exe")));
        let foreground = foreground.filter(|h| windows.iter().any(|w| w.hwnd == *h));
        let recent = self.recent.iter().copied().filter(|h| windows.iter().any(|w| w.hwnd == *h)).collect();
        WindowList { windows, recent, foreground, fullscreen_monitor: fullscreen_monitor(front) }
    }

    fn describe(&mut self, hwnd: isize, title: String) -> OpenWindow {
        let window = handle(hwnd);
        let owner = if is_frame_host(window) { core_window(window) } else { Some(window) };
        let (exe, process_aumid) = match owner.map(process_of) {
            Some(pid) => self.processes.entry((hwnd, pid)).or_insert_with(|| process_info(pid).unwrap_or_default()).clone(),
            None => self.processes.iter().find(|(k, _)| k.0 == hwnd).map(|(_, v)| v.clone()).unwrap_or_default(),
        };
        let app_id = window_aumid(window).or(process_aumid).unwrap_or_else(|| exe.to_string_lossy().to_lowercase());
        // SAFETY: handle queries only.
        unsafe {
            let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
            OpenWindow {
                hwnd,
                title,
                app_id,
                exe,
                minimized: IsIconic(window).as_bool(),
                attention: self.attention.contains(&hwnd),
                monitor: monitor.0 as isize,
                is_low: is_low(window, monitor),
            }
        }
    }
}

// Not exported by the windows crate: HSHELL_REDRAW and HSHELL_WINDOWACTIVATED with HSHELL_HIGHBIT.
const HSHELL_FLASH: u32 = 0x8006;
const HSHELL_RUDEAPPACTIVATED: u32 = 0x8004;

const REFRESH_TIMER: usize = 1;
const COALESCE_MS: u32 = 30;

struct Context {
    window: HWND,
    shell_message: u32,
    pending: bool,
    attention: Vec<(isize, bool)>,
}

thread_local! {
    // WinEvent callbacks and window procedures carry no user data; all of them run on the tracker thread.
    static CONTEXT: RefCell<Option<Context>> = const { RefCell::new(None) };
}

/// Refreshes `COALESCE_MS` after the first event of a burst; later events do not postpone it.
fn schedule(context: &mut Context) {
    if !context.pending {
        context.pending = unsafe { SetTimer(Some(context.window), REFRESH_TIMER, COALESCE_MS, None) } != 0;
    }
}

fn with_context(f: impl FnOnce(&mut Context)) {
    CONTEXT.with(|c| {
        if let Ok(mut c) = c.try_borrow_mut()
            && let Some(c) = c.as_mut()
        {
            f(c);
        }
    });
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, child: i32, _: u32, _: u32) {
    // Child controls and cursors report events too; only whole windows matter, and top-level ones
    // except when a UWP app's window is moved into or out of its frame.
    if object != OBJID_WINDOW.0
        || child != 0
        || window.is_invalid()
        || (event != EVENT_OBJECT_PARENTCHANGE && event != EVENT_OBJECT_DESTROY && GetAncestor(window, GA_ROOT) != window)
    {
        return;
    }
    with_context(schedule);
}

unsafe extern "system" fn window_proc(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    with_context(|c| {
        if message != c.shell_message {
            return;
        }
        let code = wparam.0 as u32;
        if code == HSHELL_FLASH {
            c.attention.push((lparam.0, true));
        } else if code == HSHELL_WINDOWACTIVATED || code == HSHELL_RUDEAPPACTIVATED {
            c.attention.push((lparam.0, false));
        }
        schedule(c);
    });
    DefWindowProcW(window, message, wparam, lparam)
}

const EVENTS: [u32; 10] = [
    EVENT_SYSTEM_FOREGROUND,
    EVENT_SYSTEM_MINIMIZESTART,
    EVENT_SYSTEM_MINIMIZEEND,
    EVENT_OBJECT_DESTROY,
    EVENT_OBJECT_SHOW,
    EVENT_OBJECT_HIDE,
    EVENT_OBJECT_NAMECHANGE,
    EVENT_OBJECT_PARENTCHANGE,
    EVENT_OBJECT_CLOAKED,
    EVENT_OBJECT_UNCLOAKED,
];

fn hook(event: u32, pid: u32) -> HWINEVENTHOOK {
    unsafe { SetWinEventHook(event, event, None, Some(on_event), pid, 0, WINEVENT_OUTOFCONTEXT) }
}

/// Watches location changes of the foreground process only: system-wide they fire on every mouse move.
fn follow_foreground(current: &mut (u32, HWINEVENTHOOK)) {
    let pid = process_of(unsafe { GetForegroundWindow() });
    if pid == current.0 {
        return;
    }
    if !current.1.is_invalid() {
        let _ = unsafe { UnhookWinEvent(current.1) };
    }
    let new = if pid == 0 { Default::default() } else { hook(EVENT_OBJECT_LOCATIONCHANGE, pid) };
    *current = (pid, new);
}

fn run(shared: &Mutex<Arc<WindowList>>, wake: Wake, started: mpsc::Sender<u32>) {
    let _com = Com::init();
    // SAFETY: the window and hooks are created, used and destroyed on this thread.
    unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(window_proc), lpszClassName: w!("MonetWindowTracker"), ..Default::default() };
        // Fails harmlessly if a previous tracker registered it.
        RegisterClassW(&class);
        // A hidden top-level window: message-only windows get no shell hook messages.
        let Ok(window) = CreateWindowExW(WS_EX_TOOLWINDOW, class.lpszClassName, None, WS_POPUP, 0, 0, 0, 0, None, None, None, None) else {
            return;
        };
        let shell_message = RegisterWindowMessageW(w!("SHELLHOOK"));
        CONTEXT.set(Some(Context { window, shell_message, pending: false, attention: Vec::new() }));
        let _ = RegisterShellHookWindow(window);
        let hooks = EVENTS.map(|event| hook(event, 0));
        let mut location = (0, HWINEVENTHOOK::default());
        follow_foreground(&mut location);

        let mut state = State::default();
        let publish = |state: &mut State| {
            let next = state.snapshot();
            let mut current = shared.lock().unwrap_or_else(PoisonError::into_inner);
            if **current != next {
                *current = Arc::new(next);
                drop(current);
                wake();
            }
        };
        publish(&mut state);
        let _ = started.send(windows::Win32::System::Threading::GetCurrentThreadId());

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            if message.message == WM_TIMER && message.hwnd == window {
                let _ = KillTimer(Some(window), REFRESH_TIMER);
                let changes = CONTEXT.with_borrow_mut(|c| {
                    c.as_mut().map(|c| {
                        c.pending = false;
                        std::mem::take(&mut c.attention)
                    })
                });
                for (h, on) in changes.unwrap_or_default() {
                    if on {
                        state.attention.insert(h);
                    } else {
                        state.attention.remove(&h);
                    }
                }
                follow_foreground(&mut location);
                publish(&mut state);
            } else {
                DispatchMessageW(&message);
            }
        }

        for h in hooks.into_iter().chain([location.1]) {
            if !h.is_invalid() {
                let _ = UnhookWinEvent(h);
            }
        }
        let _ = DeregisterShellHookWindow(window);
        let _ = DestroyWindow(window);
        CONTEXT.set(None);
    }
}

pub struct WindowTracker {
    shared: Arc<Mutex<Arc<WindowList>>>,
    thread_id: Option<u32>,
    thread: Option<JoinHandle<()>>,
}

impl WindowTracker {
    /// Returns once the first snapshot is in place.
    pub fn start(wake: Wake) -> Self {
        let shared = Arc::new(Mutex::new(Arc::new(WindowList::default())));
        let (started, id) = mpsc::channel();
        let worker = shared.clone();
        let thread = std::thread::Builder::new().name("monet-windows".into()).spawn(move || run(&worker, wake, started)).ok();
        WindowTracker { shared, thread_id: id.recv().ok(), thread }
    }

    pub fn snapshot(&self) -> Arc<WindowList> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for WindowTracker {
    fn drop(&mut self) {
        // No id means the thread already gave up and can be joined as it is.
        if let Some(id) = self.thread_id
            && unsafe { PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_err()
        {
            return;
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Restores the window if minimised and brings it to the front.
pub fn activate(hwnd: isize) {
    let window = handle(hwnd);
    // SAFETY: all calls tolerate a stale handle; the Async variant cannot block on a hung window.
    unsafe {
        // Windows gives the focus away only for the process with the last input event. That is not Monet when a key was
        // pressed in another program, so it sends itself an event that does nothing.
        let nothing = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
        SendInput(&[nothing], size_of::<INPUT>() as i32);
        if IsIconic(window).as_bool() {
            let _ = ShowWindowAsync(window, SW_RESTORE);
        }
        // A modal dialog, not its disabled owner, is what should come forward.
        let popup = GetLastActivePopup(window);
        let target = if IsWindowVisible(popup).as_bool() { popup } else { window };
        if !SetForegroundWindow(target).as_bool() {
            SwitchToThisWindow(target, true);
        }
    }
}

fn system_command(hwnd: isize, command: u32) {
    // SAFETY: posted, so a hung window cannot block us. Ignored for elevated windows (UIPI).
    let _ = unsafe { PostMessageW(Some(handle(hwnd)), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0)) };
}

pub fn minimize(hwnd: isize) {
    system_command(hwnd, SC_MINIMIZE);
}

pub fn close(hwnd: isize) {
    system_command(hwnd, SC_CLOSE);
}
/// Whether a program with this file name runs, with or without a window.
pub fn is_running(name: &str) -> bool {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS},
    };
    // SAFETY: the handle is closed at the end, and the structure has its size.
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut one).is_ok();
        let mut found = false;
        while more && !found {
            let end = one.szExeFile.iter().position(|c| *c == 0).unwrap_or(one.szExeFile.len());
            found = String::from_utf16_lossy(&one.szExeFile[..end]).eq_ignore_ascii_case(name);
            more = Process32NextW(all, &mut one).is_ok();
        }
        let _ = CloseHandle(all);
        found
    }
}
