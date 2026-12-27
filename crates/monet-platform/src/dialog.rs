//! The file dialog of Windows.

use std::path::PathBuf;

use windows::{
    Win32::{
        Foundation::HWND,
        System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
        UI::Shell::{
            Common::COMDLG_FILTERSPEC, FILEOPENDIALOGOPTIONS, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog,
            IFileOpenDialog, SIGDN_FILESYSPATH,
        },
    },
    core::{HSTRING, PCWSTR},
};

/// Lets the user pick a file. Blocks until the dialog closes, so call it on a thread of its own.
/// `kinds` is a pattern such as `*.csv;*.txt`.
pub fn open_file(owner: isize, title: &str, kind: &str, kinds: &str) -> Option<PathBuf> {
    let (kind, kinds) = (HSTRING::from(kind), HSTRING::from(kinds));
    let filter = COMDLG_FILTERSPEC { pszName: PCWSTR(kind.as_ptr()), pszSpec: PCWSTR(kinds.as_ptr()) };
    ask(owner, title, FOS_FILEMUSTEXIST, &[filter])
}

/// Lets the user pick a folder. Blocks as [`open_file`] does.
pub fn open_folder(owner: isize, title: &str) -> Option<PathBuf> {
    ask(owner, title, FOS_PICKFOLDERS, &[])
}

fn ask(owner: isize, title: &str, options: FILEOPENDIALOGOPTIONS, filters: &[COMDLG_FILTERSPEC]) -> Option<PathBuf> {
    let title = HSTRING::from(title);
    // SAFETY: the dialog needs an apartment thread, which this one becomes. The strings outlive the calls.
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let pick = || -> windows::core::Result<PathBuf> {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(dialog.GetOptions()? | FOS_FORCEFILESYSTEM | options)?;
            dialog.SetTitle(&title)?;
            if !filters.is_empty() {
                dialog.SetFileTypes(filters)?;
            }
            dialog.Show(Some(HWND(owner as _)))?;
            let path = crate::apps::take_string(dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH));
            path.map(PathBuf::from).ok_or_else(windows::core::Error::empty)
        };
        let path = pick().ok();
        CoUninitialize();
        path
    }
}
