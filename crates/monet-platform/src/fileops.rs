//! Copying, moving, renaming and deleting, all by the copy engine of Windows (`IFileOperation`).
//!
//! It brings what must not be reinvented with the files of other people: the recycle bin, questions about conflicts,
//! pause and cancel, administrator prompts, cloud files, locked files. Only the marks of files ("read-only", "hidden") and the
//! note that one came from another computer are changed directly, which cannot lose anything.

use std::{
    cell::RefCell,
    collections::HashSet,
    ffi::OsStr,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
};

use windows::{
    Win32::{
        Foundation::{E_ABORT, E_FAIL, E_INVALIDARG, HWND},
        Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_FLAGS_AND_ATTRIBUTES, SetFileAttributesW},
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, IBindCtx},
            Ole::{OleInitialize, OleUninitialize},
            SystemServices::SFGAO_FOLDER,
        },
        UI::Shell::*,
    },
    core::{Error, HRESULT, HSTRING, PCWSTR, Ref, Result, implement},
};

use crate::{
    apps::take_string,
    archive,
    listing::{self, error_text},
    lists, props,
    talk::{self, Answer, Question, Talk},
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
    /// Into the recycle bin. Asks first when something is too large for it or on a drive without one.
    Recycle(Vec<PathBuf>),
    /// Always asks.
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
    /// Out of the Recycle Bin for good. Windows would not even ask.
    Purge(Vec<PathBuf>),
    EmptyBin,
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
    /// Everything that has another path now.
    pub moved: Vec<Moved>,
    pub error: Option<String>,
}

/// Marks of files that are to change. `None` leaves one as it is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Marks {
    /// Of files only, as in Windows: for a folder, of all files in it.
    pub read_only: Option<bool>,
    pub hidden: Option<bool>,
    pub indexed: Option<bool>,
}

/// Sets them, with `deep` also on everything in the folders. Links are not followed. Says how many did not work.
pub fn set_marks(files: &[PathBuf], marks: Marks, deep: bool) -> usize {
    /// Windows takes only these.
    const ALLOWED: u32 = 0x1 | 0x2 | 0x4 | 0x20 | 0x80 | 0x100 | 0x1000 | 0x2000;
    let mut failed = 0;
    let mut set = |path: &Path, bits: u32, folder: bool, all: bool| {
        let with = |bits: u32, bit: u32, on: Option<bool>| on.map_or(bits, |on| if on { bits | bit } else { bits & !bit });
        let mut new = with(bits, props::READ_ONLY, marks.read_only.filter(|_| !folder));
        if all {
            new = with(new, props::HIDDEN, marks.hidden);
            new = with(new, props::NOT_INDEXED, marks.indexed.map(|on| !on));
        }
        if new != bits {
            let new = FILE_FLAGS_AND_ATTRIBUTES(if new & ALLOWED == 0 { 0x80 } else { new & ALLOWED });
            // SAFETY: a null-terminated path.
            failed += usize::from(unsafe { SetFileAttributesW(&HSTRING::from(path), new) }.is_err());
        }
    };
    let (mut waiting, mut unread) = (vec![], 0);
    for file in files {
        match std::fs::symlink_metadata(file) {
            Ok(i) => {
                let folder = i.file_attributes() & 0x10 != 0;
                set(file, i.file_attributes(), folder, true);
                if folder && i.is_dir() && (deep || marks.read_only.is_some()) {
                    waiting.push(file.clone());
                }
            }
            Err(_) => unread += 1,
        }
    }
    while let Some(folder) = waiting.pop() {
        let result = listing::read(&folder, |e| {
            let path = folder.join(&e.name);
            set(&path, e.attributes, e.is_folder(), deep);
            if e.is_folder() && !e.is_link() {
                waiting.push(path);
            }
            true
        });
        unread += usize::from(result.is_err());
    }
    failed + unread
}

/// Forgets that a file came from another computer, as "Unblock" in Windows does.
pub fn unblock(file: &Path) -> std::io::Result<()> {
    std::fs::remove_file(props::zone(file))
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

/// Runs on a thread of its own and calls `done` there. Shows its progress and asks through `talk`.
pub fn start(owner: isize, op: Op, talk: Arc<Talk>, done: impl FnOnce(Outcome) + Send + 'static) {
    std::thread::spawn(move || {
        // SAFETY: the first COM call on this thread, balanced below.
        let ole = unsafe { OleInitialize(None) };
        let outcome = perform(owner, op, &talk);
        if ole.is_ok() {
            // SAFETY: matches the successful call.
            unsafe { OleUninitialize() };
        }
        done(outcome);
    });
}

const CANCELLED: HRESULT = HRESULT(0x8007_04C7_u32 as i32);

/// The user said no, which is not worth a message.
fn is_no(code: HRESULT) -> bool {
    [CANCELLED, COPYENGINE_E_USER_CANCELLED, E_ABORT].contains(&code)
}

fn perform(owner: isize, op: Op, talk: &Arc<Talk>) -> Outcome {
    let report = Rc::new(RefCell::new(Outcome::default()));
    let Some((mut op, flags)) = prepare(op, talk) else { return Outcome::default() };
    // Something in a folder can only go back when the folder is there again.
    let steps = if let Op::Undo(moves) = &op { steps(moves) } else { vec![] };
    loop {
        let failed = Rc::new(RefCell::new(vec![]));
        let result = if steps.is_empty() {
            run(owner, &op, flags, talk, &report, &failed)
        } else {
            let go = |step: &&Op| !talk.is_cancelled() && !matches!(step, Op::Undo(moves) if moves.is_empty());
            steps.iter().take_while(go).try_for_each(|step| run(owner, step, flags, talk, &report, &failed))
        };
        let failed = failed.take();
        if failed.is_empty() {
            if let Some(error) = result.err().filter(|e| !is_no(e.code())) {
                report.borrow_mut().error = Some(error.message().trim().to_owned());
            }
            break;
        }
        let paths: Vec<PathBuf> = failed.iter().map(|f| f.0.clone()).collect();
        let again = only(&op, &paths);
        let name = |p: &Path| p.file_name().map_or_else(|| p.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
        let items = failed.iter().map(|(p, code)| (name(p), error_text(*code))).collect();
        match (talk.ask(Question::Failed { items, again: again.is_some() }), again) {
            (Answer::Yes, Some(again)) if !talk.is_cancelled() => op = again,
            _ => break,
        }
    }
    let mut report = report.take();
    if let (Op::Undo(moves), None, false) = (&op, &report.error, talk.is_cancelled()) {
        let there = |p: &Path| std::fs::symlink_metadata(p).is_ok();
        let left = moves.iter().filter(|m| !there(&m.from) || !same_path(&m.from, &m.to) && there(&m.to)).count();
        if left > 0 {
            report.error = Some(format!("{left} of {} could not be put back: gone, or something else is there now", moves.len()));
        }
    }
    report
}

/// Moves in parts, so that none of one part has to do with the place of another one in it.
fn steps(moves: &[Moved]) -> Vec<Op> {
    let mut all: Vec<Vec<Moved>> = vec![vec![]];
    let mut places = HashSet::new();
    for m in moves {
        if [&m.from, &m.to].iter().any(|p| p.ancestors().any(|a| places.contains(&key(a)))) {
            places.clear();
            all.push(vec![]);
        }
        places.extend([key(&m.from), key(&m.to)]);
        all.last_mut().unwrap().push(m.clone());
    }
    all.into_iter().map(Op::Undo).collect()
}

/// The same for these paths. `None` when one of them lies deeper, because only its folder was chosen.
fn only(op: &Op, paths: &[PathBuf]) -> Option<Op> {
    let all = |from: &[PathBuf]| paths.iter().all(|p| from.iter().any(|f| same_path(f, p)));
    match op {
        Op::Copy { from, to } if all(from) => Some(Op::Copy { from: paths.to_vec(), to: to.clone() }),
        Op::Move { from, to } if all(from) => Some(Op::Move { from: paths.to_vec(), to: to.clone() }),
        Op::Recycle(from) if all(from) => Some(Op::Recycle(paths.to_vec())),
        Op::Delete(from) if all(from) => Some(Op::Delete(paths.to_vec())),
        Op::Rename { path, .. } if all(std::slice::from_ref(path)) => Some(op.clone()),
        _ => None,
    }
}

fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Without what lies in another one of them, because that goes along with it.
fn outermost(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let all: HashSet<String> = paths.iter().map(|p| key(p)).collect();
    paths.into_iter().filter(|p| !p.ancestors().skip(1).any(|a| all.contains(&key(a)))).collect()
}

/// Whether two of them have the same name. Then nothing may be replaced, or the second one would replace the first.
fn has_twins<'a>(mut names: impl Iterator<Item = &'a Path>) -> bool {
    let mut seen = HashSet::new();
    names.any(|n| !seen.insert(key(n)))
}

/// Asks what has to be asked before anything is touched. `None` when the answer was no.
fn prepare(op: Op, talk: &Talk) -> Option<(Op, FILEOPERATION_FLAGS)> {
    let nothing = FILEOPERATION_FLAGS(0);
    let op = match op {
        Op::Recycle(paths) => Op::Recycle(outermost(paths)),
        Op::Delete(paths) => Op::Delete(outermost(paths)),
        Op::Move { from, to } => Op::Move { from: outermost(from), to },
        op => op,
    };
    let one = |paths: &[PathBuf]| match paths {
        [one] => one.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        all => format!("{} items", all.len()),
    };
    match &op {
        Op::Delete(paths) => {
            return (talk.ask(Question::Delete { what: one(paths) }) == Answer::Yes).then_some((op, FOF_NOCONFIRMATION));
        }
        Op::Purge(paths) => {
            let what = match &paths[..] {
                // The name that it had, and not the one under which it is kept.
                [path] => lists::bin_items().ok().and_then(|all| lists::old_name(&all.iter().find(|i| i.1 == *path)?.0)),
                _ => None,
            };
            let what = what.unwrap_or_else(|| if paths.len() == 1 { "this item".into() } else { one(paths) });
            return (talk.ask(Question::Delete { what }) == Answer::Yes).then_some((op, FOF_NOCONFIRMATION));
        }
        Op::EmptyBin => {
            return (talk.ask(Question::Empty { count: bin_count() }) == Answer::Yes).then_some((op, nothing));
        }
        _ => {}
    }
    if let Op::Restore(paths) = &op {
        let chosen = lists::bin_items().unwrap_or_default().into_iter().filter(|(_, p)| paths.contains(p));
        let mut clash: Vec<(PathBuf, PathBuf)> =
            chosen.filter_map(|(i, kept)| Some((kept, Path::new(&lists::origin(&i)?).join(lists::old_name(&i)?)))).collect();
        if has_twins(clash.iter().map(|c| &*c.1)) {
            return Some((op, FOF_RENAMEONCOLLISION));
        }
        clash.retain(|(_, to)| std::fs::symlink_metadata(to).is_ok());
        let Some((_, first)) = clash.first() else { return Some((op, nothing)) };
        let names = clash.iter().filter_map(|c| Some(c.1.file_name()?.to_string_lossy().into_owned())).collect();
        let folders = clash.iter().any(|c| c.1.is_dir());
        return match talk.ask(Question::Conflict { names, folders, to: first.parent().unwrap_or(first).to_owned() }) {
            Answer::Replace => Some((op, FOF_NOCONFIRMATION)),
            Answer::KeepBoth => Some((op, FOF_RENAMEONCOLLISION)),
            Answer::Skip => Some((Op::Restore(paths.iter().filter(|p| !clash.iter().any(|c| c.0 == **p)).cloned().collect()), nothing)),
            _ => None,
        };
    }
    let (Op::Copy { from, to } | Op::Move { from, to }) = &op else { return Some((op, nothing)) };
    if has_twins(from.iter().filter_map(|f| f.file_name()).map(Path::new)) {
        return Some((op, FOF_RENAMEONCOLLISION));
    }
    // Next to itself a copy gets a new name, and something moved there stays.
    let there = |f: &&PathBuf| {
        !f.parent().is_some_and(|p| same_path(p, to)) && f.file_name().is_some_and(|n| std::fs::symlink_metadata(to.join(n)).is_ok())
    };
    let clash: Vec<PathBuf> = from.iter().filter(there).cloned().collect();
    if clash.is_empty() {
        return Some((op, nothing));
    }
    let names = clash.iter().filter_map(|f| Some(f.file_name()?.to_string_lossy().into_owned())).collect();
    let folders = clash.iter().any(|f| f.is_dir());
    match talk.ask(Question::Conflict { names, folders, to: to.clone() }) {
        Answer::Replace => Some((op, FOF_NOCONFIRMATION)),
        Answer::KeepBoth => Some((op, FOF_RENAMEONCOLLISION)),
        Answer::Skip => {
            let rest: Vec<PathBuf> = from.iter().filter(|f| !clash.contains(f)).cloned().collect();
            let to = to.clone();
            let op = if matches!(op, Op::Copy { .. }) { Op::Copy { from: rest, to } } else { Op::Move { from: rest, to } };
            Some((op, nothing))
        }
        _ => None,
    }
}

fn item(path: &Path) -> Result<IShellItem> {
    // SAFETY: the name outlives the call.
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None::<&IBindCtx>) }
}

type Failed = Rc<RefCell<Vec<(PathBuf, HRESULT)>>>;

fn run(owner: isize, op: &Op, more: FILEOPERATION_FLAGS, talk: &Arc<Talk>, report: &Rc<RefCell<Outcome>>, failed: &Failed) -> Result<()> {
    if let Op::EmptyBin = op {
        // SAFETY: plain call. An empty name stands for all drives. The user was asked.
        return unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI) };
    }
    if let Op::Extract { archive, items, to, folder: Some(name) } = op
        && items.is_empty()
        && let Some(result) = crate::unzip::extract(archive, to, name, talk)
    {
        return match result {
            Ok(folder) => {
                report.borrow_mut().made.push(folder);
                Ok(())
            }
            Err(_) if talk.is_cancelled() => Err(CANCELLED.into()),
            Err(error) => Err(Error::new(E_FAIL, error)),
        };
    }
    // SAFETY: plain COM calls; names and items outlive them.
    unsafe {
        let engine: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_ALL)?;
        let mut flags = FOF_ALLOWUNDO | FOF_NOCONFIRMMKDIR | FOFX_ADDUNDORECORD | FOFX_SHOWELEVATIONPROMPT;
        match op {
            // What does not fit into the Recycle Bin is caught by the sink.
            Op::Recycle(_) => flags = flags | FOFX_RECYCLEONDELETE | FOF_NOCONFIRMATION,
            Op::Restore(_) => flags = FOF_NOCONFIRMMKDIR | FOFX_SHOWELEVATIONPROMPT,
            Op::Delete(_) | Op::Purge(_) => flags = FOFX_SHOWELEVATIONPROMPT,
            // A copy next to the original gets a new name, as in Explorer.
            Op::Copy { from, to } if from.iter().any(|f| f.parent().is_some_and(|p| same_path(p, to))) => flags |= FOF_RENAMEONCOLLISION,
            _ => {}
        }
        // Errors are told by `perform`. Out of an archive Windows has to show its question for a password.
        if !matches!(op, Op::Extract { .. }) {
            flags |= FOF_NOERRORUI;
        }
        engine.SetOperationFlags(flags | more)?;
        let window: IOperationsProgressDialog = talk::Window(talk.clone()).into();
        engine.SetProgressDialog(&window)?;
        if owner != 0 {
            engine.SetOwnerWindow(HWND(owner as _))?;
        }
        let sink: IFileOperationProgressSink =
            Sink { report: report.clone(), failed: failed.clone(), talk: talk.clone(), recycles: matches!(op, Op::Recycle(_)) }.into();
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
                let to = path.with_file_name(name);
                if !same_path(&to, path) && std::fs::symlink_metadata(to).is_ok() {
                    return Err(Error::new(E_INVALIDARG, format!("There is a {name} already")));
                }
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
            Op::EmptyBin => 0,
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
struct Sink {
    report: Rc<RefCell<Outcome>>,
    failed: Failed,
    talk: Arc<Talk>,
    recycles: bool,
}

fn path_of(item: Ref<IShellItem>) -> Option<PathBuf> {
    // SAFETY: the string is freed by `take_string`.
    take_string(unsafe { item.as_ref()?.GetDisplayName(SIGDN_FILESYSPATH) }).map(PathBuf::from)
}

impl Sink {
    fn fail(&self, result: HRESULT, what: Option<PathBuf>) {
        if let (true, Some(what)) = (result.is_err() && !is_no(result), what) {
            self.failed.borrow_mut().push((what, result));
        }
    }

    fn note(&self, result: HRESULT, from: Option<PathBuf>, to: Ref<IShellItem>) {
        // Skipped files report success with a code of their own and have no new place.
        if let (true, Some(to)) = (result.is_ok(), path_of(to)) {
            let mut report = self.report.borrow_mut();
            if let Some(from) = from {
                report.moved.push(Moved { from: from.clone(), to: to.clone() });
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
        let from = path_of(from);
        self.fail(result, from.clone());
        self.note(result, from, to);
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
        let from = path_of(from);
        self.fail(result, from.clone());
        self.note(result, from, to);
        Ok(())
    }
    fn PreCopyItem(&self, _: u32, _: Ref<IShellItem>, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
    fn PostCopyItem(
        &self,
        _: u32,
        from: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        result: HRESULT,
        to: Ref<IShellItem>,
    ) -> Result<()> {
        self.fail(result, path_of(from));
        self.note(result, None, to);
        Ok(())
    }
    fn PreDeleteItem(&self, flags: u32, item: Ref<IShellItem>) -> Result<()> {
        // Without this mark it would be deleted for good, although the user meant the Recycle Bin.
        if self.recycles && flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0 as u32 == 0 {
            let what = path_of(item).and_then(|p| Some(p.file_name()?.to_string_lossy().into_owned())).unwrap_or_default();
            if self.talk.ask(Question::NoBin { what }) != Answer::Yes {
                return Err(E_ABORT.into());
            }
        }
        Ok(())
    }
    fn PostDeleteItem(&self, _: u32, item: Ref<IShellItem>, result: HRESULT, _: Ref<IShellItem>) -> Result<()> {
        self.fail(result, path_of(item));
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

    fn go(op: Op, talk: &Arc<Talk>) -> std::thread::JoinHandle<Outcome> {
        let talk = talk.clone();
        std::thread::spawn(move || {
            // SAFETY: the first COM call on this thread, balanced below.
            unsafe { OleInitialize(None) }.unwrap();
            let outcome = perform(0, op, &talk);
            // SAFETY: matches the call above.
            unsafe { OleUninitialize() };
            outcome
        })
    }

    fn empty_folder(name: &str) -> PathBuf {
        let temp = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let base = PathBuf::from(temp.to_string_lossy().trim_start_matches(r"\\?\")).join(format!("monet {name} {}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn the_same_name_twice_replaces_nothing() {
        let base = empty_folder("twins");
        let to = base.join("to");
        std::fs::create_dir_all(&to).unwrap();
        std::fs::write(to.join("same.txt"), "old").unwrap();
        let from: Vec<PathBuf> =
            ["a", "b", "c"].iter().map(|n| base.join(n).join(if *n == "b" { "SAME.txt" } else { "same.txt" })).collect();
        for f in &from {
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, f.to_string_lossy().as_bytes()).unwrap();
        }
        let done = go(Op::Move { from: from.clone(), to: to.clone() }, &Talk::answering(Answer::Replace)).join().unwrap();
        let mut words: Vec<String> = std::fs::read_dir(&to).unwrap().map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap()).collect();
        let mut all: Vec<String> = from.iter().map(|f| f.to_string_lossy().into_owned()).chain(["old".into()]).collect();
        words.sort();
        all.sort();
        assert_eq!((done.error, words), (None, all));
        let undone = go(Op::Undo(done.undo.into_iter().rev().collect()), &Talk::answering(Answer::Cancel)).join().unwrap();
        assert!(undone.error.is_none() && from.iter().all(|f| f.exists()), "{undone:?}");
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_folder_and_something_in_it() {
        let base = empty_folder("nested");
        let (a, inner) = (base.join("a"), base.join("a").join("a.txt"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::write(&inner, "x").unwrap();
        let no = Talk::answering(Answer::Cancel);
        let done = go(Op::RenameAll(vec![(inner.clone(), "z.txt".into()), (a.clone(), "z".into())]), &no).join().unwrap();
        assert!(base.join("z").join("z.txt").exists(), "{done:?}");
        let undone = go(Op::Undo(done.undo.into_iter().rev().collect()), &no).join().unwrap();
        assert!(inner.exists() && undone.error.is_none(), "{undone:?}");
        // What cannot be put back is told.
        let gone = Moved { from: base.join("x"), to: base.join("y") };
        assert!(go(Op::Undo(vec![gone]), &no).join().unwrap().error.is_some());
        let yes = Talk::answering(Answer::Yes);
        assert_eq!(go(Op::Delete(vec![inner, a.clone()]), &yes).join().unwrap().error, None);
        assert!(!a.exists() && yes.asked().len() == 1, "{:?}", yes.asked());
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn a_pause_does_not_end_it() {
        let base = empty_folder("pause");
        let (from, to) = (base.join("from"), base.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        (0..400).for_each(|i| std::fs::write(from.join(i.to_string()), "x").unwrap());
        let count = || std::fs::read_dir(to.join("from")).map_or(0, |d| d.count());
        let talk = Talk::answering(Answer::Cancel);
        talk.pause(true);
        let copy = go(Op::Copy { from: vec![from], to: to.clone() }, &talk);
        std::thread::sleep(std::time::Duration::from_millis(1500));
        assert!(!copy.is_finished() && count() < 400, "{}", count());
        talk.pause(false);
        assert_eq!((copy.join().unwrap().error, count()), (None, 400));
        std::fs::remove_dir_all(&base).unwrap();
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
        let run_with = |op: Op, talk: Arc<Talk>| {
            std::thread::spawn(move || {
                // SAFETY: the first COM call on this thread, balanced below.
                unsafe { OleInitialize(None) }.unwrap();
                let outcome = perform(0, op, &talk);
                // SAFETY: matches the call above.
                unsafe { OleUninitialize() };
                outcome
            })
            .join()
            .unwrap()
        };
        let run = |op: Op| run_with(op, Talk::answering(Answer::Cancel));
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
        let kept = find("for good.txt");
        let no = Talk::answering(Answer::Cancel);
        run_with(Op::Purge(vec![kept.clone()]), no.clone());
        assert_eq!((no.asked(), mine().len()), (vec![Question::Delete { what: "for good.txt".into() }], 1), "asked, and a no is a no");
        assert_eq!(run_with(Op::Purge(vec![kept.clone()]), Talk::answering(Answer::Yes)).error, None);
        assert!(mine().is_empty() && !kept.exists());

        // Files that are there already.
        let (x, y) = (a.join("x"), a.join("y"));
        let set = || {
            for (folder, word) in [(&x, "new"), (&y, "old")] {
                let _ = std::fs::remove_dir_all(folder);
                std::fs::create_dir(folder).unwrap();
                std::fs::write(folder.join("same.txt"), word).unwrap();
            }
            std::fs::write(x.join("other.txt"), "other").unwrap();
        };
        let copy = |answer| {
            set();
            let talk = Talk::answering(answer);
            let done = run_with(Op::Copy { from: vec![x.join("same.txt"), x.join("other.txt")], to: y.clone() }, talk.clone());
            assert_eq!(done.error, None);
            let asked = Question::Conflict { names: vec!["same.txt".into()], folders: false, to: y.clone() };
            assert_eq!(talk.asked(), [asked]);
            (read(&y.join("same.txt")).unwrap(), std::fs::read_dir(&y).unwrap().count())
        };
        assert_eq!(copy(Answer::Cancel), ("old".into(), 1));
        assert_eq!(copy(Answer::Skip), ("old".into(), 2));
        assert_eq!(copy(Answer::Replace), ("new".into(), 2));
        assert_eq!(copy(Answer::KeepBoth), ("old".into(), 3));
        set();
        run_with(Op::Delete(vec![x.join("same.txt")]), no.clone());
        assert!(x.join("same.txt").exists());

        // One is in use. The other goes all the same, and the user hears about the first.
        use std::os::windows::fs::OpenOptionsExt;
        let used = std::fs::OpenOptions::new().read(true).share_mode(1).open(x.join("same.txt")).unwrap();
        let talk = Talk::answering(Answer::Cancel);
        run_with(Op::Recycle(vec![x.join("same.txt"), x.join("other.txt")]), talk.clone());
        assert!(x.join("same.txt").exists() && !x.join("other.txt").exists());
        assert!(
            matches!(&talk.asked()[..], [Question::Failed { items, again: true }] if items.len() == 1 && items[0].0 == "same.txt"),
            "{:?}",
            talk.asked()
        );
        let talk = Talk::answering(Answer::Yes);
        drop(used);
        assert_eq!(run_with(Op::Delete(vec![x.join("same.txt")]), talk).error, None);
        assert!(!x.join("same.txt").exists());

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
        let both = Op::Move { from: vec![a.join("box"), a.join("alone.txt")], to: b.clone() };
        let done = run_with(both, Talk::answering(Answer::Replace));
        assert!(b.join("box").join("new.txt").exists() && b.join("box").join("old.txt").exists());
        assert_eq!(done.undo, [Moved { from: a.join("alone.txt"), to: b.join("alone.txt") }]);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
