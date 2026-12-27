//! Monet Files, the file manager. `monet --files` runs it as a process of its own: the menu of Windows loads libraries of
//! other programs, and a fault in one of them must not take the taskbar away (ADR 7).

mod ask;
mod batch;
mod compare;
mod desk;
mod pane;
mod preview;
mod properties;
mod space;
mod tags;
mod view;

pub use view::size_text;

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

use monet_material::Scheme;
use monet_platform::{
    Wake, apps, archive,
    clipboard::Content,
    fileops::{self, BinWatch, Moved, Op, Outcome, same_path},
    ground,
    icons::IconLoader,
    listing::{self, Entry, Order, SortBy},
    lists,
    places::{self, Drive, Place},
    props,
    shellmenu::{self, ProcessRef},
    talk::Talk,
    transfer,
};
use monet_ui::{App, Event, Gfx, Icon, Kind, Motion, Next, Point, Rect, Window, clipboard, modifiers};
use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::{ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        UI::{Shell::SetCurrentProcessExplicitAppUserModelID, WindowsAndMessaging::*},
    },
    core::{Result, w},
};

use crate::{
    app::spec,
    child::end_with,
    clip::Grab,
    config::{Arrange, Config, FilesStart, IconStyle, write_atomic},
    cx::Icons,
};
use batch::Batch;
use desk::Desk;
use pane::Pane;
use preview::Preview;
use tags::Tags;

const FILE: &str = "files.toml";
const WM_WAKE: u32 = WM_APP + 1;
/// Dragging that began here is over, wherever it ended. A message, so that it comes after the drop.
const WM_DRAG_ENDED: u32 = WM_APP + 2;
/// The order of the windows changed.
const WM_GROUND: u32 = WM_APP + 3;
/// Something happened to the Recycle Bin.
const WM_BIN: u32 = WM_APP + 4;
static GROUND_WAITS: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Column {
    #[default]
    Name,
    Modified,
    Kind,
    Size,
}

impl Column {
    fn sort(self) -> SortBy {
        match self {
            Column::Name => SortBy::Name,
            Column::Modified => SortBy::Modified,
            Column::Kind => SortBy::Kind,
            Column::Size => SortBy::Size,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum View {
    #[default]
    Details,
    /// Names in several columns.
    List,
    Pictures,
    /// One large picture over a line of small ones.
    Gallery,
}

/// This window is only there to choose something. The path goes to the program that started it.
struct Pick {
    folder: bool,
    title: String,
    /// Endings, all when empty.
    kinds: Vec<String>,
}

/// What Files remembers. The rest of the configuration belongs to the shell and is only read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Prefs {
    favourites: Vec<PathBuf>,
    /// Colours of folders, by number as those of tags.
    colors: std::collections::BTreeMap<PathBuf, usize>,
    hidden: bool,
    /// The filter looks into subfolders.
    deep: bool,
    /// The pane at the side that shows what is in a file.
    preview: bool,
    view: View,
    /// Edge of the pictures in the grid, in dp.
    size: f32,
    column: Column,
    descending: bool,
    /// Only while something is being chosen.
    #[serde(skip)]
    kinds: Vec<String>,
    /// From the settings of the shell.
    #[serde(skip)]
    mixed: bool,
    /// The folders of the tabs when the window was closed last.
    last: Vec<PathBuf>,
    /// Left, top, right and bottom of the window in pixels.
    window: Option<[i32; 4]>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            favourites: vec![],
            colors: Default::default(),
            hidden: false,
            deep: false,
            preview: false,
            view: View::Details,
            size: 96.0,
            column: Column::Name,
            descending: false,
            kinds: vec![],
            mixed: false,
            last: vec![],
            window: None,
        }
    }
}

impl Prefs {
    /// `None` when they are there and cannot be read now. Then they must not be written either.
    fn load() -> Option<Self> {
        let file = monet_recovery::state_dir().join(FILE);
        let mut p = match fs::read_to_string(&file).map(|t| toml::from_str::<Self>(&t)) {
            Ok(Ok(p)) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) if e.kind() != std::io::ErrorKind::InvalidData => return None,
            _ => {
                monet_recovery::log(&format!("{FILE} is damaged, a copy is in files.broken.toml"));
                fs::copy(&file, file.with_file_name("files.broken.toml")).ok()?;
                Self::default()
            }
        };
        p.size = if p.size.is_finite() { p.size.clamp(48.0, 256.0) } else { 96.0 };
        Some(p)
    }

    fn save(&self) {
        if let Err(error) = toml::to_string(self).map_err(std::io::Error::other).and_then(|t| write_atomic(FILE, &t)) {
            monet_recovery::log(&format!("could not save {FILE}: {error}"));
        }
    }

    fn order(&self, filter: String) -> Order {
        Order {
            by: self.column.sort(),
            descending: self.descending,
            hidden: self.hidden,
            filter,
            deep: self.deep,
            kinds: self.kinds.clone(),
            mixed: self.mixed,
            ..Default::default()
        }
    }
}

struct Tab {
    /// One or two, side by side.
    panes: Vec<Pane>,
    active: usize,
}

impl Tab {
    fn pane(&self) -> &Pane {
        &self.panes[self.active.min(self.panes.len() - 1)]
    }

    fn pane_mut(&mut self) -> &mut Pane {
        let i = self.active.min(self.panes.len() - 1);
        &mut self.panes[i]
    }
}

/// What a view or a key asks for.
#[derive(Clone, Debug, PartialEq)]
enum Act {
    Go(PathBuf),
    /// A folder is shown, everything else is opened by its program.
    OpenSelected,
    Back,
    Forward,
    Up,
    Refresh,
    NewTab(PathBuf),
    CloseTab(usize),
    CloseOthers(usize),
    MoveTab(usize, usize),
    ShowTab(usize),
    NextTab(bool),
    Reopen,
    Split,
    Focus(usize),
    SortBy(Column),
    Hidden,
    Deep,
    /// Goes to the folder of a file and selects it.
    ShowIn(PathBuf),
    View(View),
    /// The menu with the views, at this place.
    Views(Point),
    /// These files get a tag or lose it.
    SetTag(Vec<PathBuf>, String, bool),
    /// Shows the dialog for the tags of what is selected.
    Tag,
    RemoveTag(String),
    AskRemoveTag(String, Point),
    /// The menu with colours for a folder, and what was chosen in it.
    Colors(PathBuf, Point),
    Color(PathBuf, Option<usize>),
    /// Marks of files, also of what is in them, and a new name for a single one.
    Change(Vec<PathBuf>, fileops::Marks, bool, Option<String>),
    Unblock(PathBuf),
    CloseProperties,
    PropertiesOf(PathBuf),
    /// The window of Windows with one of its pages in front.
    WindowsPage(PathBuf, &'static str),
    /// Runs one entry of the menu of Windows for these.
    Verb(&'static str, Vec<PathBuf>),
    CleanUp(PathBuf),
    /// The dialog for the tags of these files.
    TagThese(Vec<PathBuf>),
    /// The menu of a drive, a folder or a list outside of the files.
    PlaceMenu(PathBuf, Point),
    CopyThisPath(PathBuf),
    TerminalAt(PathBuf),
    WindowsMenuOf(PathBuf, Point),
    /// Takes what is selected and closes the window that was there for that.
    Choose,
    Size(f32),
    Copy,
    Cut,
    Paste,
    PasteInto(PathBuf),
    Recycle,
    Delete,
    Rename,
    /// The path that gets a new name.
    Named(PathBuf, String),
    RenameAll(Vec<(PathBuf, String)>),
    /// The pane at the side.
    Preview,
    /// The large view.
    Look,
    NewFolder,
    SelectAll,
    CopyPath,
    Terminal,
    OpenWith,
    Properties,
    /// The menu of Windows, at this place of the window.
    WindowsMenu(Point),
    Undo,
    Favourite(PathBuf),
    EditAddress,
    Address(String),
    Find,
    Drag,
    NewWindow,
    CloseMenu,
    Window(u32),
    /// By whatever program Windows has for it, which for folders is Explorer.
    Explorer(PathBuf),
    OpenBin,
    EmptyBin,
    /// The icons of the desktop, one after the other.
    Tidy,
    /// Names of files on the desktop that are to lie on one place, or not any more.
    Group(Vec<String>),
    Ungroup(Vec<String>),
    OpenGroup(u32),
    Dissolve(u32),
    /// The archives that are selected, or what is selected in the archive that is open.
    Extract,
    Pack,
    /// Adds up the folders that are selected, or all.
    Measure,
    /// Out of the Recycle Bin.
    Restore,
    /// What takes the room in a folder.
    Usage(PathBuf),
    Compare(PathBuf, PathBuf),
    /// Closes the large views.
    CloseLarge,
    /// Ends packing and measuring.
    Stop,
    /// A switch for the shell.
    Monet(&'static str),
}

const IN_ARCHIVE: &str = "This is in an archive. Extract it first";

impl Act {
    /// These work on files, and what is in an archive is none yet.
    fn needs_files(&self) -> bool {
        use Act::*;
        matches!(
            self,
            Copy | Cut
                | Paste
                | PasteInto(_)
                | Recycle
                | Delete
                | Rename
                | Named(..)
                | RenameAll(_)
                | NewFolder
                | Terminal
                | OpenWith
                | Properties
                | WindowsMenu(_)
                | Drag
                | Pack
                | Measure
                | Favourite(_)
                | Tag
        )
    }
}

struct MenuItem {
    /// A dot in the colour of this number takes the place of the icon.
    dot: Option<usize>,
    icon: Icon,
    label: &'static str,
    keys: &'static str,
    act: Act,
}

struct OpenMenu {
    at: Point,
    groups: Vec<Vec<MenuItem>>,
}

/// What a menu is about.
#[derive(Clone, Copy, PartialEq)]
enum About {
    Selection,
    Folder,
    Tab(usize),
    Bin,
    /// Some icons on one place of the desktop.
    Group(u32),
}

/// A line at the bottom that goes by itself.
struct Message {
    text: String,
    undo: bool,
    until: Instant,
}

enum News {
    Wallpaper(Option<u32>),
    Drives(Vec<Drive>),
    /// A path that somebody typed, and whether it is a file.
    Found {
        path: PathBuf,
        is_file: bool,
        pane: u64,
    },
    /// To be opened by its program.
    Program(PathBuf),
    /// "Rename" was chosen in the menu of Windows.
    Rename,
    Pasted {
        files: Vec<PathBuf>,
        cut: bool,
        number: u32,
        to: PathBuf,
    },
    Done {
        outcome: Outcome,
        pane: u64,
        touched: u64,
        what: What,
    },
    /// The folder has answered, so these do not wait for a network in the thread of the window.
    Menu {
        folder: PathBuf,
        items: Vec<PathBuf>,
        at: (i32, i32),
        extended: bool,
    },
    Verb {
        folder: PathBuf,
        items: Vec<PathBuf>,
        verb: &'static str,
    },
    Say(String),
    /// The size of a folder. The last one says how many folders could not be read.
    Sized {
        pane: u64,
        folder: PathBuf,
        name: std::ffi::OsString,
        size: u64,
    },
    MeasuredAll(u64),
    Space(PathBuf, Option<monet_platform::space::Node>),
    Compared(PathBuf, PathBuf, Option<monet_platform::compare::Result>),
    Facts(Vec<PathBuf>, Box<props::Facts>),
    Sum(Vec<PathBuf>, Option<props::Sum>),
    /// Marks were set. How many did not work, and the name that comes next.
    Changed(Vec<PathBuf>, usize, Option<String>),
    Unblocked(PathBuf, Option<String>),
    Preview(preview::Key, preview::Loaded),
    /// Things in the Recycle Bin.
    Bin(u64),
    /// The pictures of an icon pack.
    Icons(std::collections::HashMap<String, PathBuf>),
    /// Where Explorer has its icons.
    Places(Option<Vec<(std::ffi::OsString, (f32, f32))>>),
}

#[derive(Clone, Debug)]
enum What {
    Copied,
    /// With the state of the clipboard when they were cut.
    Moved(Option<u32>),
    Deleted,
    Renamed,
    Created,
    Undone,
    /// Out of an archive, with the name of that.
    Extracted(String),
    Packed,
    Restored,
    /// To be opened as soon as it is out of its archive.
    Opened,
}

struct State {
    /// Set when this is not a window but the icons on the desktop. There is one tab with one pane then.
    desk: Option<Desk>,
    bin_click: Option<Instant>,
    tabs: Vec<Tab>,
    active: usize,
    closed: Vec<PathBuf>,
    prefs: Prefs,
    config: Config,
    icons: Icons,
    places: Vec<Place>,
    drives: Vec<Drive>,
    menu: Option<OpenMenu>,
    message: Option<Message>,
    preview: Preview,
    batch: Option<Batch>,
    /// Operations that run. Each may show how far it is, or ask something.
    talks: Vec<Arc<Talk>>,
    space: Option<space::Space>,
    compare: Option<compare::Compare>,
    facts: Option<properties::Properties>,
    facts_stop: Arc<AtomicBool>,
    tagging: Option<ask::Tagging>,
    tags: Tags,
    pick: Option<Pick>,
    /// The window goes as soon as everything is done.
    closing: bool,
    /// Number of the question that was shown last.
    asking: u64,
    /// Text of the path field while it is edited.
    address: Option<String>,
    /// Files that were cut are drawn paler.
    cut: HashSet<PathBuf>,
    acts: Vec<Act>,
    /// Folders that take files, with their place on the window. The last one is on top.
    targets: Vec<(Rect, PathBuf)>,
    /// Where files are dragged over the window.
    over: Option<Point>,
    /// The drag began here, so moving is what is meant.
    own_drag: bool,
    /// File operations that run.
    busy: usize,
    undo: Vec<Moved>,
    /// Tasks that `stop` ends.
    stoppable: usize,
    stop: Arc<AtomicBool>,
    grab: Grab,
    /// A menu that opens after everything else is drawn.
    wants_menu: Option<(Point, About)>,
    /// What is wrong with a new name, and where to say it.
    problem: Option<(Rect, &'static str)>,
    next_id: u64,
    wake: Wake,
}

impl State {
    fn tab(&mut self) -> &mut Tab {
        let i = self.active.min(self.tabs.len() - 1);
        &mut self.tabs[i]
    }

    fn pane(&mut self) -> &mut Pane {
        self.tab().pane_mut()
    }

    fn new_pane(&mut self, path: PathBuf) -> Pane {
        self.next_id += 1;
        Pane::new(self.next_id, path, self.prefs.order(String::new()), self.wake.clone())
    }

    fn all_panes(&mut self) -> impl Iterator<Item = &mut Pane> {
        self.tabs.iter_mut().flat_map(|t| &mut t.panes)
    }

    fn act(&mut self, act: Act) {
        self.acts.push(act);
    }

    /// Where files go that are dropped at this place.
    fn target_at(&self, p: Point) -> Option<&PathBuf> {
        self.targets.iter().rev().find(|t| t.0.contains(p)).map(|t| &t.1)
    }

    fn say(&mut self, text: String, undo: bool) {
        let time = if undo { 10 } else { 6 };
        self.message = Some(Message { text, undo, until: Instant::now() + Duration::from_secs(time) });
    }
}

struct Files {
    window: Window,
    gfx: Gfx,
    software: bool,
    state: State,
    scheme: Scheme,
    seed: Option<u32>,
    send: Sender<News>,
    receive: Receiver<News>,
    pending: Arc<AtomicBool>,
    /// The window was closed. The process stays until all operations are done.
    closed: bool,
    trim_at: Option<Instant>,
    process: ProcessRef,
    /// Only for the icons on the desktop: the desktop is in front of all windows.
    raised: bool,
    ground: Option<ground::Watch>,
    bin: Option<BinWatch>,
    /// When to count what is in the Recycle Bin. Its messages come in groups.
    bin_at: Option<Instant>,
    /// How often the window may still put itself back to its place.
    moves_back: u8,
    msg_reload: u32,
}

/// Name of a folder for tabs and the title.
fn title(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        return "Home".to_owned();
    }
    if lists::is_bin(path) {
        return "Recycle Bin".to_owned();
    }
    if lists::is_recent(path) {
        return "Recent".to_owned();
    }
    if let Some(name) = lists::tag_of(path) {
        return name.to_owned();
    }
    path.file_name().map_or_else(|| path.to_string_lossy().trim_end_matches('\\').to_owned(), |n| n.to_string_lossy().into_owned())
}

/// Understands what people paste into a path field: quotes, and names such as `%APPDATA%`.
fn parse_address(input: &str) -> PathBuf {
    let input = input.trim().trim_matches('"');
    let mut out = String::new();
    let mut rest = input;
    while let Some(start) = rest.find('%') {
        let after = &rest[start + 1..];
        let value = after.find('%').and_then(|end| Some((end, std::env::var(&after[..end]).ok()?)));
        out += &rest[..start];
        if let Some((end, value)) = value {
            out += &value;
            rest = &after[end + 1..];
        } else {
            out.push('%');
            rest = after;
        }
    }
    out += rest;
    // `C:` alone means the folder in which a program of that drive is, which nobody wants here.
    if out.len() == 2 && out.ends_with(':') {
        out.push('\\');
    }
    PathBuf::from(out)
}

/// Names of the shell such as `shell:startup`, and servers without a share. This window cannot list them.
fn for_windows(path: &Path) -> bool {
    let text = path.to_string_lossy();
    let server = text.strip_prefix(r"\\").is_some_and(|rest| !rest.trim_end_matches('\\').contains('\\'));
    server || !path.is_absolute()
}

fn same_drive(a: &Path, b: &Path) -> bool {
    let root = |p: &Path| p.components().next().map(|c| c.as_os_str().to_ascii_uppercase());
    root(a) == root(b)
}

/// Whether a drop moves or copies. As in Explorer, things are moved within a drive and copied between drives. `from` is
/// known only when the drag began here: another program may still need its files, so they are copied unless Shift is held.
fn moves(from: Option<&Path>, to: &Path, (ctrl, shift): (bool, bool)) -> bool {
    !ctrl && (shift || from.is_some_and(|from| same_drive(from, to)))
}

fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

/// Files that were opened out of an archive are copies in here.
fn opened_folder() -> PathBuf {
    std::env::temp_dir().join("Monet Files")
}

/// Something in there was saved after it was made. What came out of an archive has the older date from there.
fn is_edited(folder: &Path) -> bool {
    let Ok(made) = fs::metadata(folder).and_then(|m| m.created()) else { return true };
    let Ok(files) = fs::read_dir(folder) else { return true };
    files.flatten().any(|f| f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t > made))
}

/// Removes those of earlier days. Their programs have had time to close. What was edited stays: it exists nowhere else.
fn forget_opened() {
    for entry in fs::read_dir(opened_folder()).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e.as_secs() > 24 * 3600));
        if old && !is_edited(&entry.path()) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Starts a window of Files as a process of its own.
pub fn open_window(path: &Path) {
    let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg("--files").arg(path).spawn());
    if let Err(error) = started {
        monet_recovery::log(&format!("could not start Files: {error}"));
    }
}

pub fn run(args: &[String]) {
    // `--pick file|folder <title> <endings>`: only to choose something.
    let pick = args.strip_prefix(&["--pick".to_owned()]).map(|args| {
        let word = |i: usize| args.get(i).cloned().unwrap_or_default();
        let kinds = word(2).split(';').filter_map(|k| Some(k.strip_prefix("*.")?.to_lowercase())).collect();
        Pick { folder: word(0) == "folder", title: word(1), kinds }
    });
    let start = args.first().filter(|_| pick.is_none()).map(String::as_str);
    // SAFETY: a constant name, before any window exists.
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("Monet.Files"));
    }
    let software = std::env::var_os("MONET_SOFTWARE").is_some();
    match Files::new(start, software, false, pick) {
        Ok(files) => monet_ui::run(files),
        Err(error) => monet_recovery::log(&format!("could not start Files: {error}")),
    }
}

/// The icons on the desktop, for as long as the shell runs.
pub fn run_desktop(shell: Option<u32>) {
    let software = std::env::var_os("MONET_SOFTWARE").is_some();
    match Files::new(None, software, true, None) {
        Ok(files) => {
            if let Some(shell) = shell {
                end_with(shell, files.window.id());
            }
            monet_ui::run(files);
        }
        Err(error) => monet_recovery::log(&format!("no icons on the desktop: {error}")),
    }
}

/// The main display without its taskbars.
fn main_area() -> RECT {
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: plain queries. The main display always has the origin.
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTONEAREST), &mut info);
    }
    info.rcWork
}

impl Files {
    fn new(start: Option<&str>, software: bool, on_desktop: bool, pick: Option<Pick>) -> Result<Self> {
        let gfx = Gfx::new(software)?;
        let (config, mut prefs) = (Config::load(), Prefs::load().unwrap_or_default());
        if let Some(pick) = &pick {
            prefs.kinds = pick.kinds.clone();
        }
        prefs.mixed = !config.files.folders_first;
        let mut window = if on_desktop {
            Window::new(&gfx, Kind::Ground, w!("MonetIcons"), "Desktop", main_area())?
        } else {
            Window::new(&gfx, Kind::App, w!("MonetFiles"), "Files", place(prefs.window))?
        };
        crate::programs::FILES.dress(&mut window);
        let pending = Arc::new(AtomicBool::new(false));
        let (flag, hwnd) = (pending.clone(), window.id());
        let wake: Wake = Arc::new(move || {
            if !flag.swap(true, Ordering::AcqRel) {
                // SAFETY: posting to a window that is gone fails harmlessly.
                let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_WAKE, WPARAM(0), LPARAM(0)) };
            }
        });
        let (send, receive) = channel();
        let scheme = Scheme::new(spec(&config, None));
        let state = State {
            desk: on_desktop.then(|| Desk::load(&config)),
            bin_click: None,
            tabs: vec![],
            active: 0,
            closed: vec![],
            icons: Icons::new(IconLoader::start(wake.clone())),
            places: places::folders(),
            drives: vec![],
            menu: None,
            message: None,
            preview: Preview::default(),
            batch: None,
            talks: vec![],
            space: None,
            compare: None,
            facts: None,
            facts_stop: Arc::default(),
            tagging: None,
            tags: Tags::load(),
            pick,
            closing: false,
            asking: 0,
            address: None,
            cut: HashSet::new(),
            acts: vec![],
            targets: vec![],
            over: None,
            own_drag: false,
            busy: 0,
            undo: vec![],
            stoppable: 0,
            stop: Arc::default(),
            grab: Grab::default(),
            wants_menu: None,
            problem: None,
            next_id: 0,
            wake,
            prefs,
            config,
        };
        let mut files = Self {
            window,
            gfx,
            software,
            state,
            scheme,
            seed: None,
            send,
            receive,
            pending,
            closed: false,
            trim_at: None,
            process: ProcessRef::hold(),
            raised: false,
            ground: None,
            bin: None,
            bin_at: None,
            moves_back: 0,
            // SAFETY: a constant name.
            msg_reload: unsafe { RegisterWindowMessageW(w!("MonetIconsReload")) },
        };
        let first = files.state.new_pane(PathBuf::new());
        files.state.tabs.push(Tab { panes: vec![first], active: 0 });
        if on_desktop {
            files.begin_desktop();
            return Ok(files);
        }
        let look = files.state.config.files.clone();
        match start {
            Some(path) => files.visit(path),
            None if files.state.pick.is_some() => {}
            None if look.start == FilesStart::Folder && !look.folder.trim().is_empty() => files.visit(&look.folder),
            None if look.start == FilesStart::Last => {
                for (i, path) in files.state.prefs.last.clone().into_iter().enumerate() {
                    if i > 0 {
                        files.new_tab(path);
                    } else {
                        files.state.pane().go(path);
                    }
                }
                files.state.active = 0;
            }
            None => {}
        }
        std::thread::spawn(forget_opened);
        files.load_wallpaper();
        files.load_drives();
        files.draw();
        files.window.show(true);
        Ok(files)
    }

    fn begin_desktop(&mut self) {
        // For tests, which must not touch the files on the real one: a folder, and one that stands for that of all users.
        let mut tests =
            std::env::var_os("MONET_DESKTOP").map(|v| std::env::split_paths(&v).collect::<Vec<_>>()).unwrap_or_default().into_iter();
        let other = tests.next();
        let also = if other.is_none() { places::public_desktop() } else { tests.next() };
        let real = || self.state.places.iter().find(|p| p.kind == places::PlaceKind::Desktop).map(|p| p.path.clone());
        let desktop = other.or_else(real);
        let order = self.desk_order();
        let pane = self.state.pane();
        pane.also = also;
        pane.set_order(order);
        pane.go(desktop.unwrap_or_default());
        self.count_bin();
        self.load_icon_pack();
        if self.state.desk.as_ref().is_some_and(|d| d.adopting) {
            self.background(|| {
                // Explorer may only just have started.
                for _ in 0..6 {
                    if let Ok(places) = monet_recovery::icons::places() {
                        return News::Places(Some(places));
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
                News::Places(None)
            });
        }
        self.load_wallpaper();
        self.retheme();
        self.place_icons();
        self.draw();
        self.window.show(false);
        self.window.set_raised(false, ground::put_behind(self.window.hwnd(), false));
        let window = self.window.id();
        self.bin = BinWatch::start(window, WM_BIN);
        self.ground = Some(ground::Watch::start(move || {
            // Many come at once, and one look is enough for them.
            if !GROUND_WAITS.swap(true, Ordering::AcqRel) {
                // SAFETY: posting to a window that is gone fails harmlessly.
                let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_GROUND, WPARAM(0), LPARAM(0)) };
            }
        }));
    }

    /// The order of the icons where they have no places of their own.
    fn desk_order(&self) -> Order {
        let by = match self.state.desk.as_ref().map(|d| d.icons.arrange) {
            Some(Arrange::Kind) => SortBy::Kind,
            Some(Arrange::Modified) => SortBy::Modified,
            _ => SortBy::Name,
        };
        Order { by, descending: by == SortBy::Modified, hidden: false, ..Default::default() }
    }

    fn count_bin(&self) {
        if self.state.desk.is_some() {
            self.background(|| News::Bin(fileops::bin_count()));
        }
    }

    fn reload_config(&mut self) {
        let config = Config::load();
        if config.appearance != self.state.config.appearance || config.files != self.state.config.files {
            self.state.config = config;
            self.load_wallpaper();
            self.retheme();
            let mixed = !self.state.config.files.folders_first;
            if std::mem::replace(&mut self.state.prefs.mixed, mixed) != mixed {
                for pane in self.state.all_panes() {
                    let order = Order { mixed, ..pane.order().clone() };
                    pane.set_order(order);
                }
            }
        }
    }

    /// The shell has changed something that the icons depend on.
    fn reload_desktop(&mut self) {
        self.state.config = Config::load();
        self.place_icons();
        self.load_icon_pack();
        let order = self.desk_order();
        self.state.pane().set_order(order);
        self.load_wallpaper();
        self.retheme();
    }

    /// The window with the icons covers its displays without the taskbars.
    fn place_icons(&mut self) {
        if let Some(desk) = &mut self.state.desk {
            desk.configure(&self.state.config);
        }
        self.moves_back = 4;
        self.move_back();
        self.window.dirty = true;
    }

    /// Windows makes the window larger or smaller itself when it goes by another display. Not for ever, should it insist.
    fn move_back(&mut self) {
        let Some(area) = self.state.desk.as_ref().map(Desk::area).filter(|a| a.right > a.left) else { return };
        if self.window.area() != area && self.moves_back > 0 {
            self.moves_back -= 1;
            self.window.set_area(area);
        }
    }

    fn load_icon_pack(&self) {
        let folder = self.state.config.appearance.icon_pack.clone();
        self.background(move || News::Icons(crate::packs::read(&folder)));
    }

    fn check_ground(&mut self) {
        GROUND_WAITS.store(false, Ordering::Release);
        let window = self.window.hwnd();
        let raised = if self.raised { ground::is_desktop_in_front() } else { ground::is_under_desktop(window) };
        if raised != self.raised {
            self.raised = raised;
            self.window.set_raised(raised, ground::put_behind(window, raised));
        }
    }

    fn background(&self, work: impl FnOnce() -> News + Send + 'static) {
        let (send, wake) = (self.send.clone(), self.state.wake.clone());
        std::thread::spawn(move || {
            let _ = send.send(work());
            wake();
        });
    }

    fn load_wallpaper(&self) {
        if self.state.config.appearance.wallpaper_color {
            let wanted = self.state.config.wallpaper.clone();
            self.background(move || News::Wallpaper(crate::wallpaper::current_seed(&wanted)));
        }
    }

    fn load_drives(&self) {
        self.background(|| News::Drives(places::drives()));
    }

    fn retheme(&mut self) {
        let seed = self.seed.filter(|_| self.state.config.appearance.wallpaper_color);
        self.scheme = Scheme::new(spec(&self.state.config, seed));
        let themed = self.state.desk.is_some() && self.state.config.appearance.icons == IconStyle::Themed;
        let tint = themed.then_some((self.scheme.primary_container, self.scheme.on_primary_container));
        if tint != self.state.icons.tint {
            self.state.icons.tint = tint;
            self.state.icons.clear();
        }
        self.window.set_frame_color(self.scheme.outline_variant.to_rgb(), self.scheme.dark);
        self.window.dirty = true;
    }

    fn motion(&self) -> Motion {
        let a = &self.state.config.appearance;
        Motion { speed: a.animation_speed, reduced: a.reduced_motion }
    }

    fn draw(&mut self) {
        for pane in self.state.all_panes() {
            pane.update();
        }
        let motion = self.motion();
        let state = &mut self.state;
        let result = self
            .window
            .draw(&self.gfx, &self.scheme, motion, |ui| if state.desk.is_some() { desk::draw(ui, state) } else { view::draw(ui, state) });
        self.window.set_drop_area(Some(self.window.bounds()), transfer::files);
        if result.is_err() && self.gfx.is_lost() {
            monet_recovery::log("Files: graphics device lost, creating a new one");
            if let Ok(gfx) = Gfx::new(self.software) {
                self.gfx = gfx;
                self.state.icons.clear();
                self.state.preview.forget();
                let _ = self.window.attach(&self.gfx);
            }
        }
        self.perform();
    }

    fn perform(&mut self) {
        for act in std::mem::take(&mut self.state.acts) {
            self.window.dirty = true;
            self.do_act(act);
        }
        let State { tabs, tags, .. } = &mut self.state;
        for pane in tabs.iter_mut().flat_map(|t| &mut t.panes) {
            if let Some(files) = lists::tag_of(&pane.path).map(|name| tags.files(name)) {
                pane.set_files(files);
            }
        }
        if self.state.facts.is_none() {
            self.state.facts_stop.store(true, Ordering::Relaxed);
        }
        if self.bin.is_none() && self.state.all_panes().any(|p| p.is_bin()) {
            self.bin = BinWatch::start(self.window.id(), WM_BIN);
        }
        if let Some(key) = self.state.preview.next() {
            self.background(move || {
                let loaded = preview::load(&key.0);
                News::Preview(key, loaded)
            });
        }
        let title = title(&self.state.pane().path);
        self.window.set_title(&title);
    }

    fn operate(&mut self, op: Op, what: What) {
        self.state.busy += 1;
        let (pane, touched) = (self.state.pane().id, self.state.pane().touched);
        let (send, wake) = (self.send.clone(), self.state.wake.clone());
        let talk = Talk::new(wake.clone());
        self.state.talks.push(talk.clone());
        fileops::start(self.window.id(), op, talk.clone(), move |outcome| {
            // From now on it is not shown any more.
            talk.finish();
            let _ = send.send(News::Done { outcome, pane, touched, what });
            wake();
        });
    }

    /// Goes to a folder, or to the folder of a file. Looking what it is can take long when it is on a network.
    fn visit(&mut self, input: &str) {
        let path = parse_address(input);
        let pane = self.state.pane().id;
        if input.trim().is_empty() {
            self.state.pane().go(PathBuf::new());
        } else if lists::is_bin(&path) || lists::is_recent(&path) || lists::tag_of(&path).is_some() {
            self.state.pane().go(path);
        } else if for_windows(&path) {
            self.open_in_program(path.to_string_lossy().into_owned());
        } else {
            self.background(move || News::Found { is_file: path.is_file(), path: places::long_name(&path), pane });
        }
    }

    fn open_in_program(&self, target: String) {
        // SAFETY: plain call. The program may come to the front.
        unsafe {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
        }
        std::thread::spawn(move || {
            if let Err(error) = apps::open(&target) {
                monet_recovery::log(&format!("Files could not open something: {error}"));
            }
        });
    }

    fn open_selected(&mut self) {
        if let (Some(pick), [e]) =
            (&self.state.pick, &self.state.tabs[self.state.active.min(self.state.tabs.len() - 1)].pane().selected_entries()[..])
            && !e.is_folder()
        {
            // A file is what was looked for, or cannot be.
            if !pick.folder {
                self.choose();
            }
            return;
        }
        let pane = self.state.pane();
        let chosen: Vec<(PathBuf, bool)> = pane.selected_entries().iter().map(|e| (pane.path_of(e), e.is_folder())).take(20).collect();
        if self.state.desk.is_some() {
            for (path, is_folder) in chosen {
                if is_folder {
                    open_window(&path);
                } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
                    self.background(move || match places::folder_of_link(&path) {
                        Some(path) => News::Found { path, is_file: false, pane: 0 },
                        None => News::Program(path),
                    });
                } else {
                    self.open_in_program(path.to_string_lossy().into_owned());
                }
            }
            return;
        }
        match &chosen[..] {
            [(path, true)] => {
                let path = path.clone();
                self.state.pane().go(path);
            }
            [(path, false)] if self.state.pane().listing.archive.is_some() => {
                let path = path.clone();
                self.open_packed(path);
            }
            [(path, false)] if path.file_name().is_some_and(|n| archive::is_archive(&n.to_string_lossy())) => {
                let path = path.clone();
                self.state.pane().go(path);
            }
            [(path, false)] if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) => {
                let (path, pane) = (path.clone(), self.state.pane().id);
                self.background(move || match places::folder_of_link(&path) {
                    Some(path) => News::Found { path, is_file: false, pane },
                    None => News::Program(path),
                });
            }
            _ if self.state.pane().listing.archive.is_some() => self.state.say("Open one at a time, or extract them".into(), false),
            _ => {
                for (path, is_folder) in chosen {
                    if is_folder {
                        self.new_tab(path);
                    } else {
                        self.open_in_program(path.to_string_lossy().into_owned());
                    }
                }
            }
        }
        self.state.icons.forget_waiting();
    }

    /// Opens a copy, because a program cannot read out of an archive.
    fn open_packed(&mut self, path: PathBuf) {
        let Some(archive) = self.state.pane().listing.archive.clone() else { return };
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
        let to = opened_folder().join(time.to_string());
        if let Err(error) = fs::create_dir_all(&to) {
            return self.state.say(error.to_string(), false);
        }
        self.operate(Op::Extract { archive, items: vec![path], to, folder: None }, What::Opened);
    }

    fn extract(&mut self, selected: Vec<PathBuf>) {
        let inside = self.state.pane().listing.archive.clone();
        let all: Vec<(PathBuf, Vec<PathBuf>)> = match inside {
            Some(archive) => vec![(archive, selected)],
            None => selected.into_iter().map(|a| (a, vec![])).collect(),
        };
        for (archive, items) in all {
            let (Some(to), stem) = (archive.parent().map(Path::to_owned), archive::stem(&archive)) else { continue };
            self.operate(Op::Extract { archive, items, to, folder: Some(stem.clone()) }, What::Extracted(stem));
        }
    }

    fn pack(&mut self, files: Vec<PathBuf>) {
        let Some(folder) = files.first().and_then(|f| f.parent()).map(Path::to_owned) else { return };
        let (pane, touched) = (self.state.pane().id, self.state.pane().touched);
        let stop = self.begin_stoppable();
        self.state.busy += 1;
        self.background(move || {
            let name = match &files[..] {
                [one] if one.is_dir() => title(one),
                [one] => one.file_stem().map_or_else(|| title(one), |s| s.to_string_lossy().into_owned()),
                _ => title(&folder).replace([':', '\\'], ""),
            };
            let to = folder.join(fileops::free_name(&folder, &format!("{name}.zip")));
            let error = archive::pack(&files, &to, &stop).err();
            let made = if error.is_none() { vec![to] } else { vec![] };
            News::Done { outcome: Outcome { made, error, ..Default::default() }, pane, touched, what: What::Packed }
        });
    }

    fn begin_stoppable(&mut self) -> Arc<AtomicBool> {
        // One that was stopped still needs a moment to end, which is not meant for the next one.
        if self.state.stoppable == 0 || self.state.stop.load(Ordering::Relaxed) {
            self.state.stop = Arc::default();
        }
        self.state.stoppable += 1;
        self.state.stop.clone()
    }

    /// One folder after the other, so that a slow disk is not asked for many things at once.
    fn measure(&mut self) {
        let pane = self.state.pane();
        let chosen = pane.selected_entries();
        let of: Vec<&Entry> = if chosen.is_empty() { pane.entries().iter().collect() } else { chosen };
        let folders: Vec<(std::ffi::OsString, PathBuf)> =
            of.into_iter().filter(|e| e.is_folder() && !e.is_link()).map(|e| (e.name.clone(), pane.path_of(e))).collect();
        let (pane, folder) = (pane.id, pane.path.clone());
        if folders.is_empty() {
            return self.state.say("There is no folder to measure".into(), false);
        }
        let stop = self.begin_stoppable();
        let (send, wake) = (self.send.clone(), self.state.wake.clone());
        self.background(move || {
            let mut unread = 0;
            for (name, path) in folders {
                let Some(sum) = listing::measure(&path, &stop) else { break };
                unread += sum.unread;
                let _ = send.send(News::Sized { pane, folder: folder.clone(), name, size: sum.size });
                wake();
            }
            News::MeasuredAll(unread)
        });
    }

    fn new_tab(&mut self, path: PathBuf) {
        let pane = self.state.new_pane(path);
        let at = (self.state.active + 1).min(self.state.tabs.len());
        self.state.tabs.insert(at, Tab { panes: vec![pane], active: 0 });
        self.state.active = at;
    }

    fn close_tab(&mut self, i: usize) {
        if i >= self.state.tabs.len() {
            return;
        }
        // How far a copy is, and what it asks, has to stay in sight.
        if self.state.tabs.len() == 1 && self.state.busy > 0 && self.state.desk.is_none() {
            self.state.closing = true;
            return;
        }
        let tab = self.state.tabs.remove(i);
        self.state.closed.push(tab.pane().path.clone());
        if self.state.active > i || self.state.active == self.state.tabs.len() {
            self.state.active = self.state.active.saturating_sub(1);
        }
        if self.state.tabs.is_empty() {
            // `State` always has a tab.
            let pane = self.state.new_pane(PathBuf::new());
            self.state.tabs.push(Tab { panes: vec![pane], active: 0 });
            self.close();
        }
    }

    fn close(&mut self) {
        // SAFETY: plain query.
        let normal = unsafe { !IsZoomed(self.window.hwnd()).as_bool() && !IsIconic(self.window.hwnd()).as_bool() };
        if self.state.desk.is_none() && self.state.pick.is_none() {
            // Another window may have changed the rest meanwhile.
            if let Some(mut prefs) = Prefs::load() {
                if normal {
                    let a = self.window.area();
                    prefs.window = Some([a.left, a.top, a.right, a.bottom]);
                }
                prefs.size = self.state.prefs.size;
                // Only what is there again next time.
                let folder = |t: &Tab| Some(t.pane().path.clone()).filter(|p| p.is_absolute());
                prefs.last = self.state.tabs.iter().filter_map(folder).take(20).collect();
                prefs.save();
            }
        }
        // Nobody can answer any more.
        self.state.talks.iter().for_each(|t| t.leave());
        self.state.facts_stop.store(true, Ordering::Relaxed);
        // Ends what is read for them.
        (self.state.space, self.state.compare) = (None, None);
        self.window.hide();
        self.closed = true;
    }

    fn change_prefs(&mut self, change: impl FnOnce(&mut Prefs)) {
        let saved = Prefs::load();
        let can_save = saved.is_some() && self.state.pick.is_none();
        if let Some(saved) = saved {
            // Another window may have changed these meanwhile.
            (self.state.prefs.favourites, self.state.prefs.colors) = (saved.favourites, saved.colors);
        }
        change(&mut self.state.prefs);
        if can_save {
            self.state.prefs.save();
        }
        let prefs = self.state.prefs.clone();
        for pane in self.state.all_panes() {
            let filter = pane.order().filter.clone();
            pane.set_order(prefs.order(filter));
        }
    }

    fn put(&mut self, files: Vec<PathBuf>, to: PathBuf, moving: bool, number: Option<u32>) {
        if files.is_empty() || to.as_os_str().is_empty() {
            return;
        }
        if archive::around(&to).is_some() {
            return self.state.say(IN_ARCHIVE.into(), false);
        }
        if moving {
            self.operate(Op::Move { from: files, to }, What::Moved(number));
        } else {
            self.operate(Op::Copy { from: files, to }, What::Copied);
        }
    }

    fn paste(&mut self, to: PathBuf) {
        if !to.as_os_str().is_empty() {
            self.background(move || {
                let (files, cut, number) = transfer::clipboard_files();
                News::Pasted { files, cut, number, to }
            });
        }
    }

    fn do_act(&mut self, act: Act) {
        let home = self.state.pane().is_home();
        let selected = self.state.pane().selected_paths();
        if self.state.desk.is_none() && self.state.pane().is_bin() {
            match act {
                Act::Restore if selected.is_empty() => return,
                Act::Restore => return self.operate(Op::Restore(selected), What::Restored),
                Act::Recycle | Act::Delete if selected.is_empty() => return,
                Act::Recycle | Act::Delete => return self.operate(Op::Purge(selected), What::Deleted),
                // What is in the bin is not opened, as in Explorer.
                _ if act.needs_files() || matches!(act, Act::Extract | Act::OpenSelected) => {
                    return self.state.say("Restore it first".into(), false);
                }
                _ => {}
            }
        }
        // There is no folder in which something could happen.
        let here = matches!(act, Act::Paste | Act::NewFolder) || selected.is_empty() && act.needs_files();
        if self.state.pane().is_list() && here {
            return;
        }
        if self.state.pane().listing.archive.is_some() && act.needs_files() {
            return self.state.say(IN_ARCHIVE.into(), false);
        }
        match act {
            Act::Go(path) => {
                self.state.icons.forget_waiting();
                self.state.pane().go(path);
            }
            Act::OpenSelected => self.open_selected(),
            Act::Back => _ = self.state.pane().step(true),
            Act::Forward => _ = self.state.pane().step(false),
            Act::Up => self.state.pane().up(),
            Act::Refresh => {
                self.load_drives();
                // They were true when they were measured.
                self.state.pane().measured(vec![]);
                self.state.pane().refresh();
            }
            Act::NewTab(path) => self.new_tab(path),
            Act::CloseTab(i) => self.close_tab(i),
            Act::CloseOthers(i) => {
                for other in (0..self.state.tabs.len()).rev().filter(|o| *o != i) {
                    self.close_tab(other);
                }
            }
            Act::MoveTab(from, to) => {
                if from < self.state.tabs.len() && to < self.state.tabs.len() {
                    let tab = self.state.tabs.remove(from);
                    self.state.tabs.insert(to, tab);
                    self.state.active = to;
                }
            }
            Act::ShowTab(i) => self.state.active = i.min(self.state.tabs.len() - 1),
            Act::NextTab(back) => {
                let n = self.state.tabs.len();
                self.state.active = if back { (self.state.active + n - 1) % n } else { (self.state.active + 1) % n };
            }
            Act::Reopen => {
                if let Some(path) = self.state.closed.pop() {
                    self.new_tab(path);
                }
            }
            Act::Split => {
                if self.state.tab().panes.len() > 1 {
                    let tab = self.state.tab();
                    let other = 1 - tab.active.min(1);
                    tab.panes.remove(other);
                    tab.active = 0;
                } else {
                    let path = self.state.pane().path.clone();
                    let pane = self.state.new_pane(path);
                    self.state.tab().panes.push(pane);
                    self.state.tab().active = 1;
                }
            }
            Act::Focus(i) => {
                let tab = self.state.tab();
                tab.active = i.min(tab.panes.len() - 1);
            }
            Act::SortBy(column) => self.change_prefs(|p| {
                // The newest and the largest are what one looks for.
                p.descending = if p.column == column { !p.descending } else { matches!(column, Column::Modified | Column::Size) };
                p.column = column;
            }),
            Act::Hidden => self.change_prefs(|p| p.hidden = !p.hidden),
            Act::Deep => self.change_prefs(|p| p.deep = !p.deep),
            Act::ShowIn(path) => {
                if let (Some(folder), Some(name)) = (path.parent(), path.file_name()) {
                    let pane = self.state.pane();
                    if pane.path == folder {
                        let order = Order { filter: String::new(), ..pane.order().clone() };
                        pane.set_order(order);
                    }
                    pane.go(folder.to_owned());
                    pane.wish_for(vec![name.to_owned()], false);
                }
            }
            Act::View(view) => self.change_prefs(|p| p.view = view),
            Act::Views(at) => view::views_menu(&mut self.state, at),
            Act::SetTag(files, name, on) => self.state.tags.set(&files, &name, on),
            Act::Tag if selected.is_empty() => {}
            Act::Tag => self.state.tagging = Some(ask::Tagging { files: selected, new: String::new() }),
            Act::Colors(path, at) => view::colors_menu(&mut self.state, path, at),
            Act::Color(path, color) => self.change_prefs(|p| {
                match color {
                    Some(color) => p.colors.insert(path, color),
                    None => p.colors.remove(&path),
                };
            }),
            Act::AskRemoveTag(name, at) => view::remove_tag_menu(&mut self.state, name, at),
            Act::RemoveTag(name) => {
                self.state.tags.remove(&name);
                self.state.pane().go(PathBuf::new());
            }
            Act::Change(files, marks, deep, name) => {
                // The window stays until it is done.
                self.state.busy += 1;
                self.background(move || {
                    let failed = fileops::set_marks(&files, marks, deep);
                    News::Changed(files, failed, name)
                });
            }
            Act::Unblock(file) => self.background(move || {
                let error = fileops::unblock(&file).err().map(|e| e.to_string());
                News::Unblocked(file, error)
            }),
            Act::CloseProperties => self.state.facts = None,
            Act::PropertiesOf(path) => self.properties(vec![path], true),
            Act::WindowsPage(path, page) => {
                let window = self.window.id();
                monet_ui::run_modal(move || _ = props::open_page(window, &path, page));
            }
            Act::Verb(verb, files) => self.verb(verb, files),
            Act::CleanUp(drive) => {
                let letter = drive.to_string_lossy().trim_end_matches('\\').to_owned();
                if let Err(error) = std::process::Command::new("cleanmgr.exe").arg("/d").arg(letter).spawn() {
                    self.state.say(format!("The clean-up of Windows did not start: {error}"), false);
                }
            }
            Act::TagThese(files) => self.state.tagging = Some(ask::Tagging { files, new: String::new() }),
            Act::PlaceMenu(path, at) => view::place_menu(&mut self.state, path, at),
            Act::CopyThisPath(path) => {
                clipboard::set_text(&path.to_string_lossy());
                self.state.say("Path copied".into(), false);
            }
            Act::TerminalAt(path) => self.terminal(&path),
            Act::WindowsMenuOf(path, at) => self.windows_menu(at, vec![path]),
            Act::Choose => self.choose(),
            // Saved when the window closes: this comes many times a second.
            Act::Size(size) => self.state.prefs.size = size,
            Act::Copy | Act::Cut if selected.is_empty() => {}
            Act::Copy => {
                self.state.cut.clear();
                self.state.say(format!("{} copied", count(selected.len(), "item")), false);
                transfer::copy(Content::Files(selected.into()), false);
            }
            Act::Cut => {
                self.state.cut = selected.iter().cloned().collect();
                transfer::cut(selected);
            }
            Act::Paste => {
                let to = self.state.pane().path.clone();
                self.paste(to);
            }
            Act::PasteInto(path) => self.paste(path),
            Act::Recycle | Act::Delete if selected.is_empty() => {}
            Act::Recycle => {
                self.operate(Op::Recycle(selected), What::Deleted);
            }
            Act::Delete => {
                self.operate(Op::Delete(selected), What::Deleted);
            }
            Act::Rename if selected.len() > 1 && self.state.desk.is_none() => {
                let pane = self.state.pane();
                let files = pane.selected_entries().iter().map(|e| (pane.path_of(e), e.text.to_string(), e.is_folder())).collect();
                self.state.batch = Some(Batch::new(files));
            }
            Act::Rename => self.state.pane().rename_selected(),
            Act::RenameAll(all) => self.operate(Op::RenameAll(all), What::Renamed),
            Act::Preview => self.change_prefs(|p| p.preview = !p.preview),
            Act::Look => self.state.preview.look = selected.len() == 1,
            Act::Named(path, new) => {
                let changed = path.file_name().is_some_and(|n| n.to_string_lossy() != new);
                if changed && fileops::name_problem(&new).is_none() {
                    self.operate(Op::Rename { path, name: new }, What::Renamed);
                }
            }
            Act::NewFolder if home => {}
            Act::NewFolder => {
                let parent = self.state.pane().path.clone();
                self.operate(Op::NewFolder { parent, name: "New folder".into() }, What::Created);
            }
            Act::SelectAll => self.state.pane().select_all(),
            Act::CopyPath => {
                let folder = self.state.pane().path.clone();
                let paths = if selected.is_empty() { vec![folder] } else { selected };
                clipboard::set_text(&paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\r\n"));
                self.state.say("Path copied".into(), false);
            }
            Act::Terminal => {
                let pane = self.state.pane();
                let one = match &pane.selected_entries()[..] {
                    [e] if e.is_folder() => Some(pane.path_of(e)),
                    _ => None,
                };
                let folder = one.unwrap_or_else(|| pane.path.clone());
                self.terminal(&folder);
            }
            Act::OpenWith | Act::Properties if home => {}
            Act::OpenWith => self.verb("openas", selected),
            Act::Properties => self.properties(selected, false),
            Act::WindowsMenu(_) if home => {}
            Act::WindowsMenu(at) => self.windows_menu(at, selected),
            Act::Undo => {
                let moves = std::mem::take(&mut self.state.undo);
                self.state.message = None;
                if moves.is_empty() {
                    self.state.say("Nothing to undo".into(), false);
                } else {
                    // The last one first, so that a folder is there again before its files.
                    self.operate(Op::Undo(moves.into_iter().rev().collect()), What::Undone);
                }
            }
            Act::Favourite(path) => self.change_prefs(|p| {
                if p.favourites.contains(&path) {
                    p.favourites.retain(|f| *f != path);
                } else {
                    p.favourites.push(path);
                }
            }),
            Act::EditAddress => self.state.address = Some(self.state.pane().path.to_string_lossy().into_owned()),
            Act::Address(input) => {
                self.state.address = None;
                self.visit(&input);
            }
            Act::Find => self.window.mem.focus = view::search_id(),
            Act::Drag => {
                if !selected.is_empty() {
                    self.state.own_drag = true;
                    let window = self.window.id();
                    monet_ui::run_modal(move || {
                        transfer::drag(&Content::Files(selected.into()));
                        // SAFETY: posting to a window that is gone fails harmlessly.
                        let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_DRAG_ENDED, WPARAM(0), LPARAM(0)) };
                    });
                }
            }
            Act::NewWindow => open_window(&self.state.pane().path.clone()),
            Act::CloseMenu => self.state.menu = None,
            // By its name, because folders may open with this program.
            Act::Explorer(target) if target.is_absolute() => {
                if let Err(error) = std::process::Command::new("explorer.exe").arg(&target).spawn() {
                    monet_recovery::log(&format!("could not start Explorer: {error}"));
                }
            }
            Act::Explorer(target) => self.open_in_program(target.to_string_lossy().into_owned()),
            Act::OpenBin => open_window(Path::new(lists::BIN)),
            Act::EmptyBin => self.operate(Op::EmptyBin, What::Deleted),
            Act::Extract => self.extract(selected),
            Act::Pack if selected.is_empty() => {}
            Act::Pack => self.pack(selected),
            Act::Measure => self.measure(),
            // Only in the Recycle Bin, see above.
            Act::Restore => {}
            Act::Usage(path) => {
                let space = space::Space::new(path.clone());
                let (counted, stop) = (space.count.clone(), space.stop.clone());
                self.state.space = Some(space);
                self.background(move || {
                    let tree = monet_platform::space::scan(&path, &counted, &stop);
                    News::Space(path, tree)
                });
            }
            Act::Compare(left, right) => {
                let compare = compare::Compare::new(left.clone(), right.clone());
                let stop = compare.stop.clone();
                self.state.compare = Some(compare);
                self.background(move || {
                    let result = monet_platform::compare::compare(&left, &right, &stop);
                    News::Compared(left, right, result)
                });
            }
            Act::CloseLarge => (self.state.space, self.state.compare) = (None, None),
            Act::Stop => self.state.stop.store(true, Ordering::Relaxed),
            Act::Group(names) => _ = self.state.desk.as_mut().map(|d| d.group(names, None)),
            Act::Ungroup(names) => _ = self.state.desk.as_mut().map(|d| d.take_out(&names, None)),
            Act::OpenGroup(id) => _ = self.state.desk.as_mut().map(|d| d.open_group(Some(id))),
            Act::Dissolve(id) => _ = self.state.desk.as_mut().map(|d| d.dissolve(id)),
            Act::Tidy => {
                if let Some(desk) = &mut self.state.desk {
                    desk.tidy();
                }
            }
            Act::Monet(switch) => {
                // SAFETY: plain call. The settings may come to the front.
                unsafe {
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                }
                if let Err(error) = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg(switch).spawn()) {
                    monet_recovery::log(&format!("could not ask the shell: {error}"));
                }
            }
            Act::Window(what) => {
                // SAFETY: plain calls on the own window.
                unsafe {
                    let hwnd = self.window.hwnd();
                    match what {
                        0 if self.state.busy > 0 => self.state.closing = true,
                        0 => self.close(),
                        1 => _ = ShowWindow(hwnd, if IsZoomed(hwnd).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }),
                        _ => _ = ShowWindow(hwnd, SW_MINIMIZE),
                    }
                }
            }
        }
    }

    /// The path goes to whoever has started this window.
    fn choose(&mut self) {
        let Some(pick) = &self.state.pick else { return };
        let folder = pick.folder;
        let pane = self.state.pane();
        let chosen = match &pane.selected_entries()[..] {
            [e] if e.is_folder() == folder && !e.packed => Some(pane.path_of(e)),
            [] if folder && !pane.is_home() && !pane.is_list() && pane.listing.archive.is_none() => Some(pane.path.clone()),
            _ => None,
        };
        if let Some(path) = chosen {
            print!("{}", path.to_string_lossy());
            self.close();
        }
    }

    /// What takes longer comes later. `outside` is for one that is not among the files of the pane, such as a drive.
    fn properties(&mut self, files: Vec<PathBuf>, outside: bool) {
        let pane = self.state.pane();
        let bin = pane.is_bin();
        let chosen: Vec<Entry> = if outside { vec![] } else { pane.selected_entries().into_iter().cloned().collect() };
        let files = if files.is_empty() { vec![pane.path.clone()] } else { files };
        let drive = self.state.drives.iter().find(|d| files[0] == d.path).cloned();
        let (icon, kind) = match (&chosen[..], &drive) {
            (_, Some(d)) => (view::drive_icon(d.kind), view::drive_kind(d.kind).to_owned()),
            ([e], _) => (view::kind_of(e).0, view::kind_of(e).1),
            ([], _) => (Icon::FOLDER, "Folder".to_owned()),
            (all, _) => (Icon::CONTENT_COPY, count(all.len(), "item")),
        };
        let name = match (&files[..], &drive) {
            (_, Some(d)) => format!("{} ({})", d.name, title(&d.path)),
            ([one], _) => title(one),
            _ => count(files.len(), "item"),
        };
        // Not for places such as "Documents", which Windows knows by their path, and not for what is in the Recycle Bin.
        let can_rename = drive.is_none() && files.len() == 1 && !bin && !self.state.places.iter().any(|p| p.path == files[0]);
        let mut shown = properties::Properties::new(files.clone(), name, icon, kind);
        (shown.can_rename, shown.drive) = (can_rename, drive);
        self.state.facts = Some(shown);
        self.look_at(files);
    }

    fn look_at(&mut self, files: Vec<PathBuf>) {
        // Ended when another one is opened or the dialog is closed.
        let stop = Arc::new(AtomicBool::new(false));
        std::mem::replace(&mut self.state.facts_stop, stop.clone()).store(true, Ordering::Relaxed);
        // Everything on a drive would take minutes, and its use is known anyway.
        if files[0].parent().is_some() {
            let files = files.clone();
            self.background(move || {
                let sum = props::measure(&files, &stop);
                News::Sum(files, sum)
            });
        }
        self.background(move || {
            let facts = Box::new(props::look(&files));
            News::Facts(files, facts)
        });
    }

    fn terminal(&mut self, folder: &Path) {
        if let Err(error) = shellmenu::open_terminal(folder) {
            self.state.say(format!("No terminal: {}", error.message().trim()), false);
        }
    }

    /// Asks for one entry of the menu of Windows.
    fn verb(&mut self, verb: &'static str, items: Vec<PathBuf>) {
        let folder = self.state.pane().path.clone();
        self.background(move || {
            let _ = folder.metadata();
            News::Verb { folder, items, verb }
        });
    }

    fn windows_menu(&mut self, at: Point, items: Vec<PathBuf>) {
        let scale = self.window.scale();
        let mut p = POINT { x: (at.x * scale) as i32, y: (at.y * scale) as i32 };
        // SAFETY: plain call with a live pointer.
        unsafe {
            let _ = ClientToScreen(self.window.hwnd(), &mut p);
        }
        let (folder, extended) = (self.state.pane().path.clone(), modifiers().1);
        self.background(move || {
            let _ = folder.metadata();
            News::Menu { folder, items, at: (p.x, p.y), extended }
        });
    }

    fn news(&mut self) {
        self.pending.store(false, Ordering::Release);
        self.window.dirty = true;
        self.state.icons.receive(&self.gfx);
        while let Ok(news) = self.receive.try_recv() {
            match news {
                News::Wallpaper(seed) => {
                    self.seed = seed;
                    self.retheme();
                }
                News::Icons(pack) => {
                    let new = crate::packs::Replaced::new(pack, &Default::default(), &[]);
                    if new != self.state.icons.replaced {
                        self.state.icons.replaced = new;
                    }
                }
                News::Drives(drives) => self.state.drives = drives,
                News::Found { path, .. } if self.state.desk.is_some() => open_window(&path),
                News::Bin(count) => {
                    if let Some(desk) = &mut self.state.desk {
                        desk.bin = count;
                    }
                }
                News::Places(all) => {
                    if let Some(desk) = &mut self.state.desk {
                        desk.adopt(all);
                    }
                }
                News::Found { path, is_file, pane } => {
                    if let Some(pane) = self.state.all_panes().find(|p| p.id == pane) {
                        let name = path.file_name().filter(|_| is_file).map(ToOwned::to_owned);
                        pane.go(if is_file { path.parent().map(Path::to_owned).unwrap_or_default() } else { path });
                        pane.wish_for(name.into_iter().collect(), false);
                    }
                }
                News::Program(path) => self.open_in_program(path.to_string_lossy().into_owned()),
                News::Rename => self.state.pane().rename_selected(),
                News::Pasted { files, .. } if files.is_empty() => self.state.say("No files to paste".into(), false),
                News::Pasted { files, cut, number, to } => self.put(files, to, cut, cut.then_some(number)),
                News::Done { outcome, pane, touched, what } => self.done(outcome, (pane, touched), &what),
                News::Sized { pane, folder, name, size } => {
                    if let Some(p) = self.state.all_panes().find(|p| p.id == pane && p.path == folder) {
                        p.measured(vec![(name, size)]);
                    }
                }
                News::Facts(files, facts) => {
                    if let Some(shown) = self.state.facts.as_mut().filter(|f| f.files == files) {
                        shown.facts = Some(*facts);
                    }
                }
                News::Sum(files, sum) => {
                    if let Some(shown) = self.state.facts.as_mut().filter(|f| f.files == files && sum.is_some()) {
                        shown.sum = sum;
                    }
                }
                News::Changed(files, failed, name) => {
                    self.state.busy = self.state.busy.saturating_sub(1);
                    if failed > 0 {
                        self.state.say(format!("Windows did not allow it for {}", count(failed, "item")), false);
                    }
                    self.state.all_panes().for_each(|p| p.refresh());
                    if let (Some(name), [file]) = (name, &files[..]) {
                        self.state.act(Act::Named(file.clone(), name));
                    } else if let Some(shown) = self.state.facts.as_mut().filter(|f| f.files == files) {
                        shown.applied();
                        self.look_at(files);
                    }
                }
                News::Unblocked(file, error) => {
                    if let Some(error) = error {
                        self.state.say(error, false);
                    }
                    self.look_at(vec![file]);
                }
                News::Space(path, tree) => {
                    if let Some(space) = self.state.space.as_mut().filter(|s| s.path == path && s.tree.is_none()) {
                        space.tree = tree;
                    }
                }
                News::Compared(left, right, result) => {
                    let shown = self.state.compare.as_mut().filter(|c| c.left == left && c.right == right);
                    if let (Some(compare), Some(result)) = (shown, result) {
                        compare.finish(result);
                    }
                }
                News::MeasuredAll(unread) => {
                    self.state.stoppable = self.state.stoppable.saturating_sub(1);
                    if unread > 0 {
                        self.state
                            .say(format!("{} could not be read, so some sizes are too small", count(unread as usize, "folder")), false);
                    }
                }
                News::Preview(key, loaded) => self.state.preview.receive(&self.gfx, key, loaded),
                News::Say(text) => self.state.say(text, false),
                News::Menu { folder, items, at, extended } => {
                    let (window, wake, send) = (self.window.id(), self.state.wake.clone(), self.send.clone());
                    monet_ui::run_modal(move || {
                        let chosen = shellmenu::show(window, &folder, &items, at, extended);
                        // A drive is not among the files, where the name field is.
                        let listed = items.iter().all(|i| i.parent().is_some());
                        if listed && matches!(chosen, Ok(shellmenu::Chosen::Rename)) {
                            let _ = send.send(News::Rename);
                        }
                        wake();
                    });
                }
                News::Verb { folder, items, verb } => {
                    let (window, wake, send) = (self.window.id(), self.state.wake.clone(), self.send.clone());
                    monet_ui::run_modal(move || {
                        if let Err(error) = shellmenu::invoke(window, &folder, &items, verb) {
                            let _ = send.send(News::Say(error.message().trim().to_owned()));
                        }
                        wake();
                    });
                }
            }
        }
    }

    /// `pane` is where it began, with the state of the selection at that time.
    fn done(&mut self, outcome: Outcome, pane: (u64, u64), what: &What) {
        self.state.busy = self.state.busy.saturating_sub(1);
        self.state.talks.retain(|t| !t.is_finished());
        self.state.tags.moved(&outcome.moved);
        // Only now, because it can fail, and undoing comes along here as well.
        if let Some(desk) = &mut self.state.desk {
            for m in outcome.moved.iter().filter(|m| m.from.parent() == m.to.parent()) {
                if let (Some(old), Some(new)) = (m.from.file_name(), m.to.file_name()) {
                    desk.renamed(&old.to_string_lossy(), &new.to_string_lossy());
                }
            }
        }
        if self.state.prefs.colors.keys().any(|p| tags::follow_all(p, &outcome.moved).is_some()) {
            self.change_prefs(|p| {
                let colors = std::mem::take(&mut p.colors);
                p.colors = colors.into_iter().map(|(p, c)| (tags::follow_all(&p, &outcome.moved).unwrap_or(p), c)).collect();
            });
        }
        if let What::Packed = what {
            self.state.stoppable = self.state.stoppable.saturating_sub(1);
        }
        if let (What::Opened, Some(file)) = (what, outcome.made.first()) {
            self.open_in_program(file.to_string_lossy().into_owned());
        }
        for p in self.state.all_panes() {
            // Drives that are not watched would show the old state.
            p.refresh();
        }
        self.count_bin();
        let made = outcome.made;
        let folder = self.state.pane().path.clone();
        if let Some(desk) = self.state.desk.as_mut().filter(|_| !matches!(what, What::Renamed | What::Undone)) {
            let here: Vec<PathBuf> = made.iter().filter(|m| m.parent().is_some_and(|m| same_path(m, &folder))).cloned().collect();
            desk.expect(&here);
        }
        // The next command would be about files that the user did not choose.
        let quiet = self.state.menu.is_none() && self.state.wants_menu.is_none();
        if let Some(p) = self.state.all_panes().find(|p| (p.id, p.touched) == pane && quiet) {
            let here: Vec<_> = made
                .iter()
                .filter(|m| m.parent().is_some_and(|m| same_path(m, &p.path)))
                .filter_map(|m| m.file_name())
                .map(Into::into)
                .collect();
            if !here.is_empty() {
                p.wish_for(here, matches!(what, What::Created));
            }
        }
        if let What::Moved(number) = what {
            self.state.cut.clear();
            if let (Some(number), false) = (number, made.is_empty()) {
                transfer::clear_after_moving(*number);
            }
        }
        // Only the last operation can be undone, or Ctrl + Z after deleting would move something from long ago.
        // Undoing "Restore" would put it into the folder of the Recycle Bin without telling that.
        self.state.undo = if matches!(what, What::Undone | What::Restored) { vec![] } else { outcome.undo };
        self.state.message = None;
        let undo = !self.state.undo.is_empty();
        if let Some(error) = outcome.error {
            return self.state.say(error, undo);
        }
        let text = match what {
            What::Copied if !made.is_empty() => format!("{} copied", count(made.len(), "item")),
            What::Moved(_) if !made.is_empty() => format!("{} moved", count(made.len(), "item")),
            What::Renamed if undo => "Renamed".to_owned(),
            What::Undone if made.is_empty() => "Could not be undone".to_owned(),
            What::Undone => "Undone".to_owned(),
            What::Restored if !made.is_empty() => format!("{} restored", count(made.len(), "item")),
            What::Extracted(name) if !made.is_empty() => format!("{name} extracted"),
            What::Packed if !made.is_empty() => format!("{} made", title(&made[0])),
            // Windows asks and shows these itself, and does not say how many it was in the end.
            What::Deleted | What::Copied | What::Moved(_) | What::Renamed | What::Created => return,
            What::Restored | What::Extracted(_) | What::Packed | What::Opened => return,
        };
        self.state.say(text, undo);
    }

    fn drop_files(&mut self, files: Vec<PathBuf>, at: Point) {
        self.state.over = None;
        let own = std::mem::take(&mut self.state.own_drag);
        let Some(to) = self.state.target_at(at).cloned() else { return };
        if lists::is_bin(&to) {
            return self.operate(Op::Recycle(files), What::Deleted);
        }
        let mut to = to;
        let group = desk::group_of(&to);
        if group.is_some() {
            to = self.state.pane().path.clone();
        }
        let here = to == self.state.pane().path;
        if let (Some(desk), true, true) = (&mut self.state.desk, own, here) {
            let names: Vec<String> = files.iter().filter_map(|f| Some(f.file_name()?.to_string_lossy().into_owned())).collect();
            if let Some(id) = group {
                return desk.group(names, Some(id));
            }
            if desk.take_out(&names, Some(at)) {
                return;
            }
        }
        if let Some(desk) = self.state.desk.as_mut().filter(|_| here) {
            if own && !modifiers().0 {
                // The icons only get another place.
                let names: Vec<String> = files.iter().filter_map(|f| Some(f.file_name()?.to_string_lossy().into_owned())).collect();
                let way = desk.distance(at);
                return desk.move_by(&names, way);
            }
            desk.new_at(at);
        }
        // Let go on one of the dragged folders: the others would vanish into it.
        if files.iter().any(|f| same_path(f, &to)) {
            return;
        }
        let from = files.first().filter(|_| own).and_then(|f| f.parent());
        let moving = moves(from, &to, modifiers());
        // Let go where it began.
        let files: Vec<PathBuf> = files.into_iter().filter(|f| !(moving && f.parent().is_some_and(|p| same_path(p, &to)))).collect();
        self.put(files, to, moving, None);
    }
}

/// The place from last time when it is still on a display, otherwise the middle of the main one.
fn place(last: Option<[i32; 4]>) -> RECT {
    // SAFETY: plain queries with live pointers.
    unsafe {
        let work = |p: POINT| {
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info);
            info.rcWork
        };
        if let Some([left, top, right, bottom]) = last
            && right - left >= 400
            && bottom - top >= 300
        {
            let middle = POINT { x: (left + right) / 2, y: top + 20 };
            let w = work(middle);
            if (w.left..w.right).contains(&middle.x) && (w.top..w.bottom).contains(&middle.y) {
                return RECT { left, top, right, bottom };
            }
        }
        let w = work(POINT::default());
        let (wide, high) = (w.right - w.left, w.bottom - w.top);
        let (dx, dy) = ((wide / 5).max(20), (high / 7).max(20));
        RECT { left: w.left + dx, top: w.top + dy, right: w.right - dx, bottom: w.bottom - dy }
    }
}

impl App for Files {
    fn event(&mut self, _: isize, event: Event) {
        const WM_DEVICECHANGE: u32 = 0x219;
        match event {
            // How far a copy is, and what it asks, has to stay in sight.
            Event::Close if self.state.busy > 0 && self.state.desk.is_none() => {
                self.state.closing = true;
                self.window.dirty = true;
            }
            Event::Close => self.close(),
            Event::System { msg: WM_WAKE, .. } => self.news(),
            Event::System { msg: WM_DRAG_ENDED, .. } => self.state.own_drag = false,
            Event::System { msg: WM_GROUND, .. } => self.check_ground(),
            Event::System { msg: WM_BIN, .. } => _ = self.bin_at.get_or_insert(Instant::now() + Duration::from_millis(400)),
            Event::System { msg, .. } if msg == self.msg_reload => {
                if self.state.desk.is_some() {
                    self.reload_desktop();
                } else {
                    self.reload_config();
                }
            }
            Event::Resized if self.state.desk.is_some() => {
                self.move_back();
                self.window.input(event);
            }
            Event::System { msg: WM_DISPLAYCHANGE, .. } if self.state.desk.is_some() => self.place_icons(),
            Event::System { msg: WM_SETTINGCHANGE, wparam, .. } if self.state.desk.is_some() => {
                if wparam as u32 == SPI_SETWORKAREA.0 {
                    self.place_icons();
                }
            }
            Event::System { msg: WM_DEVICECHANGE, .. } if self.state.desk.is_some() => {}
            Event::System { msg: WM_DEVICECHANGE, .. } => self.load_drives(),
            Event::System { msg: WM_SETTINGCHANGE, .. } => {
                self.state.config = Config::load();
                self.load_wallpaper();
                self.retheme();
            }
            Event::System { msg: WM_ENDSESSION, wparam, .. } if wparam != 0 => self.close(),
            Event::System { .. } => {}
            Event::Drag(at) => {
                self.state.over = at;
                self.window.dirty = true;
            }
            Event::Drop(files, at) => {
                self.drop_files(files, at);
                self.window.dirty = true;
            }
            event => {
                if let Event::PointerDown(..) = event {
                    self.state.own_drag = false;
                }
                if let Event::Activated(true) = event
                    && self.state.desk.is_none()
                {
                    // Another window may have changed them.
                    self.state.tags = Tags::load();
                    // The colours may have been changed in the shell meanwhile.
                    self.reload_config();
                }
                self.window.input(event);
                if self.window.mem.has_action() {
                    self.draw();
                }
            }
        }
    }

    fn frame(&mut self) -> Next {
        let now = Instant::now();
        if self.closed {
            // A copy that runs would be cut off in the middle.
            let busy = self.state.busy > 0 || self.process.is_held();
            return if busy { Next::Wait(Some(now + Duration::from_secs(1))) } else { Next::Quit };
        }
        if self.state.closing && self.state.busy == 0 {
            self.close();
            return Next::Wait(Some(now));
        }
        if self.state.message.as_ref().is_some_and(|m| m.until <= now) {
            self.state.message = None;
            self.window.dirty = true;
        }
        if self.window.is_visible() && (self.window.dirty || self.window.mem.wake.is_some_and(|t| t <= now)) {
            self.draw();
            self.trim_at = Some(now + Duration::from_secs(5));
        }
        if self.bin_at.is_some_and(|t| t <= now) {
            self.bin_at = None;
            self.count_bin();
            self.state.all_panes().filter(|p| p.is_bin()).for_each(|p| p.refresh());
        }
        if self.trim_at.is_some_and(|t| t <= now) {
            self.trim_at = None;
            self.gfx.trim();
        }
        if self.window.is_visible() && self.window.dirty {
            return Next::Animate;
        }
        let timers = [self.bin_at, self.trim_at, self.state.message.as_ref().map(|m| m.until), self.window.mem.wake];
        Next::Wait(timers.into_iter().flatten().min())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_as_people_paste_them() {
        // SAFETY: no other test reads this name.
        unsafe { std::env::set_var("MONET_TEST_PLACE", r"D:\here") };
        assert_eq!(parse_address(r#" "%MONET_TEST_PLACE%\a b" "#), Path::new(r"D:\here\a b"));
        assert_eq!(parse_address(r"C:\100% sure\%nothing%"), Path::new(r"C:\100% sure\%nothing%"));
        let for_windows = |p: &str| for_windows(Path::new(p));
        // Windows makes this of "D:\" in a command line.
        assert_eq!(parse_address("D:\""), PathBuf::from("D:\\"));
        assert!(for_windows("shell:startup") && for_windows(r"\\server") && for_windows(r"\\server\"));
        assert!(!for_windows(r"\\server\share") && !for_windows(r"C:\") && !for_windows(r"\\?\C:\a"));
        assert_eq!((parse_address("c:"), parse_address("")), (PathBuf::from(r"c:\"), PathBuf::new()));
    }

    #[test]
    fn edited_copies_are_known() {
        let folder = std::env::temp_dir().join(format!("monet edited {}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = fs::File::create(folder.join("a.txt")).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(9999)).unwrap();
        assert!(!is_edited(&folder));
        file.set_modified(std::time::SystemTime::now() + Duration::from_secs(1)).unwrap();
        assert!(is_edited(&folder));
        drop(file);
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn titles_and_drives() {
        let t = |p: &str| title(Path::new(p));
        assert_eq!(
            (t(""), t(r"C:\"), t(r"C:\a\b"), t(r"\\server\share")),
            ("Home".into(), "C:".into(), "b".into(), r"\\server\share".into())
        );
        assert!(same_drive(Path::new(r"c:\a"), Path::new(r"C:\b")) && !same_drive(Path::new(r"C:\a"), Path::new(r"D:\a")));
        let (from, to) = (Some(Path::new(r"C:\a")), Path::new(r"c:\b"));
        assert!(moves(from, to, (false, false)) && !moves(from, to, (true, false)) && !moves(None, to, (false, false)));
        assert!(!moves(from, Path::new(r"D:\b"), (false, false)) && moves(from, Path::new(r"D:\b"), (false, true)));
        assert_eq!((count(1, "item"), count(3, "item")), ("1 item".into(), "3 items".into()));
    }

    #[test]
    fn preferences_survive_the_file() {
        let p = Prefs { favourites: vec![r"C:\ä".into()], column: Column::Size, window: Some([1, 2, 3, 4]), ..Default::default() };
        assert_eq!(toml::from_str::<Prefs>(&toml::to_string(&p).unwrap()).unwrap(), p);
    }
}
