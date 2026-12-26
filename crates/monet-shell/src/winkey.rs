//! Opens Start with the Windows key.
//!
//! A low-level keyboard hook watches for a press and release of the key with nothing in between.
//! Shortcuts pass through untouched. Nothing is recorded: the hook keeps one flag.

use std::{
    sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed},
    thread::JoinHandle,
};

use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

static ALONE: AtomicBool = AtomicBool::new(false);
static TARGET: AtomicIsize = AtomicIsize::new(0);
static MESSAGE: AtomicU32 = AtomicU32::new(0);

/// An unassigned key code. Pressing it makes Windows see the Windows key as part of a shortcut,
/// so the Windows Start menu stays closed.
const MASK: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// Marks the events this module sends, so that the hook lets them pass. Events of other programs,
/// such as remote control tools, count as real keys.
const OWN: usize = 0x4d6f_6e65;

pub struct WindowsKey {
    thread: Option<JoinHandle<()>>,
    id: u32,
}

impl WindowsKey {
    /// Posts `message` with wparam 1 to `target` for each press of the key alone.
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
}

impl Drop for WindowsKey {
    fn drop(&mut self) {
        // SAFETY: plain call.
        unsafe {
            let _ = PostThreadMessageW(self.id, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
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

extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: for HC_ACTION Windows passes a valid KBDLLHOOKSTRUCT.
    unsafe {
        if code == HC_ACTION as i32 {
            let info = &*(lparam.0 as *const KBDLLHOOKSTRUCT);
            let own = info.dwExtraInfo == OWN;
            let pressed = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let vk = VIRTUAL_KEY(info.vkCode as u16);
            let windows = vk == VK_LWIN || vk == VK_RWIN;
            if own {
                // Falls through to the next hook.
            } else if !windows && pressed {
                ALONE.store(false, Relaxed);
            } else if windows && pressed {
                // Key repeat sends more presses. Only the first may arm.
                if GetAsyncKeyState(i32::from(vk.0)) >= 0 {
                    ALONE.store(true, Relaxed);
                }
            } else if windows && ALONE.swap(false, Relaxed) {
                // The real release is replaced, so that the mask is certain to come before it.
                let sent = SendInput(&[key(MASK, false), key(MASK, true), key(vk, true)], size_of::<INPUT>() as i32);
                if sent == 3 {
                    let _ = PostMessageW(Some(HWND(TARGET.load(Relaxed) as _)), MESSAGE.load(Relaxed), WPARAM(1), LPARAM(0));
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, wparam, lparam)
    }
}
