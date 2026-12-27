//! Who a window or a shortcut belongs to, for the taskbar (AppUserModelID). Needs COM on the calling thread.

use windows::{
    Win32::{
        Foundation::{HWND, PROPERTYKEY},
        Storage::EnhancedStorage::{
            PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand, PKEY_AppUserModel_RelaunchDisplayNameResource,
            PKEY_AppUserModel_RelaunchIconResource,
        },
        System::Com::StructuredStorage::PROPVARIANT,
        UI::Shell::{
            IShellLinkW,
            PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
        },
    },
    core::{Interface, Result},
};

fn put(store: &IPropertyStore, key: &PROPERTYKEY, value: &str) -> Result<()> {
    // SAFETY: the store copies the value.
    unsafe { store.SetValue(key, &PROPVARIANT::from(value)) }
}

/// Also says how the program is started, for a window that somebody pins to the Windows taskbar.
pub fn set_window(window: isize, id: &str, name: &str, arguments: &str, icon: i32) -> Result<()> {
    // SAFETY: a window of this process.
    let store: IPropertyStore = unsafe { SHGetPropertyStoreForWindow(HWND(window as _))? };
    if let Ok(exe) = std::env::current_exe() {
        let exe = exe.display();
        put(&store, &PKEY_AppUserModel_RelaunchCommand, &format!("\"{exe}\" {arguments}"))?;
        put(&store, &PKEY_AppUserModel_RelaunchDisplayNameResource, name)?;
        put(&store, &PKEY_AppUserModel_RelaunchIconResource, &format!("{exe},-{icon}"))?;
    }
    // Last, because Windows reads the others when this one changes.
    put(&store, &PKEY_AppUserModel_ID, id)
}

/// Before the shortcut is saved.
pub fn set_link(link: &IShellLinkW, id: &str) -> Result<()> {
    let store: IPropertyStore = link.cast()?;
    put(&store, &PKEY_AppUserModel_ID, id)?;
    // SAFETY: plain call.
    unsafe { store.Commit() }
}
