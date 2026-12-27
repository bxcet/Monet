//! Copying, moving, renaming and deleting, all by the copy engine of Windows (`IFileOperation`).
//!
//! It brings what must not be reinvented with the files of other people: the recycle bin, questions about conflicts,
//! pause and cancel, administrator prompts, cloud files, locked files. Nothing here touches a file in any other way.

use std::{
    cell::RefCell,
    ffi::OsStr,
    path::{Path, PathBuf},
    rc::Rc,
};

use windows::{
    Win32::{
        Foundation::{E_FAIL, E_INVALIDARG, HWND},
        Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY,
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, IBindCtx},
            Ole::{OleInitialize, OleUninitialize},
            SystemServices::SFGAO_FOLDER,
        },
        UI::{
            Shell::*,
            WindowsAndMessaging::{IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_SETFOREGROUND, MB_YESNO, MessageBoxW},
        },
    },
    core::{Error, HRESULT, HSTRING, PCWSTR, Ref, Result, implement, w},
};

use crate::{
    apps::{Com, take_string},
    archive, lists,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Copy {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    Move {
        from: Vec<PathBuf>,
        to: PathBuf,
    },
    /// Into the recycle bin. Windows asks first when something is too large for it or on a drive without one.
    Recycle(Vec<PathBuf>),
    /// Windows always asks before it does this.
    Delete(Vec<PathBuf>),
    Rename {
        path: PathBuf,
        name: String,
    },
    /// Out of an archive: these things in it, or everything. Into a new folder with this name, or directly into `to`.
    Extract {
        archive: PathBuf,
        items: Vec<PathBuf>,
        to: PathBuf,
        folder: Option<String>,
    },
    /// Out of the Recycle Bin, to where each one was. The paths are those under which they are kept.
    Restore(Vec<PathBuf>),
    /// Out of the Recycle Bin for good. Windows does not ask before that, so [`start`] does.
    Purge(Vec<PathBuf>),
    /// Each path with its new name. Nothing happens when one of the names is taken.
    RenameAll(Vec<(PathBuf, String)>),
    /// Gets a number when the name is taken.
    NewFolder {
        parent: PathBuf,
        name: String,
    },
    /// Puts each one back from where it is now to where it was.
    Undo(Vec<Moved>),
}

/// Something that Windows really did, as it reported it.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    /// Files and folders that are at a new place now.
    pub made: Vec<PathBuf>,
    /// What can be undone safely: only moving and renaming.
    pub undo: Vec<Moved>,
    pub error: Option<String>,
}

/// How many things are in the Recycle Bin, on all drives together.
pub fn bin_count() -> u64 {
    let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: plain query with a live pointer.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }.map_or(0, |()| info.i64NumItems.max(0) as u64)
}

/// Tells a window with a message whenever something happens to the Recycle Bin.
pub struct BinWatch(u32);

impl BinWatch {
    pub fn start(window: isize, message: u32) -> Option<Self> {
        // SAFETY: Windows copies the list, which is freed afterwards.
        unsafe {
            let list = SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, 0, None).ok()?;
            let entry = SHChangeNotifyEntry { pidl: list, fRecursive: true.into() };
            let sources = SHCNRF_ShellLevel | SHCNRF_InterruptLevel;
            let id = SHChangeNotifyRegister(HWND(window as _), sources, SHCNE_ALLEVENTS.0 as i32, message, 1, &entry);
            CoTaskMemFree(Some(list.cast()));
            (id != 0).then_some(Self(id))
        }
    }
}

impl Drop for BinWatch {
    fn drop(&mut self) {
        // SAFETY: registered once.
        let _ = unsafe { SHChangeNotifyDeregister(self.0) };
    }
}

/// Empties the Recycle Bin. Windows asks before. Returns when it is done, so call it on a thread of its own.
pub fn empty_bin(owner: isize) {
    let _com = Com::init();
    // SAFETY: plain call. An empty name stands for all drives.
    let _ = unsafe { SHEmptyRecycleBinW(Some(HWND(owner as _)), PCWSTR::null(), 0) };
}

/// Runs on a thread of its own and calls `done` there. Windows shows its own progress and questions in front of `owner`.
pub fn start(owner: isize, op: Op, done: impl FnOnce(Outcome) + Send + 'static) {
    std::thread::spawn(move || {
        // SAFETY: the first COM call on this thread, balanced below.
        let ole = unsafe { OleInitialize(None) };
        let outcome = perform(owner, &op);
        if ole.is_ok() {
            // SAFETY: matches the successful call.
            unsafe { OleUninitialize() };
        }
        done(outcome);
    });
}

const CANCELLED: HRESULT = HRESULT(0x8007_04C7_u32 as i32);

/// Everything but a clear yes is a no.
fn may_purge(owner: isize, chosen: &[(IShellItem2, PathBuf)]) -> bool {
    let what = match chosen {
        [(one, _)] => lists::old_name(one).unwrap_or_else(|| "this item".into()),
        all => format!("these {} items", all.len()),
    };
    let words = HSTRING::from(format!("Delete {what} for good?\n\nThis cannot be undone."));
    let style = MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2 | MB_SETFOREGROUND;
    // SAFETY: the texts outlive the call.
    unsafe { MessageBoxW(Some(HWND(owner as _)), &words, w!("Monet Files"), style) == IDYES }
}

fn perform(owner: isize, op: &Op) -> Outcome {
    let report = Rc::new(RefCell::new(Outcome::default()));
    if let Err(error) = run(owner, op, &report) {
        // The user said no, which is not worth a message.
        const BY_ENGINE: HRESULT = HRESULT(0x8027_0000_u32 as i32);
        if ![CANCELLED, BY_ENGINE].contains(&error.code()) {
            report.borrow_mut().error = Some(error.message().trim().to_owned());
        }
    }
    report.take()
}

fn item(path: &Path) -> Result<IShellItem> {
    // SAFETY: the name outlives the call.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None::<&IBindCtx>) }
}

fn run(owner: isize, op: &Op, report: &Rc<RefCell<Outcome>>) -> Result<()> {
    // SAFETY: plain COM calls; names and items outlive them.
    unsafe {
        let engine: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let mut flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOFX_ADDUNDORECORD | FOFX_SHOWELEVATIONPROMPT;
        match op {
            Op::Recycle(_) => flags = flags | FOFX_RECYCLEONDELETE | FOF_WANTNUKEWARNING,
            Op::Restore(_) => flags = FOF_NOCONFIRMMKDIR | FOFX_SHOWELEVATIONPROMPT,
            Op::Delete(_) | Op::Purge(_) => flags = FOF_WANTNUKEWARNING | FOFX_SHOWELEVATIONPROMPT,
            // A copy next to the original gets a new name, as in Explorer.
            Op::Copy { from, to } if from.iter().any(|f| f.parent().is_some_and(|p| same_path(p, to))) => flags |= FOF_RENAMEONCOLLISION,
            _ => {}
        }
        engine.SetOperationFlags(flags)?;
        if owner != 0 {
            engine.SetOwnerWindow(HWND(owner as _))?;
        }
        let sink: IFileOperationProgressSink = Sink(report.clone()).into();
        let cookie = engine.Advise(&sink)?;
        let none = None::<&IFileOperationProgressSink>;
        // Items that are gone are left out. The rest is still worth doing.
        let mut missing = None;
        let mut made_folder = None;
        // Where files of an archive may be, also when Windows was stopped and did not report them.
        let mut unpacked = vec![];
        let mut each = |paths: &[PathBuf], add: &dyn Fn(&IShellItem) -> Result<()>| -> Result<usize> {
            let mut count = 0;
            for path in paths {
                match item(path) {
                    Ok(i) => {
                        add(&i)?;
                        count += 1;
                    }
                    Err(e) => missing = Some(e),
                }
            }
            Ok(count)
        };
        let count = match op {
            Op::Copy { from, to } => {
                let to = item(to)?;
                each(from, &|i| engine.CopyItem(i, &to, PCWSTR::null(), none))?
            }
            Op::Move { from, to } => {
                let folder = item(to)?;
                // Moving something to where it is would only bring up a question.
                let from: Vec<PathBuf> = from.iter().filter(|f| !f.parent().is_some_and(|p| same_path(p, to))).cloned().collect();
                each(&from, &|i| engine.MoveItem(i, &folder, PCWSTR::null(), none))?
            }
            Op::Recycle(paths) | Op::Delete(paths) => each(paths, &|i| engine.DeleteItem(i, none))?,
            Op::Rename { path, name } => {
                let name = HSTRING::from(name);
                each(std::slice::from_ref(path), &|i| engine.RenameItem(i, &name, none))?
            }
            Op::Extract { archive, items, to, folder } => {
                let found = match &items[..] {
                    [] => archive::items(archive)?,
                    some => some.iter().map(|p| item(p)).collect::<Result<Vec<_>>>()?,
                };
                match (folder, &found[..]) {
                    (_, []) => return Err(Error::new(E_INVALIDARG, "This archive is empty")),
                    // Often everything is in one folder already. Another one around it would help nobody.
                    (Some(_), [one]) if items.is_empty() && one.GetAttributes(SFGAO_FOLDER).is_ok_and(|a| a.0 != 0) => {
                        let name = take_string(one.GetDisplayName(SIGDN_PARENTRELATIVEPARSING)).unwrap_or_default();
                        let name = free_name(to, &name);
                        engine.CopyItem(one, &item(to)?, &HSTRING::from(&name), none)?;
                        unpacked.push(to.join(name));
                    }
                    (Some(name), _) => {
                        let new = to.join(free_name(to, name));
                        std::fs::create_dir(&new).map_err(|e| Error::new(E_FAIL, e.to_string()))?;
                        let target = item(&new)?;
                        for i in &found {
                            engine.CopyItem(i, &target, PCWSTR::null(), none)?;
                        }
                        unpacked.push(new.clone());
                        made_folder = Some(new);
                    }
                    (None, _) => {
                        let target = item(to)?;
                        for i in &found {
                            engine.CopyItem(i, &target, PCWSTR::null(), none)?;
                        }
                    }
                }
                found.len()
            }
            Op::Restore(paths) | Op::Purge(paths) => {
                // The things of the Recycle Bin itself, so that it notices.
                let chosen: Vec<_> = lists::bin_items()?.into_iter().filter(|(_, p)| paths.contains(p)).collect();
                if matches!(op, Op::Purge(_)) && !chosen.is_empty() && !may_purge(owner, &chosen) {
                    return Err(Error::from_hresult(CANCELLED));
                }
                for (i, _) in &chosen {
                    if matches!(op, Op::Purge(_)) {
                        engine.DeleteItem(i, none)?;
                        continue;
                    }
                    let (Some(folder), Some(name)) = (lists::origin(i), lists::old_name(i)) else {
                        return Err(Error::new(E_FAIL, "Windows does not know where this was"));
                    };
                    // Its folder may have been deleted as well.
                    std::fs::create_dir_all(&folder).map_err(|e| Error::new(E_FAIL, format!("{folder}: {e}")))?;
                    engine.MoveItem(i, &item(Path::new(&folder))?, &HSTRING::from(name), none)?;
                }
                chosen.len()
            }
            Op::RenameAll(all) => {
                let taken = |(path, name): &&(PathBuf, String)| {
                    let to = path.with_file_name(name);
                    !same_path(&to, path) && std::fs::symlink_metadata(to).is_ok()
                };
                if let Some((_, name)) = all.iter().find(taken) {
                    return Err(Error::new(E_INVALIDARG, format!("Nothing was renamed: there is a {name} already")));
                }
                let mut count = 0;
                for (path, name) in all {
                    let name = HSTRING::from(name);
                    count += each(std::slice::from_ref(path), &|i| engine.RenameItem(i, &name, none))?;
                }
                count
            }
            Op::NewFolder { parent, name } => {
                let name = free_name(parent, name);
                engine.NewItem(&item(parent)?, FILE_ATTRIBUTE_DIRECTORY.0, &HSTRING::from(name), PCWSTR::null(), none)?;
                1
            }
            Op::Undo(moves) => {
                let mut count = 0;
                for m in moves {
                    let (Some(parent), Some(name)) = (m.from.parent(), m.from.file_name()) else { continue };
                    // Something else is there now. It must not be in danger.
                    if m.from.exists() && !same_path(&m.from, &m.to) {
                        continue;
                    }
                    let Ok(i) = item(&m.to) else { continue };
                    if m.to.parent() == Some(parent) {
                        engine.RenameItem(&i, &HSTRING::from(name), none)?;
                    } else {
                        // Its folder comes back as a whole with one of the other moves.
                        let Ok(folder) = item(parent) else { continue };
                        engine.MoveItem(&i, &folder, &HSTRING::from(name), none)?;
                    }
                    count += 1;
                }
                count
            }
        };
        // What Windows puts into a folder that was there before cannot be told from what that one held, and a file that was
        // replaced is not there any more. Neither can be undone.
        let mut there: Vec<PathBuf> = match op {
            Op::Move { from, to } => from.iter().filter_map(|f| Some(to.join(f.file_name()?))).collect(),
            Op::Rename { path, name } => vec![path.with_file_name(name)].into_iter().filter(|p| !same_path(p, path)).collect(),
            _ => vec![],
        };
        there.retain(|p| std::fs::symlink_metadata(p).is_ok());
        let result = if count == 0 { missing.map_or(Ok(()), Err) } else { engine.PerformOperations() };
        let _ = engine.Unadvise(cookie);
        if let Op::Extract { archive, .. } = op {
            unpacked.extend(report.borrow().made.iter().cloned());
            archive::pass_on_mark(archive, &unpacked);
        }
        if let Some(folder) = made_folder {
            // Does nothing when something is in it.
            if std::fs::remove_dir(&folder).is_err() {
                report.borrow_mut().made.insert(0, folder);
            }
        }
        report.borrow_mut().undo.retain(|m| !there.iter().any(|t| is_in(&m.to, t)));
        result
    }
}

/// Windows does not tell capital letters from small ones, and people type paths as they like.
pub fn same_path(a: &Path, b: &Path) -> bool {
    a == b || a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

/// `path` is `folder` or something in it.
fn is_in(path: &Path, folder: &Path) -> bool {
    path.ancestors().any(|a| same_path(a, folder))
}

/// Notes what Windows did.
#[implement(IFileOperationProgressSink)]
struct Sink(Rc<RefCell<Outcome>>);

fn path_of(item: Ref<IShellItem>) -> Option<PathBuf> {
    // SAFETY: the string is freed by `take_string`.
    take_string(unsafe { item.as_ref()?.GetDisplayName(SIGDN_FILESYSPATH) }).map(PathBuf::from)
}

impl Sink {
    fn note(&self, result: HRESULT, from: Option<PathBuf>, to: Ref<IShellItem>) {
        // Skipped files report success with a code of their own and have no new place.
        if let (true, Some(to)) = (result.is_ok(), path_of(to)) {
            let mut report = self.0.borrow_mut();
            if let Some(from) = from {
                report.undo.push(Moved { from, to: to.clone() });
            }
            report.made.push(to);
        }
    }
}

impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }
    fn FinishOperations(&self, _: HRESULT) -> Result<()> {
        Ok(())
    }
    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostRenameItem(&self, _: u32, from: Ref<IShellItem>, _: &PCWSTR, result: HRESULT, to: Ref<IShellItem>) -> Result<()> {
        self.note(result, path_of(from), to);
        Ok(())
    }
    fn PreMoveItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostMoveItem(
        &self,
        _: u32,
        from: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        result: HRESULT,
        to: Ref<IShellItem>,
    ) -> Result<()> {
        self.note(result, path_of(from), to);
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR, result: HRESULT, to: Ref<IShellItem>) -> Result<()> {
        self.note(result, None, to);
        Ok(())
    }
    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, _: Ref<IShellItem>, _: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }
    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR, _: &PCWSTR, _: u32, result: HRESULT, new: Ref<IShellItem>) -> Result<()> {
        self.note(result, None, new);
        Ok(())
    }
    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }
    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }
    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }
    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}

/// A name that is free in the folder: "New folder", "New folder (2)".
pub fn free_name(folder: &Path, wanted: &str) -> String {
    let free = |name: &str| std::fs::symlink_metadata(folder.join(name)).is_err();
    if free(wanted) {
        return wanted.to_owned();
    }
    (2..).map(|i| format!("{wanted} ({i})")).find(|n| free(n)).unwrap_or_default()
}

/// What is wrong with a new name, before Windows is asked.
pub fn name_problem(name: &str) -> Option<&'static str> {
    if name.trim().is_empty() {
        return Some("A name is needed");
    }
    if name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|']) || name.contains(|c: char| (c as u32) < 32) {
        return Some("A name cannot contain \\ / : * ? \" < > |");
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let numbered = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'));
    if ["CON", "PRN", "AUX", "NUL"].contains(&&*stem) || numbered("COM") || numbered("LPT") {
        return Some("Windows keeps this name for itself");
    }
    // Windows would cut these off without a word.
    (name.ends_with('.') || name.ends_with(' ')).then_some("A name cannot end with a dot or a space")
}

/// Length of the part that is selected when renaming: without the extension of a file.
pub fn stem_len(name: &OsStr, is_folder: bool) -> usize {
    let text = name.to_string_lossy();
    if is_folder { text.len() } else { text.rfind('.').filter(|i| *i > 0).unwrap_or(text.len()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_windows_would_not_take() {
        for bad in ["", "  ", "a/b", "a:b", "a\u{1}", "CON", "nul.txt", "com1", "LPT9.x", "a.", "a "] {
            assert!(name_problem(bad).is_some(), "{bad:?}");
        }
        for good in ["a", ".git", "com10", "com", "console", "ä b.txt", "a..b", " a"] {
            assert_eq!(name_problem(good), None, "{good:?}");
        }
        assert_eq!((stem_len("a.tar.gz".as_ref(), false), stem_len("v1.2".as_ref(), true), stem_len(".git".as_ref(), false)), (5, 4, 4));
    }

    #[test]
    fn what_is_in_a_folder() {
        let is_in = |a: &str, b: &str| is_in(Path::new(a), Path::new(b));
        assert!(is_in(r"C:\A\b", r"c:\a") && is_in(r"C:\a", r"C:\A") && !is_in(r"C:\ab", r"C:\a") && !is_in(r"C:\", r"C:\a"));
    }

    fn silent(kept: &Path) {
        let kept = kept.to_owned();
        let work = move || {
            // SAFETY: plain COM calls on a thread of its own.
            unsafe {
                OleInitialize(None).unwrap();
                let engine: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL).unwrap();
                engine.SetOperationFlags(FOF_NOCONFIRMATION | FOF_SILENT).unwrap();
                let (i, _) = lists::bin_items().unwrap().into_iter().find(|(_, p)| *p == kept).unwrap();
                engine.DeleteItem(&i, None::<&IFileOperationProgressSink>).unwrap();
                engine.PerformOperations().unwrap();
            }
        };
        std::thread::spawn(work).join().unwrap();
    }

    /// In a folder of its own. Uses the real copy engine.
    #[test]
    fn copy_move_rename_and_undo() {
        // The temporary folder can come in its short form, while Windows reports the long one.
        let temp = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let temp = PathBuf::from(temp.to_string_lossy().trim_start_matches(r"\\?\"));
        let base = temp.join(format!("monet file operations {}", std::process::id()));
        let (a, b) = (base.join("a"), base.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        std::fs::write(a.join("one.txt"), "one").unwrap();
        let run = |op: Op| {
            std::thread::spawn(move || {
                // SAFETY: the first COM call on this thread, balanced below.
                unsafe { OleInitialize(None) }.unwrap();
                let outcome = perform(0, &op);
                // SAFETY: matches the call above.
                unsafe { OleUninitialize() };
                outcome
            })
            .join()
            .unwrap()
        };
        let read = |p: &Path| std::fs::read_to_string(p).ok();

        let done = run(Op::Copy { from: vec![a.join("one.txt")], to: b.clone() });
        assert_eq!((done.error, done.made, done.undo), (None, vec![b.join("one.txt")], vec![]));
        assert_eq!((read(&a.join("one.txt")), read(&b.join("one.txt"))), (Some("one".into()), Some("one".into())));

        // Next to itself it gets a new name and nothing is replaced.
        let done = run(Op::Copy { from: vec![a.join("one.txt")], to: a.clone() });
        assert!(done.made.len() == 1 && done.made[0] != a.join("one.txt") && read(&done.made[0]).is_some());
        std::fs::remove_file(&done.made[0]).unwrap();

        let done = run(Op::Rename { path: a.join("one.txt"), name: "zwei ü.txt".into() });
        assert_eq!(done.undo, [Moved { from: a.join("one.txt"), to: a.join("zwei ü.txt") }]);
        assert_eq!(run(Op::Undo(done.undo)).error, None);
        assert!(read(&a.join("one.txt")).is_some() && !a.join("zwei ü.txt").exists());

        std::fs::write(a.join("two.txt"), "two").unwrap();
        let all = |x: &str, y: &str| Op::RenameAll(vec![(a.join("one.txt"), x.into()), (a.join("two.txt"), y.into())]);
        // One of the names is taken, so none changes.
        assert!(run(all("1.txt", "one.txt")).error.is_some());
        assert!(a.join("one.txt").exists() && !a.join("1.txt").exists());
        let done = run(all("1.txt", "2.txt"));
        assert_eq!((done.error, done.undo.len(), read(&a.join("2.txt"))), (None, 2, Some("two".into())));
        assert_eq!(run(Op::Undo(done.undo)).error, None);
        assert!(a.join("one.txt").exists() && read(&a.join("two.txt")).is_some());
        std::fs::remove_file(a.join("two.txt")).unwrap();

        std::fs::create_dir(a.join("folder")).unwrap();
        std::fs::write(a.join("folder").join("in.txt"), "in").unwrap();
        let done = run(Op::Move { from: vec![a.join("folder"), a.join("not there")], to: b.clone() });
        assert_eq!((done.error, done.made), (None, vec![b.join("folder")]));
        // Something new is where the folder was: undoing must not touch either.
        std::fs::write(a.join("folder"), "new").unwrap();
        run(Op::Undo(done.undo.clone()));
        assert!(read(&a.join("folder")).as_deref() == Some("new") && b.join("folder").join("in.txt").exists());
        std::fs::remove_file(a.join("folder")).unwrap();
        run(Op::Undo(done.undo));
        assert!(a.join("folder").join("in.txt").exists() && !b.join("folder").exists());

        // Into the Recycle Bin and back, together with its folder. Only what was made here is touched.
        let lost = a.join("lost");
        std::fs::create_dir(&lost).unwrap();
        std::fs::write(lost.join("ж.monet.txt"), "back").unwrap();
        std::fs::write(lost.join("for good.txt"), "x").unwrap();
        assert_eq!(run(Op::Recycle(vec![lost.join("ж.monet.txt"), lost.join("for good.txt")])).error, None);
        std::fs::remove_dir(&lost).unwrap();
        let mine =
            || lists::bin().unwrap().into_iter().filter(|l| l.origin.as_deref().is_some_and(|o| Path::new(o) == lost)).collect::<Vec<_>>();
        let find = |name: &str| mine().into_iter().find(|l| l.name == name).unwrap().path;
        assert_eq!(mine().len(), 2);
        let kept = find("ж.monet.txt");
        let done = run(Op::Restore(vec![kept.clone()]));
        assert_eq!((done.error, read(&lost.join("ж.monet.txt"))), (None, Some("back".into())));
        assert!(mine().len() == 1 && !kept.exists(), "it is not in the bin any more");
        // What `Purge` does without the question of Windows.
        let kept = find("for good.txt");
        silent(&kept);
        assert!(mine().is_empty() && !kept.exists());

        // Packed and unpacked again, with names that not every program can write.
        let from = a.join("日本 ж");
        std::fs::create_dir_all(from.join("empty")).unwrap();
        std::fs::write(from.join("ü [1].txt"), "in it").unwrap();
        std::fs::write(a.join("@beside.txt"), "x".repeat(100_000)).unwrap();
        let zip = b.join("new.zip");
        let go = std::sync::atomic::AtomicBool::new(false);
        archive::pack(&[from.clone(), a.join("@beside.txt")], &zip, &go).unwrap();
        assert!(std::fs::metadata(&zip).unwrap().len() < 5_000 && archive::pack(&[from], &zip, &go).is_err() && zip.exists());
        std::fs::write(b.join("new.zip:Zone.Identifier"), "[ZoneTransfer]\r\nZoneId=3").unwrap();
        assert_eq!(archive::around(&zip.join("日本 ж")), Some(zip.clone()));
        let out = |items: Vec<PathBuf>, folder: Option<&str>| {
            run(Op::Extract { archive: zip.clone(), items, to: b.clone(), folder: folder.map(Into::into) })
        };
        let done = out(vec![], Some("new"));
        assert_eq!((done.error, &done.made[0]), (None, &b.join("new")));
        let file = b.join("new").join("日本 ж").join("ü [1].txt");
        assert_eq!((read(&file), b.join("new").join("日本 ж").join("empty").is_dir()), (Some("in it".into()), true));
        assert!(read(&PathBuf::from(format!("{}:Zone.Identifier", file.display()))).unwrap().contains("ZoneId=3"), "Windows still warns");
        assert_eq!(out(vec![], Some("new")).made[0], b.join("new (2)"), "nothing is replaced");
        let done = out(vec![zip.join("日本 ж").join("ü [1].txt")], None);
        assert_eq!((done.error, done.made), (None, vec![b.join("ü [1].txt")]));
        let stopped = std::sync::atomic::AtomicBool::new(true);
        assert!(archive::pack(&[a.join("@beside.txt")], &b.join("no.zip"), &stopped).is_err() && !b.join("no.zip").exists());
        std::fs::write(b.join("bad.zip"), "no archive").unwrap();
        let bad = run(Op::Extract { archive: b.join("bad.zip"), items: vec![], to: b.clone(), folder: Some("bad".into()) });
        assert!(bad.error.is_some() && !b.join("bad").exists());

        assert_eq!(free_name(&a, "folder"), "folder (2)");
        let done = run(Op::NewFolder { parent: a.clone(), name: "folder".into() });
        assert_eq!((done.error, done.made), (None, vec![a.join("folder (2)")]));
        assert!(run(Op::Rename { path: a.join("gone"), name: "x".into() }).error.is_some());

        // Nothing happens when something is moved to where it is.
        assert_eq!(run(Op::Move { from: vec![a.join("one.txt")], to: a.clone() }), Outcome::default());
        // Into a folder of the same name: both become one, which cannot be taken apart again.
        std::fs::create_dir_all(a.join("box")).unwrap();
        std::fs::create_dir_all(b.join("box")).unwrap();
        std::fs::write(a.join("box").join("new.txt"), "new").unwrap();
        std::fs::write(a.join("alone.txt"), "alone").unwrap();
        std::fs::write(b.join("box").join("old.txt"), "old").unwrap();
        let done = run(Op::Move { from: vec![a.join("box"), a.join("alone.txt")], to: b.clone() });
        assert!(b.join("box").join("new.txt").exists() && b.join("box").join("old.txt").exists());
        assert_eq!(done.undo, [Moved { from: a.join("alone.txt"), to: b.join("alone.txt") }]);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
