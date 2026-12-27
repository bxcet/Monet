//! State shared by all views, and the actions they can ask for.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use monet_material::{Color, Scheme, motion, shape};
use monet_media::{
    audio::{AudioService, AudioState},
    now_playing::{NowPlaying, NowPlayingService},
};
use monet_platform::{
    Image,
    apps::App,
    bluetooth::BluetoothService,
    brightness::BrightnessService,
    clipboard::{ClipboardService, Content},
    files::FileSearch,
    icons::{IconLoader, IconSource},
    network::NetworkService,
    notifications::NotificationService,
    session::{PowerAction, User},
    stats::Stats,
    tray::{TrayClick, TrayIcon},
    uninstall::Uninstaller,
    usage::UsageService,
    windows_list::{OpenWindow, WindowList, resolve_app_id},
};
use monet_prayer::Timetable;
use monet_search::{Item, Matcher};
use monet_ui::{Bitmap, Gfx, Icon, Id, Info, Rect, Response, Sense, Ui, id};
use monet_weather::WeatherService;

use crate::{
    config::{CardKind, Config, IconStyle, Usage, Widget},
    settings::Page,
    shelf::Shelf,
    time::Zone,
    timers::Timers,
    tint,
    wallpaper::{
        Wallpapers,
        page::{Key, Pick},
    },
};

#[derive(Clone, Debug)]
pub enum Action {
    /// Opens the panel, or closes it when it is open. The rectangle is the origin in the view's dp.
    Toggle(Panel, Rect),
    ClosePanel,
    /// Lets the user choose the folder with lyrics.
    PickLyrics,
    /// Lets the user choose the folder of an icon pack, or a picture for one app.
    PickIcons,
    PickIcon(String),
    ForgetIcon(String),
    Settings(Page),
    /// 0 closes, 1 maximises or restores, 2 minimises.
    SettingsWindow(u8),
    Launch(String),
    Nothing,
    /// Copies it and puts it into the program that was in front.
    Paste(Content, bool),
    /// Types it there, without the clipboard.
    Insert(String),
    /// A command, whether with the rights of an administrator, and whether its console stays open.
    Run(String, bool, bool),
    HideInStart(String, bool),
    /// Opens the uninstaller of an app, or removes a package without another question.
    Uninstall(Uninstaller, String),
    /// Asks before a package goes. Only the Start menu understands it.
    AskUninstall(Uninstaller, String),
    LaunchAsAdmin(String),
    Open(String),
    ShowInFolder(PathBuf),
    Activate(isize),
    Minimize(isize),
    CloseWindow(isize),
    ClosePreview,
    /// One of the numbers in `keys.rs`.
    Switch(usize),
    SwitchTo(isize),
    HideBanner(u32),
    TimersChanged,
    ShelfChanged,
    /// Puts the files of the clipboard on the shelf.
    ShelfPaste,
    /// The user drags something out of Monet.
    DragOut(Content),
    PinToTaskbar(String, bool),
    PinToStart(String, bool),
    Power(PowerAction),
    /// A click on a tray icon, with its place in the view.
    Tray(u64, TrayClick, Rect),
    Copy(String),
    /// The configuration was edited: apply and save it.
    ConfigChanged,
    ShowDesktop,
    /// A window of the file manager.
    Files,
    /// Another program of Monet.
    Program(&'static crate::programs::Program),
    ArrangeCards(bool),
    AddCard(CardKind),
    RemoveCard(u32),
    /// Opens a dialog of Windows for the wallpaper page.
    PickForWallpaper(Pick),
    /// Reads the pictures that the wallpaper page shows.
    PreviewWallpaper(Key),
    /// Opens the editor for the mask of a picture. `true` leaves out what was painted before.
    PaintMask(PathBuf, bool),
    /// The editor is done.
    KeepMask,
    /// Asks for a CSV file with prayer times.
    ImportTimetable,
    Restart,
    Quit,
}

#[derive(Clone, Debug)]
pub struct MenuItem {
    pub icon: Icon,
    pub label: String,
    pub action: Action,
}

pub fn item(icon: Icon, label: impl Into<String>, action: Action) -> MenuItem {
    MenuItem { icon, label: label.into(), action }
}

/// Groups of items, separated by lines.
pub type Menu = Vec<Vec<MenuItem>>;

#[derive(Clone, Debug)]
pub enum Panel {
    Start,
    NowPlaying,
    Volume,
    Calendar,
    Tray,
    Weather,
    Prayer,
    Brightness,
    Quick,
    Timers,
    Clipboard,
    Shelf,
    Usage,
    Notifications,
    Emoji,
    Run,
    Menu(Menu),
}

/// One button of the taskbar: a pinned app, a running app, or both.
#[derive(Clone, Debug)]
pub struct Group {
    pub app: String,
    pub name: String,
    pub icon: IconSource,
    pub windows: Vec<OpenWindow>,
    pub pinned: bool,
}

pub struct Artwork {
    pub bitmap: Bitmap,
    pub scheme: Option<Scheme>,
}

pub struct Cx {
    pub config: Config,
    pub wallpapers: Wallpapers,
    pub scheme: Scheme,
    pub apps: Arc<Vec<App>>,
    pub apps_loaded: bool,
    pub items: Vec<Item>,
    pub settings_items: Vec<Item>,
    pub matcher: Matcher,
    pub usage: Usage,
    pub windows: Arc<WindowList>,
    pub groups: Vec<Group>,
    pub audio: AudioService,
    pub sound: Arc<AudioState>,
    pub media: NowPlayingService,
    pub track: Option<Arc<NowPlaying>>,
    pub art: Option<Artwork>,
    /// Of the song that plays: what it was looked for with, and what was found.
    pub lyrics: (String, Option<Arc<crate::lyrics::Lyrics>>),
    pub lyrics_open: bool,
    pub equaliser: crate::equaliser::EqualiserState,
    /// The same for a cover that is larger than the one that Windows has.
    pub cover: (String, Option<Bitmap>),
    pub profiles: crate::profiles::Profiles,
    /// What the rules of profiles look at.
    pub now: crate::profiles::Now,
    pub files: FileSearch,
    pub icons: Icons,
    pub user: User,
    pub avatar: Option<Bitmap>,
    pub power: Vec<PowerAction>,
    pub stats: Stats,
    /// Processor and memory of the last minutes, for the graph on the desktop.
    pub history: VecDeque<(f32, f32)>,
    /// The widgets on the desktop are moved and not used.
    pub arranging: bool,
    /// The names that Windows gives the displays, the main one first and empty.
    pub displays: Vec<String>,
    pub timers: Timers,
    pub shelf: Shelf,
    /// Files are dragged over the shelf on the taskbar.
    pub shelf_over: bool,
    /// These exist only while they are used.
    pub weather: Option<WeatherService>,
    pub brightness: Option<BrightnessService>,
    pub network: Option<NetworkService>,
    pub bluetooth: Option<BluetoothService>,
    pub clipboard: Option<ClipboardService>,
    pub notifications: Option<NotificationService>,
    /// Notifications that are not new any more. `None` until the first list is there.
    pub seen_notifications: Option<HashSet<u32>>,
    /// Usage limits of Claude and Codex.
    pub limits: Option<UsageService>,
    /// Pictures of the clipboard history, by entry.
    pub clip_bitmaps: HashMap<u64, Bitmap>,
    pub timetable: Option<Timetable>,
    /// Time zone of the chosen place.
    pub zone: Zone,
    /// Empty while Windows shows its own tray.
    pub tray: Vec<TrayIcon>,
    /// Uploaded tray icons with the picture and the colour they were made from.
    pub tray_bitmaps: HashMap<u64, (Arc<Image>, u32, Bitmap)>,
    /// Where the bar drew tray icons. Id 0 is the button that opens the rest.
    pub tray_places: Vec<(u64, Rect)>,
    /// The panel that is open and not closing.
    pub open: Option<&'static str>,
    pub actions: Vec<Action>,
    /// Tooltips of the regions drawn in the current frame.
    pub tips: Vec<(Id, String)>,
    /// Where each widget was drawn last.
    pub places: HashMap<Widget, Rect>,
    /// Widgets that have no room, for each display.
    pub left_out: HashMap<isize, Vec<Widget>>,
    /// App button that is being dragged, whether it moved, and on which display.
    pub drag: Option<(String, bool, isize)>,
    pub safe_mode: bool,
}

impl Panel {
    pub fn name(&self) -> &'static str {
        match self {
            Panel::Start => "start",
            Panel::NowPlaying => "now-playing",
            Panel::Volume => "volume",
            Panel::Calendar => "calendar",
            Panel::Tray => "tray",
            Panel::Weather => "weather",
            Panel::Prayer => "prayer",
            Panel::Brightness => "brightness",
            Panel::Quick => "quick",
            Panel::Timers => "timer",
            Panel::Clipboard => "clipboard",
            Panel::Emoji => "emoji",
            Panel::Run => "run",
            Panel::Shelf => "shelf",
            Panel::Usage => "usage",
            Panel::Notifications => "notifications",
            Panel::Menu(_) => "menu",
        }
    }
}

impl Cx {
    /// The best picture of the song that plays.
    pub fn cover(&self) -> Option<&Bitmap> {
        self.cover.1.as_ref().or(self.art.as_ref().map(|a| &a.bitmap))
    }

    pub fn act(&mut self, action: Action) {
        self.actions.push(action);
    }

    pub fn app(&self, id: &str) -> Option<&App> {
        self.apps.iter().find(|a| a.id == id)
    }

    /// Rebuilds the taskbar buttons from the pins and the open windows.
    pub fn regroup(&mut self) {
        let pins = self.config.taskbar.pinned.clone().unwrap_or_default();
        let mut groups: Vec<Group> = pins
            .into_iter()
            .filter_map(|id| {
                let app = self.app(&id)?;
                Some(Group { app: id.clone(), name: app.name.clone(), icon: IconSource::App(id), windows: vec![], pinned: true })
            })
            .collect();
        for w in &self.windows.windows {
            let known = resolve_app_id(w, &self.apps);
            let key = known.clone().unwrap_or_else(|| w.app_id.clone());
            if let Some(g) = groups.iter_mut().find(|g| g.app == key) {
                g.windows.push(w.clone());
                continue;
            }
            let (name, icon) = match known.as_deref().and_then(|id| self.app(id)) {
                Some(app) => (app.name.clone(), IconSource::App(app.id.clone())),
                None => (w.title.clone(), IconSource::Window(w.hwnd)),
            };
            groups.push(Group { app: key, name, icon, windows: vec![w.clone()], pinned: false });
        }
        self.groups = groups;
    }

    /// Draws an icon, faded in when it arrives.
    pub fn draw_icon(&mut self, ui: &mut Ui, source: &IconSource, r: Rect) {
        let round = if self.config.appearance.icons == IconStyle::Themed { r.w * 0.28 } else { 0.0 };
        if !self.icons.draw(ui, source, r, round, true) && self.icons.is_missing(ui, source, r) {
            ui.icon(r, Icon::WEB_ASSET, r.w * 0.8, 0.0, ui.s.on_surface_variant);
        }
    }

    pub fn is_tray_pinned(&self, icon: &TrayIcon) -> bool {
        self.config.taskbar.tray_pinned.contains(&icon.app)
    }

    /// Draws a tray icon in the middle of `cell` and reports clicks on it.
    pub fn tray_icon(&mut self, ui: &mut Ui, icon: &TrayIcon, cell: Rect) -> Response {
        let label = if icon.tooltip.is_empty() { &icon.app } else { &icon.tooltip };
        let resp = ui.interact(id(("tray", icon.id)), cell, Sense::CLICK | Sense::DRAG, Info::button(label));
        let radius = ui.press_morph(&resp, shape::M, shape::S);
        ui.state_layer(&resp, cell, radius, ui.s.on_surface);
        let color = ui.s.on_surface.to_rgb();
        let current =
            |(from, tint, _): &(Arc<Image>, u32, Bitmap)| icon.image.as_ref().is_some_and(|i| Arc::ptr_eq(i, from)) && *tint == color;
        if !self.tray_bitmaps.get(&icon.id).is_some_and(current)
            && let Some(image) = &icon.image
        {
            let recolored = tint::single_color(image, ui.s.on_surface);
            let pixels = recolored.as_ref().unwrap_or(image);
            if let Some(bitmap) = ui.gfx.bitmap(pixels.width, pixels.height, &pixels.bgra) {
                self.tray_bitmaps.insert(icon.id, (image.clone(), color, bitmap));
            }
        }
        match self.tray_bitmaps.get(&icon.id) {
            Some((image, _, bitmap)) => {
                // Small icons keep their pixels, because scaling 16 to 20 would blur them.
                let size = (image.width as f32 / ui.scale).clamp(14.0, 20.0);
                let px = |v: f32| (v * ui.scale).round() / ui.scale;
                let at = cell.centered(size, size);
                ui.image(bitmap, Rect { x: px(at.x), y: px(at.y), ..at }, 0.0, 1.0);
            }
            None => ui.icon(cell, Icon::WEB_ASSET, 18.0, 0.0, ui.s.on_surface_variant),
        }
        for (clicked, click) in
            [(resp.clicked, TrayClick::Left), (resp.right_clicked, TrayClick::Right), (resp.middle_clicked, TrayClick::Middle)]
        {
            if clicked {
                self.act(Action::Tray(icon.id, click, cell));
            }
        }
        resp
    }

    pub fn tip(&mut self, id: Id, text: impl Into<String>) {
        self.tips.push((id, text.into()));
    }
}

pub enum Slot {
    Loading,
    Missing,
    Ready(Bitmap),
}

/// Uploaded application icons, loaded on first use.
pub struct Icons {
    loader: IconLoader,
    slots: HashMap<(IconSource, u32), Slot>,
    /// Plate and glyph colours when icons follow the theme.
    pub tint: Option<(Color, Color)>,
    /// Icons that have another picture.
    pub replaced: crate::packs::Replaced,
}

/// More than all visible icons of a large Start menu. At 48 px this is about 5 MB.
const MAX_ICONS: usize = 600;

impl Icons {
    pub fn new(loader: IconLoader) -> Self {
        Self { loader, slots: HashMap::new(), tint: None, replaced: Default::default() }
    }

    fn get(&mut self, source: &IconSource, px: u32) -> &Slot {
        if self.slots.len() > MAX_ICONS {
            self.slots.clear();
        }
        let loader = &self.loader;
        self.slots.entry((source.clone(), px)).or_insert_with(|| {
            loader.request(source.clone(), px);
            Slot::Loading
        })
    }

    fn px(ui: &Ui, r: Rect) -> u32 {
        (r.w * ui.scale).round() as u32
    }

    /// Returns whether there is something to draw already. `ask` is false while asking for it is not worth it.
    pub fn draw(&mut self, ui: &mut Ui, source: &IconSource, r: Rect, round: f32, ask: bool) -> bool {
        // A picture that cannot be read is no reason to show nothing.
        let px = Self::px(ui, r);
        let missing = |o: &IconSource| matches!(self.slots.get(&(o.clone(), px)), Some(Slot::Missing));
        let other = self.replaced.of(source).filter(|o| !missing(o));
        let source = other.as_ref().unwrap_or(source);
        let px = Self::px(ui, r);
        if !ask && !self.slots.contains_key(&(source.clone(), px)) {
            return false;
        }
        let fade = id(("icon", source, px));
        match self.get(source, px) {
            Slot::Loading => {
                ui.snap(fade, 0, 0.0);
                false
            }
            Slot::Missing => false,
            Slot::Ready(bitmap) => {
                let bitmap = bitmap.clone();
                let alpha = ui.spring(fade, 0, 1.0, motion::SLOW_EFFECTS);
                ui.image(&bitmap, r, round, alpha);
                true
            }
        }
    }

    /// There is no such icon, as far as known.
    pub fn is_missing(&self, ui: &Ui, source: &IconSource, r: Rect) -> bool {
        // A picture that cannot be read is no reason to show nothing.
        let px = Self::px(ui, r);
        let missing = |o: &IconSource| matches!(self.slots.get(&(o.clone(), px)), Some(Slot::Missing));
        let other = self.replaced.of(source).filter(|o| !missing(o));
        let source = other.as_ref().unwrap_or(source);
        matches!(self.slots.get(&(source.clone(), Self::px(ui, r))), Some(Slot::Missing))
    }

    /// Uploads what the loader finished.
    pub fn receive(&mut self, gfx: &Gfx) {
        for (source, px, image) in self.loader.take_ready() {
            let picture = matches!(source, IconSource::Thumbnail(_));
            let image: Option<Image> = match self.tint {
                Some((plate, glyph)) if !picture => image.map(|i| tint::themed(&i, plate, glyph)),
                _ => image,
            };
            let slot = image.and_then(|i| gfx.bitmap(i.width, i.height, &i.bgra)).map_or(Slot::Missing, Slot::Ready);
            self.slots.insert((source, px), slot);
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
    }

    /// For a view that shows something else now.
    pub fn forget_waiting(&mut self) {
        self.loader.forget_waiting();
        self.slots.retain(|_, s| !matches!(s, Slot::Loading));
    }
}

/// `m:ss` or `h:mm:ss`
pub fn duration_text(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
