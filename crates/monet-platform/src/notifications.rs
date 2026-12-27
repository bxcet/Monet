//! The notifications in the notification centre of Windows.
//!
//! `UserNotificationListener` is the documented way to read them, and gives text only: no pictures, buttons or replies.
//! Its change event works for packaged programs only. But Windows writes an event to a log for each notification that it
//! delivers, and lets every program subscribe to that. What the log says is not read, it only gives the moment.
//!
//! A look at the list costs Windows about a second of processor time for forty notifications, so there is none without
//! a reason. Notifications that are removed in Windows itself stay here until the next look.

use std::{
    collections::HashMap,
    ffi::c_void,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use windows::{
    Foundation::TypedEventHandler,
    UI::Notifications::{
        KnownNotificationBindings,
        Management::{UserNotificationListener, UserNotificationListenerAccessStatus},
        NotificationKinds, ToastNotificationManager, ToastNotificationManagerForUser, ToastNotificationMode, UserNotification,
    },
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            EventLog::{
                EVT_HANDLE, EVT_SUBSCRIBE_NOTIFY_ACTION, EvtClose, EvtSubscribe, EvtSubscribeActionDeliver, EvtSubscribeToFutureEvents,
            },
            Threading::{CreateEventW, INFINITE, SetEvent, WaitForSingleObject},
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
    },
    core::{Result, w},
};

use crate::Wake;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    /// Not known yet.
    #[default]
    Unknown,
    Allowed,
    /// The user has to allow it in the privacy settings of Windows.
    Denied,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Notification {
    pub id: u32,
    /// AppUserModelID. Empty, like the name, for programs that Windows does not know.
    pub app: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    /// UTC in seconds.
    pub at: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NotificationState {
    pub access: Access,
    /// The newest first.
    pub items: Vec<Notification>,
    /// Do Not Disturb is on, so Windows shows no banners, except for priority apps and alarms.
    pub quiet: bool,
}

struct Shared {
    state: Mutex<Arc<NotificationState>>,
    /// Notifications to remove. Locked after `state` where both are needed.
    orders: Mutex<Vec<u32>>,
    /// Signalled for a new order, a look at the list, or the end.
    event: HANDLE,
    stop: AtomicBool,
}

// SAFETY: an event handle can be used from every thread.
unsafe impl Send for Shared {}
// SAFETY: as above.
unsafe impl Sync for Shared {}

impl Shared {
    fn state(&self) -> MutexGuard<'_, Arc<NotificationState>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn orders(&self) -> MutexGuard<'_, Vec<u32>> {
        self.orders.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn signal(&self) {
        // SAFETY: the handle lives as long as `self`.
        let _ = unsafe { SetEvent(self.event) };
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: closed once, when nobody uses it any more.
        let _ = unsafe { CloseHandle(self.event) };
    }
}

pub struct NotificationService(Arc<Shared>);

impl NotificationService {
    pub fn start(wake: Wake) -> Option<Self> {
        // SAFETY: an unnamed event that resets itself.
        let event = unsafe { CreateEventW(None, false, false, None) }.ok()?;
        let shared = Arc::new(Shared { state: Mutex::default(), orders: Mutex::default(), event, stop: AtomicBool::new(false) });
        let own = shared.clone();
        std::thread::spawn(move || run(&own, &wake));
        Some(Self(shared))
    }

    pub fn state(&self) -> Arc<NotificationState> {
        self.0.state().clone()
    }

    pub fn refresh(&self) {
        self.0.signal();
    }

    /// Takes notifications out of Windows as well. They are gone from the state at once. There is no way to clear
    /// everything, because that would include some that arrived a moment ago and that nobody has seen.
    pub fn remove(&self, ids: Vec<u32>) {
        let stays = |n: &Notification| !ids.contains(&n.id);
        // Both at once, so that a look that ends now does not bring the old list back.
        let mut state = self.0.state();
        let mut new = (**state).clone();
        new.items.retain(stays);
        *state = Arc::new(new);
        self.0.orders().extend(ids);
        drop(state);
        self.0.signal();
    }
}

impl Drop for NotificationService {
    fn drop(&mut self) {
        // Not joined: a look at the list takes a while.
        self.0.stop.store(true, Ordering::Release);
        self.0.signal();
    }
}

/// Windows needs a moment from the event to the list, and notifications often come in groups.
const SETTLE: Duration = Duration::from_millis(150);

fn run(shared: &Arc<Shared>, wake: &Wake) {
    // SAFETY: first COM call on this thread, balanced below.
    let apartment = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    match UserNotificationListener::Current() {
        Ok(listener) => watch(shared, wake, &listener),
        Err(error) => {
            monet_recovery::log(&format!("notifications cannot be read: {error}"));
            *shared.state() = Arc::new(NotificationState { access: Access::Denied, ..Default::default() });
            wake();
        }
    }
    if apartment.is_ok() {
        // SAFETY: matches the successful `RoInitialize`.
        unsafe { RoUninitialize() };
    }
}

fn watch(shared: &Arc<Shared>, wake: &Wake, listener: &UserNotificationListener) {
    let manager = ToastNotificationManager::GetDefault().ok();
    let events = shared.clone();
    let token = manager.as_ref().and_then(|m| {
        m.NotificationModeChanged(&TypedEventHandler::new(move |_, _| {
            events.signal();
            Ok(())
        }))
        .ok()
    });
    let subscription = Subscription::new(shared.event);
    if subscription.is_none() {
        monet_recovery::log("no events about new notifications: they show up when the panel is opened");
    }
    let mut known = HashMap::new();
    while !shared.stop.load(Ordering::Acquire) {
        let orders = std::mem::take(&mut *shared.orders());
        for id in orders {
            let _ = listener.RemoveNotification(id);
        }
        // After a failed look the old list stays. An empty one would make everything new again the next time.
        if let Some(new) = look(listener, manager.as_ref(), &mut known) {
            let mut state = shared.state();
            // An order that came in between knows better than this list.
            if **state != new && shared.orders().is_empty() && !shared.stop.load(Ordering::Acquire) {
                *state = Arc::new(new);
                drop(state);
                wake();
            }
        }
        // What came during the look has signalled already, so nothing is missed.
        // SAFETY: the handle lives as long as `shared`.
        unsafe { WaitForSingleObject(shared.event, INFINITE) };
        std::thread::sleep(SETTLE);
    }
    drop(subscription);
    if let (Some(manager), Some(token)) = (&manager, token) {
        let _ = manager.RemoveNotificationModeChanged(token);
    }
}

/// `None` when Windows did not give the list.
fn look(
    listener: &UserNotificationListener,
    manager: Option<&ToastNotificationManagerForUser>,
    known: &mut HashMap<u32, Notification>,
) -> Option<NotificationState> {
    let quiet = manager.and_then(|m| m.NotificationMode().ok()).is_some_and(|m| m != ToastNotificationMode::Unrestricted);
    // Never asks for access: that would open a dialog of Windows out of nowhere.
    let access = match listener.GetAccessStatus() {
        Ok(UserNotificationListenerAccessStatus::Allowed) => Access::Allowed,
        _ => Access::Denied,
    };
    let list = || -> Result<Vec<Notification>> {
        let all = listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()?;
        let mut items = Vec::with_capacity(all.Size()? as usize);
        for n in all {
            let id = n.Id()?;
            items.push(known.get(&id).cloned().or_else(|| read(id, &n).ok()));
        }
        Ok(items.into_iter().flatten().collect())
    };
    let mut items = if access == Access::Allowed { list().ok()? } else { vec![] };
    items.sort_by_key(|n| std::cmp::Reverse((n.at, n.id)));
    *known = items.iter().map(|n| (n.id, n.clone())).collect();
    Some(NotificationState { access, items, quiet })
}

fn read(id: u32, n: &UserNotification) -> Result<Notification> {
    // Missing for programs without a proper registration.
    let info = n.AppInfo().ok();
    let app = info.as_ref().and_then(|i| i.AppUserModelId().ok()).unwrap_or_default().to_string();
    let app_name = info.and_then(|i| i.DisplayInfo().ok()?.DisplayName().ok()).unwrap_or_default().to_string();
    let texts = || -> Result<Vec<String>> {
        let binding = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
        binding.GetTextElements()?.into_iter().map(|t| Ok(t.Text()?.to_string())).collect()
    };
    let (title, body) = split(texts().unwrap_or_default());
    // 100 ns since 1601.
    let at = n.CreationTime()?.UniversalTime / 10_000_000 - 11_644_473_600;
    Ok(Notification { id, app, app_name, title, body, at })
}

/// The first line is the title. Programs can send very long texts.
fn split(texts: Vec<String>) -> (String, String) {
    let mut lines = texts.into_iter().map(|t| t.trim().chars().take(2000).collect::<String>()).filter(|t| !t.is_empty());
    let title = lines.next().unwrap_or_default();
    (title, lines.collect::<Vec<_>>().join("\n"))
}

/// Signals an event for each notification that Windows delivers.
struct Subscription(EVT_HANDLE);

impl Subscription {
    fn new(event: HANDLE) -> Option<Self> {
        unsafe extern "system" fn delivered(action: EVT_SUBSCRIBE_NOTIFY_ACTION, context: *const c_void, _: EVT_HANDLE) -> u32 {
            if action == EvtSubscribeActionDeliver {
                // SAFETY: the handle outlives the subscription.
                let _ = unsafe { SetEvent(HANDLE(context.cast_mut())) };
            }
            0
        }
        // "Toast with notification tracking id %1 is delivered". Reading the list writes other events to this log.
        let query = w!("*[System[(EventID=3153)]]");
        let channel = w!("Microsoft-Windows-PushNotification-Platform/Operational");
        // SAFETY: the names are constants, and the context is the value of a handle, not a pointer that is followed.
        let handle = unsafe {
            EvtSubscribe(None, None, channel, query, None, Some(event.0.cast_const()), Some(delivered), EvtSubscribeToFutureEvents.0)
        };
        handle.ok().map(Self)
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // SAFETY: closed once.
        let _ = unsafe { EvtClose(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_words_are_the_title() {
        let texts = |t: &[&str]| t.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>();
        assert_eq!(split(texts(&["", " Mail ", "a\nb", "  ", "c"])), ("Mail".into(), "a\nb\nc".into()));
        assert_eq!(split(vec![]), (String::new(), String::new()));
        assert_eq!(split(vec!["é".repeat(9000)]).0.chars().count(), 2000);
    }
}
