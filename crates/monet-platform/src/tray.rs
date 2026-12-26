//! Tray icons, without touching another process.
//!
//! `Shell_NotifyIcon` sends each call as a `WM_COPYDATA` message to the first window of class
//! `Shell_TrayWnd`. This module owns an invisible window of that class and keeps it in front of
//! Explorer's. It notes what the message says and passes it on, so Explorer's own tray stays
//! complete and takes over as soon as the window is gone, also after a crash of this process.
//!
//! All other messages to "the taskbar" (app bars, taskbar progress, commands) are passed on as well.
//! The message layout is `NOTIFYICONDATAW` with 32-bit handles after two header fields. The header is
//! not documented, so everything is bounds-checked and an unknown layout is only passed on.

use std::{
    cell::Cell,
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    thread::JoinHandle,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WAIT_FAILED, WPARAM},
        System::{
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
            Threading::{GetCurrentProcessId, GetCurrentThreadId, INFINITE, OpenProcess, PROCESS_SYNCHRONIZE},
        },
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::{BOOL, Owned, PCWSTR, w},
};

use crate::{
    Image, Wake,
    icons::icon_pixels,
    windows_list::{process_info, process_of},
};

#[derive(Clone, Debug)]
pub struct TrayIcon {
    pub id: u64,
    /// File name of the program, in lower case. The same after a restart, unlike `id`.
    pub app: String,
    pub tooltip: String,
    pub image: Option<Arc<Image>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayClick {
    Left,
    /// The second press of a double click. The first one was a `Left`.
    Double,
    Right,
    Middle,
}

const HEADER_MAGIC: u32 = 0x3475_3423;
/// More than any desktop has. A program that floods the tray must not fill the memory.
const MAX_ICONS: usize = 200;

/// One `Shell_NotifyIcon` call. `None` means that the call leaves the field as it is.
#[derive(Debug, Default, PartialEq)]
struct Call {
    message: Notify,
    window: u32,
    uid: u32,
    guid: Option<[u8; 16]>,
    callback: Option<u32>,
    icon: Option<u32>,
    tooltip: Option<String>,
    hidden: Option<bool>,
    version: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Notify {
    Add,
    Modify,
    Delete,
    SetVersion,
    #[default]
    Other,
}

fn u32_at(data: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(offset..offset + 4)?.try_into().ok()?))
}

fn guid_at(data: &[u8], offset: usize) -> Option<[u8; 16]> {
    data.get(offset..offset + 16)?.try_into().ok()
}

fn parse(data: &[u8]) -> Option<Call> {
    let at = |offset| u32_at(data, offset);
    if at(0)? != HEADER_MAGIC {
        return None;
    }
    let flags = at(20)?;
    let has = |flag: u32| flags & flag != 0;
    let text = || {
        let units = data.get(32..288)?.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b));
        Some(char::decode_utf16(units.take_while(|u| *u != 0)).map(|c| c.unwrap_or('\u{fffd}')).collect())
    };
    Some(Call {
        message: match at(4)? {
            0 => Notify::Add,
            1 => Notify::Modify,
            2 => Notify::Delete,
            4 => Notify::SetVersion,
            _ => Notify::Other,
        },
        window: at(12)?,
        uid: at(16)?,
        callback: has(0x01).then(|| at(24)).flatten(),
        icon: has(0x02).then(|| at(28)).flatten(),
        tooltip: has(0x04).then(text).flatten(),
        // The state counts only where its mask is set; bit 0 is "hidden".
        hidden: if has(0x08) && at(292)? & 1 != 0 { at(288).map(|s| s & 1 != 0) } else { None },
        version: at(808).unwrap_or(0),
        guid: has(0x20).then(|| guid_at(data, 944)).flatten(),
    })
}

#[derive(Debug)]
struct Entry {
    id: u64,
    window: u32,
    uid: u32,
    guid: Option<[u8; 16]>,
    pid: u32,
    app: String,
    callback: u32,
    version: u32,
    hidden: bool,
    tooltip: String,
    image: Option<Arc<Image>>,
}

#[derive(Default)]
struct State {
    entries: Vec<Entry>,
    next_id: u64,
    /// Where the icons are on the screen, for programs that ask.
    places: Vec<(u64, RECT)>,
    button: RECT,
}

impl State {
    fn find(&mut self, window: u32, uid: u32, guid: Option<[u8; 16]>) -> Option<usize> {
        self.entries.iter().position(|e| match guid {
            Some(_) => e.guid == guid,
            None => e.window == window && e.uid == uid,
        })
    }

    /// Applies a call. `accepted` is Explorer's answer, `describe` gives process id and program name of a
    /// window. Returns whether the picture of the tray changed.
    fn apply(&mut self, call: Call, accepted: bool, image: Option<Image>, describe: impl Fn(u32) -> (u32, String)) -> bool {
        let known = self.find(call.window, call.uid, call.guid);
        match (call.message, known) {
            (Notify::Other, _) => return false,
            (Notify::Delete, Some(i)) => {
                self.entries.remove(i);
                return true;
            }
            (Notify::Delete, None) => return false,
            // A late change of an icon that is gone. If Explorer has the icon, it is one that Monet has not seen yet.
            (Notify::Modify | Notify::SetVersion, None) if !accepted => return false,
            _ => {}
        }
        let mut changed = known.is_none();
        let i = known.unwrap_or_else(|| {
            let (pid, app) = describe(call.window);
            self.next_id += 1;
            self.entries.truncate(MAX_ICONS - 1);
            self.entries.push(Entry {
                id: self.next_id,
                window: call.window,
                uid: call.uid,
                guid: call.guid,
                pid,
                app,
                callback: 0,
                version: 0,
                hidden: false,
                tooltip: String::new(),
                image: None,
            });
            self.entries.len() - 1
        });
        let e = &mut self.entries[i];
        // A program that finds its icon by GUID may do so from a new window, even of a new process.
        if call.window != 0 && call.window != e.window {
            e.window = call.window;
            (e.pid, e.app) = describe(call.window);
        }
        if let Some(callback) = call.callback {
            e.callback = callback;
        }
        if call.message == Notify::SetVersion {
            e.version = call.version;
        }
        if let Some(tooltip) = call.tooltip {
            e.tooltip = tooltip;
        }
        if let Some(hidden) = call.hidden {
            changed |= hidden != e.hidden;
            e.hidden = hidden;
        }
        if image.is_some() && image.as_ref() != e.image.as_deref() {
            e.image = image.map(Arc::new);
            changed = true;
        }
        changed
    }
}

/// `wParam` and `lParam` of the messages that Explorer would send for a click.
fn click_messages(version: u32, uid: u32, click: TrayClick, (x, y): (i32, i32)) -> Vec<(usize, isize)> {
    const NIN_SELECT: u32 = WM_USER;
    let mut messages = match click {
        TrayClick::Left => vec![WM_LBUTTONDOWN, WM_LBUTTONUP],
        TrayClick::Double => vec![WM_LBUTTONDBLCLK, WM_LBUTTONUP],
        TrayClick::Right => vec![WM_RBUTTONDOWN, WM_RBUTTONUP],
        TrayClick::Middle => vec![WM_MBUTTONDOWN, WM_MBUTTONUP],
    };
    if version >= 3 {
        match click {
            TrayClick::Left => messages.push(NIN_SELECT),
            TrayClick::Right => messages.push(WM_CONTEXTMENU),
            _ => {}
        }
    }
    let pack = |low: u32, high: u32| (high & 0xffff) << 16 | (low & 0xffff);
    messages
        .into_iter()
        .map(|m| if version >= 4 { (pack(x as u32, y as u32) as usize, pack(m, uid) as i32 as isize) } else { (uid as usize, m as isize) })
        .collect()
}

struct Shared {
    state: Mutex<State>,
    wake: Wake,
    /// Tells `step_aside` that the window is gone.
    left: Mutex<Option<mpsc::Sender<()>>>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn confirm_leave(&self) {
        if let Some(left) = self.left.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = left.send(());
        }
    }

    fn remove(&self, gone: impl Fn(&Entry) -> bool) {
        let mut state = self.state();
        let before = state.entries.len();
        state.entries.retain(|e| !gone(e));
        let changed = state.entries.len() != before;
        drop(state);
        if changed {
            (self.wake)();
        }
    }
}

const EXPLORER_IS_BACK: u32 = WM_APP + 1;
const LEAVE: u32 = WM_APP + 2;
const RETURN: u32 = WM_APP + 3;

/// Shows the tray in Monet while it lives.
pub struct TrayHost {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    thread_id: u32,
}

impl TrayHost {
    pub fn start(wake: Wake) -> Option<Self> {
        let shared = Arc::new(Shared { state: Mutex::default(), wake, left: Mutex::default() });
        let (send, receive) = mpsc::channel();
        let worker = shared.clone();
        let thread = std::thread::Builder::new().name("monet-tray".into()).spawn(move || run(worker, &send)).ok()?;
        let thread_id = receive.recv().ok()?;
        Some(Self { shared, thread: Some(thread), thread_id })
    }

    /// The visible icons in the order in which they appeared.
    pub fn icons(&self) -> Vec<TrayIcon> {
        let state = self.shared.state();
        let visible = state.entries.iter().filter(|e| !e.hidden);
        visible.map(|e| TrayIcon { id: e.id, app: e.app.clone(), tooltip: e.tooltip.clone(), image: e.image.clone() }).collect()
    }

    /// Hands a click to the program. `at` is the position on the screen.
    pub fn click(&self, id: u64, click: TrayClick, at: (i32, i32)) {
        let found = self.shared.state().entries.iter().find(|e| e.id == id).map(|e| (e.window, e.callback, e.version, e.uid, e.pid));
        let Some((window, callback, version, uid, pid)) = found else { return };
        let window = HWND(window as usize as _);
        // SAFETY: plain calls. A window that is gone makes them fail harmlessly.
        unsafe {
            if !IsWindow(Some(window)).as_bool() {
                return self.shared.remove(|e| e.id == id);
            }
            if callback == 0 {
                return;
            }
            // Without this right a menu that the program opens would not close on a click elsewhere.
            let _ = AllowSetForegroundWindow(pid);
            for (w, l) in click_messages(version, uid, click, at) {
                let _ = PostMessageW(Some(window), callback, WPARAM(w), LPARAM(l));
            }
        }
    }

    /// Tells where the icons are drawn. Programs open their panels there. `button` stands for all others.
    pub fn set_places(&self, button: RECT, icons: Vec<(u64, RECT)>) {
        let mut state = self.shared.state();
        (state.button, state.places) = (button, icons);
    }

    /// Runs `work` while the window is away.
    ///
    /// Needed for app bar calls of this process that return a position. `SHAppBarMessage` hands the
    /// rectangle over in a way that breaks when the taskbar window belongs to the calling process.
    /// Calls of other programs work through the host.
    pub fn step_aside<T>(&self, work: impl FnOnce() -> T) -> T {
        let (send, receive) = mpsc::channel();
        *self.shared.left.lock().unwrap_or_else(PoisonError::into_inner) = Some(send);
        // The thread can be waiting for a hung Explorer, for which the interface must not wait as well.
        if self.post(LEAVE) {
            let _ = receive.recv_timeout(Duration::from_millis(500));
        }
        let result = work();
        self.post(RETURN);
        result
    }

    fn post(&self, message: u32) -> bool {
        // SAFETY: plain call.
        unsafe { PostThreadMessageW(self.thread_id, message, WPARAM(0), LPARAM(0)).is_ok() }
    }

    /// Whether the thread is still there. It gives up when Windows refuses it a window.
    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Call after the `TaskbarCreated` broadcast.
    pub fn explorer_started(&self) {
        self.post(EXPLORER_IS_BACK);
    }
}

impl Drop for TrayHost {
    fn drop(&mut self) {
        self.post(WM_QUIT);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

thread_local! {
    static SHARED: Cell<Option<&'static Shared>> = const { Cell::new(None) };
    /// The window of this module and Explorer's taskbar.
    static WINDOWS: Cell<(HWND, HWND)> = const { Cell::new((HWND(std::ptr::null_mut()), HWND(std::ptr::null_mut()))) };
}

fn run(shared: Arc<Shared>, started: &mpsc::Sender<u32>) {
    // SAFETY: `shared` outlives this function, and the reference is cleared before it returns. Window and
    // hooks are created and destroyed on this thread.
    unsafe {
        let mut msg = MSG::default();
        // Creates the message queue before anyone can post to it.
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let _ = started.send(GetCurrentThreadId());
        SHARED.set(Some(&*Arc::as_ptr(&shared)));
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: GetModuleHandleW(None).unwrap_or_default().into(),
            lpszClassName: w!("Shell_TrayWnd"),
            ..Default::default()
        };
        RegisterClassW(&class);
        loop {
            // The window exists only while Explorer does. A starting Explorer that finds a foreign
            // taskbar does not create its own.
            let quit = match monet_recovery::taskbars().first() {
                Some(&(real, _)) => serve(&shared, real),
                None => loop {
                    if !GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        break true;
                    }
                    match msg.message {
                        EXPLORER_IS_BACK => break false,
                        LEAVE => shared.confirm_leave(),
                        _ => {}
                    }
                },
            };
            shared.remove(|_| true);
            if quit {
                break;
            }
        }
        SHARED.set(None);
    }
}

/// Hosts the tray until Explorer ends (returns false) or this thread is told to stop (returns true).
unsafe fn serve(shared: &Shared, real: HWND) -> bool {
    let explorer_id = process_of(real);
    let Some(explorer) = process_handle(explorer_id) else { return true };
    WINDOWS.set((HWND::default(), real));
    come_to_front();
    if WINDOWS.get().0.is_invalid() {
        return true;
    }
    let hook = |first, last, process| SetWinEventHook(first, last, None, Some(on_event), process, 0, WINEVENT_OUTOFCONTEXT);
    let hooks = [hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, 0), hook(EVENT_OBJECT_SHOW, EVENT_OBJECT_REORDER, explorer_id)];
    ask_for_icons([GetCurrentProcessId(), explorer_id]);

    let mut owners: Vec<(u32, Owned<HANDLE>)> = Vec::new();
    let quit = 'serve: loop {
        // Wait for the end of each program too: one that crashes leaves its icon behind.
        let alive: Vec<u32> = shared.state().entries.iter().map(|e| e.pid).collect();
        owners.retain(|o| alive.contains(&o.0));
        for pid in alive {
            // shortcut: a wait takes 63 handles. Icons of further programs go when they are clicked.
            if owners.len() < 62 && !owners.iter().any(|o| o.0 == pid) {
                owners.extend(process_handle(pid).map(|h| (pid, h)));
            }
        }
        let handles: Vec<HANDLE> = std::iter::once(*explorer).chain(owners.iter().map(|o| *o.1)).collect();
        let woken = MsgWaitForMultipleObjectsEx(Some(&handles), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        match woken.0 as usize {
            0 => break false,
            i if i < handles.len() => {
                let pid = owners.remove(i - 1).0;
                shared.remove(|e| e.pid == pid);
            }
            _ if woken == WAIT_FAILED => break true,
            _ => {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    // Orders come from `TrayHost` and have no window. The same numbers sent to the window are
                    // messages of other programs to the taskbar.
                    let order = if msg.hwnd.is_invalid() { msg.message } else { 0 };
                    match order {
                        WM_QUIT => break 'serve true,
                        LEAVE => {
                            remove_window();
                            shared.confirm_leave();
                        }
                        RETURN => come_to_front(),
                        _ => {
                            DispatchMessageW(&msg);
                        }
                    }
                }
            }
        }
    };
    for hook in hooks {
        let _ = UnhookWinEvent(hook);
    }
    remove_window();
    WINDOWS.take();
    quit
}

fn process_handle(pid: u32) -> Option<Owned<HANDLE>> {
    // SAFETY: the handle is new and gets its only owner here.
    unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok().map(|h| Owned::new(h)) }
}

/// Puts a new window in front of Explorer's taskbar.
///
/// A new window is in front of all others of its kind. Moving the old one is not enough: Windows does
/// not let a background program pass a taskbar that has a flyout open.
fn come_to_front() {
    let (old, real) = WINDOWS.get();
    // SAFETY: plain calls with static strings.
    unsafe {
        let mut place = RECT::default();
        let _ = GetWindowRect(real, &mut place);
        // At Explorer's place, because some programs open their panels next to "the taskbar".
        let host = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("Shell_TrayWnd"),
            w!("Monet tray"),
            WS_POPUP,
            place.left,
            place.top,
            place.right - place.left,
            place.bottom - place.top,
            None,
            None,
            None,
            None,
        );
        let Ok(host) = host else { return };
        // Only needed when Monet runs as administrator and the program does not.
        let _ = ChangeWindowMessageFilterEx(host, WM_COPYDATA, MSGFLT_ALLOW, None);
        // Programs look here for the window that shows their progress and overlay icons.
        let _ = SetPropW(host, w!("TaskbandHWND"), Some(GetPropW(real, w!("TaskbandHWND"))));
        WINDOWS.set((host, real));
        if !old.is_invalid() {
            destroy(old);
        }
    }
}

fn remove_window() {
    let (host, real) = WINDOWS.get();
    WINDOWS.set((HWND::default(), real));
    if !host.is_invalid() {
        destroy(host);
    }
}

fn destroy(host: HWND) {
    // SAFETY: a window of this thread.
    unsafe {
        let _ = RemovePropW(host, w!("TaskbandHWND"));
        let _ = DestroyWindow(host);
    }
}

extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, window: HWND, object: i32, _: i32, _: u32, _: u32) {
    let (host, real) = WINDOWS.get();
    let matters = event == EVENT_SYSTEM_FOREGROUND || event == EVENT_OBJECT_REORDER || object == OBJID_WINDOW.0 && window == real;
    // SAFETY: plain call.
    if matters && !host.is_invalid() && unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.ok() != Some(host) {
        come_to_front();
    }
}

/// Asks every program to add its icons again, as Explorer does when it starts.
fn ask_for_icons(skip: [u32; 2]) {
    extern "system" fn ask(window: HWND, context: LPARAM) -> BOOL {
        // SAFETY: the context is the tuple below, which outlives the enumeration. The message carries no data.
        unsafe {
            let (message, skip) = &*(context.0 as *const (u32, [u32; 2]));
            if !skip.contains(&process_of(window)) {
                let _ = SendNotifyMessageW(window, *message, WPARAM(0), LPARAM(0));
            }
        }
        BOOL(1)
    }
    // SAFETY: see `ask`.
    unsafe {
        let context = (RegisterWindowMessageW(w!("TaskbarCreated")), skip);
        let _ = EnumWindows(Some(ask), LPARAM(&raw const context as isize));
    }
}

/// Passes a message to Explorer's taskbar and returns its answer.
fn forward(msg: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
    let (_, real) = WINDOWS.get();
    let mut answer = 0;
    // SAFETY: the parameters are those of the message that is being handled, so they are valid until it
    // returns. A hung Explorer is given up on.
    unsafe {
        SendMessageTimeoutW(real, msg, wparam, lparam, SMTO_ABORTIFHUNG, 2000, Some(&mut answer));
    }
    answer as isize
}

unsafe fn on_copy_data(shared: &Shared, wparam: WPARAM, lparam: LPARAM) -> isize {
    let Some(message) = (lparam.0 as *const COPYDATASTRUCT).as_ref() else { return 0 };
    if message.lpData.is_null() {
        return forward(WM_COPYDATA, wparam, lparam);
    }
    let data = std::slice::from_raw_parts(message.lpData as *const u8, message.cbData as usize);
    match message.dwData {
        1 => {
            let answer = forward(WM_COPYDATA, wparam, lparam);
            let Some(call) = parse(data) else { return answer };
            // The sender waits for the answer, so its icon still exists.
            let image = call.icon.filter(|i| *i != 0).and_then(|i| icon_pixels(HICON(i as usize as _)));
            let added = call.message == Notify::Add;
            let changed = shared.state().apply(call, answer != 0, image, |window| {
                let pid = process_of(HWND(window as usize as _));
                let path = process_info(pid).map(|p| p.0);
                let name = path.as_deref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_lowercase());
                (pid, name.unwrap_or_default())
            });
            if changed {
                (shared.wake)();
            }
            // Explorer refuses to add an icon that it has already. After `ask_for_icons` that is normal,
            // and the program must not think that its icon failed.
            if added { 1 } else { answer }
        }
        // Shell_NotifyIconGetRect: 1 asks for the top left corner, 2 for the size.
        3 => {
            // The lock must be free again before `forward`, which can handle further messages.
            let known = position(&shared.state(), data);
            known.unwrap_or_else(|| forward(WM_COPYDATA, wparam, lparam))
        }
        _ => forward(WM_COPYDATA, wparam, lparam),
    }
}

fn position(state: &State, data: &[u8]) -> Option<isize> {
    if u32_at(data, 0)? != HEADER_MAGIC {
        return None;
    }
    let guid = guid_at(data, 24).filter(|g| *g != [0; 16]);
    let (window, uid) = (u32_at(data, 16)?, u32_at(data, 20)?);
    let entry = state.entries.iter().find(|e| if guid.is_some() { e.guid == guid } else { e.window == window && e.uid == uid })?;
    let r = state.places.iter().find(|p| p.0 == entry.id).map_or(state.button, |p| p.1);
    if r == RECT::default() {
        return None;
    }
    let pack = |x: i32, y: i32| ((y as u32 & 0xffff) << 16 | (x as u32 & 0xffff)) as i32 as isize;
    match u32_at(data, 4)? {
        1 => Some(pack(r.left, r.top)),
        2 => Some(pack(r.right - r.left, r.bottom - r.top)),
        _ => None,
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: Windows copies the data of WM_COPYDATA into this process while the message is handled.
    unsafe {
        match (msg, SHARED.get()) {
            (WM_COPYDATA, Some(shared)) => LRESULT(on_copy_data(shared, wparam, lparam)),
            // Only its own thread closes this window.
            (WM_CLOSE, _) => LRESULT(0),
            // Commands to the taskbar. Registered messages from 0xC000 on are broadcasts that Explorer gets itself.
            (WM_COMMAND | WM_QUIT | WM_USER..0xC000, _) => {
                if InSendMessage().as_bool() {
                    return LRESULT(forward(msg, wparam, lparam));
                }
                let _ = PostMessageW(Some(WINDOWS.get().1), msg, wparam, lparam);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(message: u32, flags: u32, window: u32, uid: u32) -> Vec<u8> {
        let mut d = vec![0u8; 968];
        for (offset, value) in [(0, HEADER_MAGIC), (4, message), (8, 956), (12, window), (16, uid), (20, flags), (24, 0x500), (808, 4)] {
            d[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        for (i, u) in "Tip ü".encode_utf16().enumerate() {
            d[32 + i * 2..34 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        d
    }

    fn apply(state: &mut State, data: &[u8], image: Option<Image>) -> bool {
        state.apply(parse(data).unwrap(), true, image, |w| (w + 1, "app.exe".into()))
    }

    #[test]
    fn reads_a_call_and_survives_every_truncation() {
        let d = blob(0, 0x01 | 0x04, 7, 3);
        let call = parse(&d).unwrap();
        assert_eq!((call.message, call.window, call.uid, call.callback), (Notify::Add, 7, 3, Some(0x500)));
        assert_eq!(call.tooltip.as_deref(), Some("Tip ü"));
        assert_eq!((call.icon, call.hidden, call.guid), (None, None, None));
        for len in 0..d.len() {
            let _ = parse(&d[..len]);
        }
        assert_eq!(parse(&[0; 968]), None);
        // Tooltips need no terminator.
        let mut full = blob(1, 0x04, 7, 3);
        full[32..288].fill(b'a');
        assert_eq!(parse(&full).unwrap().tooltip.unwrap().chars().count(), 128);
    }

    #[test]
    fn follows_the_life_of_an_icon() {
        let image = || Some(Image { width: 1, height: 1, bgra: vec![1; 4] });
        let mut s = State::default();
        assert!(apply(&mut s, &blob(0, 0x03, 7, 1), image()));
        assert!(apply(&mut s, &blob(0, 0x03, 7, 2), image()));
        // The same picture again is no change, so an app that repeats itself costs no frame.
        assert!(!apply(&mut s, &blob(1, 0x02, 7, 1), image()));
        assert!(!apply(&mut s, &blob(1, 0x04, 7, 1), None));
        assert_eq!(s.entries[0].tooltip, "Tip ü");
        assert_eq!((s.entries[0].pid, s.entries.len()), (8, 2));
        let mut hide = blob(1, 0x08, 7, 1);
        hide[288] = 1;
        assert!(!apply(&mut s, &hide, None), "the mask does not cover the state");
        hide[292] = 1;
        assert!(apply(&mut s, &hide, None));
        assert!(s.entries[0].hidden);
        assert!(!apply(&mut s, &blob(4, 0, 7, 2), None));
        assert_eq!(s.entries[1].version, 4);
        assert!(apply(&mut s, &blob(2, 0, 7, 1), None));
        assert!(!apply(&mut s, &blob(2, 0, 7, 1), None));
        assert_eq!(s.entries.len(), 1);
    }

    #[test]
    fn a_guid_finds_the_icon_from_another_window() {
        let mut s = State::default();
        let guid = |window| {
            let mut d = blob(1, 0x21, window, 0);
            d[944..960].fill(9);
            d
        };
        apply(&mut s, &guid(7), None);
        apply(&mut s, &guid(8), None);
        assert_eq!((s.entries.len(), s.entries[0].window), (1, 8));
        // The new window's process counts, or the end of the old one would remove the icon.
        assert_eq!(s.entries[0].pid, 9);
    }

    #[test]
    fn a_late_change_does_not_bring_an_icon_back() {
        let mut s = State::default();
        let late =
            |s: &mut State, message, accepted| s.apply(parse(&blob(message, 0, 7, 1)).unwrap(), accepted, None, |w| (w, "app.exe".into()));
        assert!(!late(&mut s, 1, false) && !late(&mut s, 4, false));
        assert!(late(&mut s, 1, true), "Explorer knows it, so it is an icon from before the start");
    }

    #[test]
    fn a_flood_of_icons_is_limited() {
        let mut s = State::default();
        for uid in 0..1000 {
            apply(&mut s, &blob(0, 0, 7, uid), None);
        }
        assert_eq!(s.entries.len(), MAX_ICONS);
    }

    #[test]
    fn click_messages_follow_the_version() {
        let at = (-10, 1400);
        assert_eq!(click_messages(0, 5, TrayClick::Right, at), [(5, WM_RBUTTONDOWN as isize), (5, WM_RBUTTONUP as isize)]);
        assert_eq!(click_messages(3, 5, TrayClick::Left, at).last(), Some(&(5, WM_USER as isize)));
        let v4 = click_messages(4, 5, TrayClick::Right, at);
        assert_eq!(v4.last(), Some(&(0x0578_fff6, (5 << 16 | WM_CONTEXTMENU) as isize)));
    }

    #[test]
    fn answers_where_an_icon_is() {
        let mut s = State::default();
        apply(&mut s, &blob(0, 0, 7, 3), None);
        let ask = |what: u32| {
            let mut d = vec![0u8; 40];
            for (offset, value) in [(0, HEADER_MAGIC), (4, what), (16, 7), (20, 3)] {
                d[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            }
            d
        };
        assert_eq!(position(&s, &ask(1)), None);
        s.button = RECT { left: 100, top: 200, right: 140, bottom: 230 };
        assert_eq!((position(&s, &ask(1)), position(&s, &ask(2))), (Some(200 << 16 | 100), Some(30 << 16 | 40)));
        s.places = vec![(s.entries[0].id, RECT { left: 1, top: 2, right: 3, bottom: 4 })];
        assert_eq!(position(&s, &ask(1)), Some(2 << 16 | 1));
        assert_eq!(position(&s, &ask(1)[..20]), None);
    }
}
