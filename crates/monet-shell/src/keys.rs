//! The Windows key opens Start, Alt + Tab opens the switcher, Ctrl + Shift + Esc the task manager and Windows + Shift + S the
//! snipping tool. Windows with V, period or R opens the panels for the clipboard, emoji and commands.
//!
//! One low-level keyboard hook serves them all, and exists only while one of them is on. Other keys pass through untouched,
//! and nothing is recorded: the hook keeps a few flags.
//!
//! Windows does not call the hook for keys that go to programs with administrator rights, nor on the secure desktop.
//! There its own Start and its own switcher open as always.

use std::{
    sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU64, Ordering::Relaxed},
    thread::JoinHandle,
};

use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, SystemInformation::GetTickCount64, Threading::GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

use crate::programs::{self, Program};

/// What the hook asks the shell to do, as the number of a command.
pub const START: usize = 1;
pub const NEXT: usize = 200;
pub const PREVIOUS: usize = 201;
pub const LEFT: usize = 202;
pub const RIGHT: usize = 203;
pub const UP: usize = 204;
pub const DOWN: usize = 205;
pub const CLOSE: usize = 206;
/// Alt was released: go to the chosen window.
pub const DONE: usize = 207;
pub const CANCEL: usize = 208;
/// Panels, by their numbers in `COMMANDS`.
const CLIPBOARD: usize = 13;
const EMOJI: usize = 20;
const RUN: usize = 21;

static WINDOWS_KEY: AtomicBool = AtomicBool::new(false);
static ALT_TAB: AtomicBool = AtomicBool::new(false);
static TASKS: AtomicBool = AtomicBool::new(false);
static SNIP: AtomicBool = AtomicBool::new(false);
static HISTORY: AtomicBool = AtomicBool::new(false);
static SIGNS: AtomicBool = AtomicBool::new(false);
static COMMAND: AtomicBool = AtomicBool::new(false);
static TARGET: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicU32 = AtomicU32::new(0);

/// The Windows key went down and nothing else since.
static ALONE: AtomicBool = AtomicBool::new(false);
/// The switcher is open and Alt is held.
static SWITCHING: AtomicBool = AtomicBool::new(false);
/// When the shell was asked for something that it has not done yet, or 0.
static ASKED: AtomicU64 = AtomicU64::new(0);

/// Keys whose press was taken. Their repeats and their release are taken too, and no other release: a program that saw the
/// press of a key and not its release would take it for held down.
static TAKEN: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
/// When a press was last taken.
static TOOK: AtomicU64 = AtomicU64::new(0);

/// Longer than the longest wait before a held key repeats. A press that comes later is a new one, whose release before it
/// was not seen, for example because the screen was locked or a program with administrator rights was in front.
const REPEAT_MS: u64 = 1200;

/// After this long without an answer Alt + Tab goes to Windows, so that a hanging Monet locks nobody out.
const PATIENCE_MS: u64 = 700;

/// An unassigned key code. Pressing it makes Windows see the Windows key as part of a shortcut, so that the Windows
/// Start menu stays closed. It also keeps the release of Alt from opening the menu bar of the program in front.
const MASK: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// Marks the events this module sends, so that the hook lets them pass. Events of other programs,
/// such as remote control tools, count as real keys.
const OWN: usize = 0x4d6f_6e65;

pub struct Keys {
    thread: Option<JoinHandle<()>>,
    id: u32,
}

/// Which keys belong to Monet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct On {
    pub windows_key: bool,
    pub alt_tab: bool,
    pub tasks: bool,
    pub snip: bool,
    pub clipboard: bool,
    pub emoji: bool,
    pub run: bool,
}

impl On {
    pub fn any(self) -> bool {
        self.windows_key || self.alt_tab || self.tasks || self.snip || self.clipboard || self.emoji || self.run
    }
}

impl Keys {
    /// Posts `message` with one of the numbers above to `target`.
    pub fn watch(target: HWND, message: u32) -> Option<Self> {
        TARGET.store(target.0 as isize, Relaxed);
        MESSAGE.store(message, Relaxed);
        let (send, receive) = std::sync::mpsc::channel();
        // The hook needs a thread that always pumps messages, or it would delay every key press.
        let thread = std::thread::spawn(move || {
            // SAFETY: the hook lives as long as this loop, on the thread that installed it.
            unsafe {
                let mut msg = MSG::default();
                // Creates the message queue before anyone can post to it.
                let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
                let module = GetModuleHandleW(None).ok().map(Into::into);
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), module, 0);
                let _ = send.send(hook.is_ok().then(|| GetCurrentThreadId()));
                let Ok(hook) = hook else { return };
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
                let _ = UnhookWindowsHookEx(hook);
            }
        });
        let id = receive.recv().ok().flatten()?;
        Some(Self { thread: Some(thread), id })
    }

    pub fn set(&self, on: On) {
        WINDOWS_KEY.store(on.windows_key, Relaxed);
        ALT_TAB.store(on.alt_tab, Relaxed);
        TASKS.store(on.tasks, Relaxed);
        SNIP.store(on.snip, Relaxed);
        HISTORY.store(on.clipboard, Relaxed);
        SIGNS.store(on.emoji, Relaxed);
        COMMAND.store(on.run, Relaxed);
        if !on.alt_tab {
            released();
        }
    }
}

impl Drop for Keys {
    fn drop(&mut self) {
        released();
        // SAFETY: plain call.
        unsafe {
            let _ = PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The shell has done what it was asked for.
pub fn answered() {
    ASKED.store(0, Relaxed);
}

/// The switcher is gone, so the keys belong to the program in front again.
pub fn released() {
    SWITCHING.store(false, Relaxed);
    answered();
}

pub fn is_alt_down() -> bool {
    is_down(VK_MENU)
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: plain query.
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

fn key(code: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: code,
                dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                dwExtraInfo: OWN,
                ..Default::default()
            },
        },
    }
}

fn send(keys: &[INPUT]) -> bool {
    // SAFETY: plain call; the size is the one of the elements.
    unsafe { SendInput(keys, size_of::<INPUT>() as i32) == keys.len() as u32 }
}

/// Something for the program that was in front before a panel opened.
pub enum Input {
    /// Ctrl + V
    Paste,
    Text(String),
}

/// Waits until the window is in front again and no key is held that would make another shortcut of it. Otherwise nothing is
/// sent: the keys would go to a window that nobody meant.
pub fn put_into(window: HWND, input: Input) {
    let window = window.0 as isize;
    std::thread::spawn(move || {
        // SAFETY: plain query.
        let ready = || unsafe { GetForegroundWindow() }.0 as isize == window;
        let held = || [VK_LWIN, VK_RWIN, VK_CONTROL, VK_MENU, VK_SHIFT].into_iter().any(is_down);
        let mut tries = 0..100;
        while !ready() || held() {
            if window == 0 || tries.next().is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        // The program gives the focus back to its field.
        std::thread::sleep(std::time::Duration::from_millis(30));
        if !ready() {
            return;
        }
        let keys = match input {
            Input::Paste => vec![key(VK_CONTROL, false), key(VK_V, false), key(VK_V, true), key(VK_CONTROL, true)],
            Input::Text(text) => text.encode_utf16().flat_map(|c| [unit(c, false), unit(c, true)]).collect(),
        };
        send(&keys);
    });
}

fn unit(c: u16, up: bool) -> INPUT {
    let mut input = key(VIRTUAL_KEY(0), up);
    // SAFETY: `key` made it a key.
    unsafe {
        input.Anonymous.ki.wScan = c;
        input.Anonymous.ki.dwFlags |= KEYEVENTF_UNICODE;
    }
    input
}

/// Posts a command with the time, because one that waited for a hanging shell is of no use any more.
fn ask(command: usize) {
    // SAFETY: posting to a window that is gone fails harmlessly.
    unsafe {
        let now = LPARAM(GetTickCount64() as isize);
        let _ = PostMessageW(Some(HWND(TARGET.load(Relaxed) as _)), MESSAGE.load(Relaxed), WPARAM(command), now);
    }
}

/// Whether a command of the switcher waited so long that Windows has taken over. `sent` comes with the message.
pub fn is_stale(sent: isize) -> bool {
    // SAFETY: plain query.
    let now = unsafe { GetTickCount64() };
    now.saturating_sub(sent.max(0) as u64) > PATIENCE_MS
}

/// What to do with a key while Alt + Tab belongs to Monet.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Verdict {
    /// Not ours.
    Pass,
    /// Ours, and nothing to do, such as the release of a key whose press was taken.
    Take,
    /// Opens the switcher.
    Open(usize),
    Ask(usize),
    /// The switcher closes. The key itself passes when it is the release of Alt.
    End(usize),
}

struct Held {
    alt: bool,
    shift: bool,
    /// Control or the Windows key: these shortcuts belong to Windows.
    other: bool,
}

/// For presses, and the release of Alt. `repeat` means that the press of this key was taken and it is still down.
fn judge(vk: VIRTUAL_KEY, pressed: bool, repeat: bool, switching: bool, held: &Held) -> Verdict {
    let modifier = matches!(vk, VK_LSHIFT | VK_RSHIFT | VK_SHIFT | VK_LCONTROL | VK_RCONTROL | VK_CONTROL | VK_LWIN | VK_RWIN);
    if !switching {
        if repeat {
            // The key that closed the switcher must not act in the window that came to the front.
            return Verdict::Take;
        }
        let opens = vk == VK_TAB && pressed && held.alt && !held.other;
        return if opens { Verdict::Open(if held.shift { PREVIOUS } else { NEXT }) } else { Verdict::Pass };
    }
    if matches!(vk, VK_LMENU | VK_RMENU | VK_MENU) {
        return if pressed { Verdict::Pass } else { Verdict::End(DONE) };
    }
    if !held.alt {
        // The release was not seen, for example because the screen was locked.
        return Verdict::End(CANCEL);
    }
    if modifier {
        return Verdict::Pass;
    }
    match vk {
        VK_TAB => Verdict::Ask(if held.shift { PREVIOUS } else { NEXT }),
        VK_LEFT => Verdict::Ask(LEFT),
        VK_RIGHT => Verdict::Ask(RIGHT),
        VK_UP => Verdict::Ask(UP),
        VK_DOWN => Verdict::Ask(DOWN),
        // Held down it would close one window after the other.
        _ if repeat => Verdict::Take,
        VK_DELETE => Verdict::Ask(CLOSE),
        VK_RETURN | VK_SPACE => Verdict::End(DONE),
        VK_ESCAPE => Verdict::End(CANCEL),
        // Alt with a letter would do something in the program in front, which nobody can see now.
        _ => Verdict::Take,
    }
}

/// Returns whether the key is taken away from everybody else.
fn alt_tab(vk: VIRTUAL_KEY, pressed: bool, alt: bool) -> bool {
    let is_alt = matches!(vk, VK_LMENU | VK_RMENU | VK_MENU);
    let taken = &TAKEN[usize::from(vk.0 & 0xFF)];
    if !pressed && !is_alt {
        return taken.swap(false, Relaxed);
    }
    // SAFETY: plain query.
    let now = unsafe { GetTickCount64() };
    let asked = ASKED.load(Relaxed);
    if asked != 0 && now - asked > PATIENCE_MS {
        SWITCHING.store(false, Relaxed);
        taken.store(false, Relaxed);
        return false;
    }
    let held = Held { alt, shift: is_down(VK_SHIFT), other: is_down(VK_CONTROL) || is_down(VK_LWIN) || is_down(VK_RWIN) };
    if now.saturating_sub(TOOK.load(Relaxed)) > REPEAT_MS {
        taken.store(false, Relaxed);
    }
    let verdict = judge(vk, pressed, taken.load(Relaxed), SWITCHING.load(Relaxed), &held);
    if let Verdict::Open(command) | Verdict::Ask(command) = verdict {
        let _ = ASKED.compare_exchange(0, now, Relaxed, Relaxed);
        ask(command);
    }
    // Windows saw no Tab. Alt alone would open a menu bar, and Alt with Shift can change the keyboard layout.
    if matches!(verdict, Verdict::Open(_) | Verdict::Ask(PREVIOUS)) {
        send(&[key(MASK, false), key(MASK, true)]);
    }
    let take = match verdict {
        Verdict::Pass => false,
        Verdict::Take | Verdict::Ask(_) => true,
        Verdict::Open(_) => {
            SWITCHING.store(true, Relaxed);
            true
        }
        Verdict::End(command) => {
            SWITCHING.store(false, Relaxed);
            ask(command);
            alt && !is_alt
        }
    };
    if pressed && !is_alt {
        taken.store(take, Relaxed);
        if take {
            TOOK.store(now, Relaxed);
        }
    }
    take
}

/// What a shortcut does.
#[derive(Clone, Copy)]
enum Does {
    Start(&'static Program),
    /// Opens a panel of the shell.
    Open(usize),
}

/// The meaning of a shortcut, if the keys that are held are exactly those of it.
fn meaning(vk: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool, windows: bool) -> Option<Does> {
    match (vk, ctrl, shift, alt, windows) {
        (VK_ESCAPE, true, true, false, false) if TASKS.load(Relaxed) => Some(Does::Start(&programs::TASKS)),
        (VK_S, false, true, false, true) if SNIP.load(Relaxed) => Some(Does::Start(&programs::SNIP)),
        (VK_V, false, false, false, true) if HISTORY.load(Relaxed) => Some(Does::Open(CLIPBOARD)),
        (VK_OEM_PERIOD | VK_OEM_1, false, false, false, true) if SIGNS.load(Relaxed) => Some(Does::Open(EMOJI)),
        (VK_R, false, false, false, true) if COMMAND.load(Relaxed) => Some(Does::Open(RUN)),
        _ => None,
    }
}

/// Programs start from here and not through the shell, so that they work while it hangs. Returns
/// whether the key is taken away from everybody else.
fn shortcut(vk: VIRTUAL_KEY, pressed: bool) -> bool {
    /// The key whose press was taken and that is still down, or 0.
    static DOWN: AtomicU32 = AtomicU32::new(0);
    static SINCE: AtomicU64 = AtomicU64::new(0);
    if !matches!(vk, VK_ESCAPE | VK_S | VK_V | VK_R | VK_OEM_PERIOD | VK_OEM_1) {
        return false;
    }
    let code = u32::from(vk.0);
    if !pressed {
        return DOWN.compare_exchange(code, 0, Relaxed, Relaxed).is_ok();
    }
    // SAFETY: plain query.
    let now = unsafe { GetTickCount64() };
    if DOWN.load(Relaxed) == code && now.saturating_sub(SINCE.load(Relaxed)) < REPEAT_MS {
        SINCE.store(now, Relaxed);
        return true;
    }
    DOWN.store(0, Relaxed);
    let windows = is_down(VK_LWIN) || is_down(VK_RWIN);
    let Some(does) = meaning(vk, is_down(VK_CONTROL), is_down(VK_SHIFT), is_down(VK_MENU), windows) else { return false };
    DOWN.store(code, Relaxed);
    SINCE.store(now, Relaxed);
    // Windows sees the Windows key alone otherwise, and opens its Start menu.
    send(&[key(MASK, false), key(MASK, true)]);
    match does {
        Does::Start(program) => drop(std::thread::spawn(|| program.start())),
        Does::Open(panel) => ask(panel),
    }
    true
}

/// Never takes the key: Windows has to see every press and every release of it, or it would take it for held down.
fn windows_key(vk: VIRTUAL_KEY, pressed: bool) {
    let windows = vk == VK_LWIN || vk == VK_RWIN;
    if !windows && pressed {
        ALONE.store(false, Relaxed);
    } else if windows && pressed {
        // Key repeat sends more presses. Only the first may arm.
        if !is_down(vk) {
            ALONE.store(true, Relaxed);
        }
    } else if windows && ALONE.swap(false, Relaxed) && send(&[key(MASK, false), key(MASK, true)]) {
        // What is sent from here arrives before the key that the hook was called for.
        ask(START);
    }
}

extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: for HC_ACTION Windows passes a valid KBDLLHOOKSTRUCT.
    unsafe {
        if code == HC_ACTION as i32 {
            let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let pressed = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let vk = VIRTUAL_KEY(info.vkCode as u16);
            if info.dwExtraInfo != OWN {
                if WINDOWS_KEY.load(Relaxed) {
                    windows_key(vk, pressed);
                }
                if shortcut(vk, pressed) {
                    return LRESULT(1);
                }
                if ALT_TAB.load(Relaxed) && alt_tab(vk, pressed, info.flags.contains(LLKHF_ALTDOWN)) {
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALT: Held = Held { alt: true, shift: false, other: false };

    #[test]
    fn only_alt_tab_opens_the_switcher() {
        assert_eq!(judge(VK_TAB, true, false, false, &ALT), Verdict::Open(NEXT));
        assert_eq!(judge(VK_TAB, true, false, false, &Held { shift: true, ..ALT }), Verdict::Open(PREVIOUS));
        for held in [Held { alt: false, ..ALT }, Held { other: true, ..ALT }] {
            assert_eq!(judge(VK_TAB, true, false, false, &held), Verdict::Pass);
        }
        for vk in [VK_ESCAPE, VK_F4, VK_SPACE, VK_LMENU, VK_A] {
            assert_eq!(judge(vk, true, false, false, &ALT), Verdict::Pass);
        }
        assert_eq!(judge(VK_LMENU, false, false, false, &ALT), Verdict::Pass);
    }

    #[test]
    fn an_open_switcher_takes_the_keys_until_alt_is_released() {
        assert_eq!(judge(VK_TAB, true, false, true, &ALT), Verdict::Ask(NEXT));
        assert_eq!(judge(VK_F4, true, false, true, &ALT), Verdict::Take, "Alt + F4 must not close what nobody sees");
        assert_eq!(judge(VK_LSHIFT, true, false, true, &ALT), Verdict::Pass);
        assert_eq!(judge(VK_ESCAPE, true, false, true, &ALT), Verdict::End(CANCEL));
        // The flag for Alt is already off when its release arrives.
        assert_eq!(judge(VK_LMENU, false, false, true, &Held { alt: false, ..ALT }), Verdict::End(DONE));
        assert_eq!(judge(VK_A, true, false, true, &Held { alt: false, ..ALT }), Verdict::End(CANCEL));
    }

    #[test]
    fn a_key_that_is_held_down_acts_once_except_for_moving() {
        for vk in [VK_TAB, VK_RIGHT] {
            assert!(matches!(judge(vk, true, true, true, &ALT), Verdict::Ask(_)));
        }
        for vk in [VK_DELETE, VK_RETURN, VK_SPACE, VK_ESCAPE] {
            assert_eq!(judge(vk, true, true, true, &ALT), Verdict::Take);
            // It closed the switcher and still repeats, with and without Alt.
            assert_eq!(judge(vk, true, true, false, &ALT), Verdict::Take);
            assert_eq!(judge(vk, true, true, false, &Held { alt: false, ..ALT }), Verdict::Take);
        }
    }

    #[test]
    fn shortcuts_need_exactly_their_keys() {
        TASKS.store(true, Relaxed);
        SNIP.store(true, Relaxed);
        let id = |d: Option<Does>| match d? {
            Does::Start(program) => Some(program.id),
            Does::Open(EMOJI) => Some("emoji"),
            Does::Open(_) => Some("panel"),
        };
        SIGNS.store(true, Relaxed);
        assert_eq!(id(meaning(VK_OEM_PERIOD, false, false, false, true)), Some("emoji"));
        assert_eq!(id(meaning(VK_V, false, false, false, true)), None, "not switched on");
        assert_eq!(id(meaning(VK_ESCAPE, true, true, false, false)), Some("Monet.Tasks"));
        assert_eq!(id(meaning(VK_S, false, true, false, true)), Some("Monet.Snip"));
        assert_eq!(id(meaning(VK_ESCAPE, true, false, false, false)), None, "this opens Start");
        assert_eq!(id(meaning(VK_S, true, true, false, false)), None, "this saves as");
        assert_eq!(id(meaning(VK_S, false, true, true, true)), None);
        SNIP.store(false, Relaxed);
        assert_eq!(id(meaning(VK_S, false, true, false, true)), None);
    }

    #[test]
    fn old_commands_are_recognised() {
        assert!(is_stale(0) && is_stale(-5));
        // SAFETY: plain query.
        assert!(!is_stale(unsafe { GetTickCount64() } as isize) && !is_stale(isize::MAX));
    }
}
