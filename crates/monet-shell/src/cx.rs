//! State shared by all views, and the actions they can ask for.

use std::{collections::HashMap, path::PathBuf, sync::Arc, time::Duration};

use monet_material::{Color, Scheme, motion};
use monet_media::{
    audio::{AudioService, AudioState},
    now_playing::{NowPlaying, NowPlayingService},
};
use monet_platform::{
    Image,
    apps::App,
    files::FileSearch,
    icons::{IconLoader, IconSource},
    session::{PowerAction, User},
    stats::Stats,
    windows_list::{OpenWindow, WindowList, resolve_app_id},
};
use monet_search::{Item, Matcher};
use monet_ui::{Bitmap, Gfx, Icon, Id, Rect, Ui, id};

use crate::{
    config::{Config, IconStyle, Usage, Widget},
    settings::Page,
    tint,
};

#[derive(Clone, Debug)]
pub enum Action {
    /// Opens the panel, or closes it when it is open. The rectangle is the origin in the view's dp.
    Toggle(Panel, Rect),
    ClosePanel,
    Settings(Page),
    /// 0 closes, 1 maximises or restores, 2 minimises.
    SettingsWindow(u8),
    Launch(String),
    LaunchAsAdmin(String),
    Open(String),
    ShowInFolder(PathBuf),
    Activate(isize),
    Minimize(isize),
    CloseWindow(isize),
    PinToTaskbar(String, bool),
    PinToStart(String, bool),
    Power(PowerAction),
    Copy(String),
    /// The configuration was edited: apply and save it.
    ConfigChanged,
    ShowDesktop,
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
    pub files: FileSearch,
    pub icons: Icons,
    pub user: User,
    pub avatar: Option<Bitmap>,
    pub power: Vec<PowerAction>,
    pub stats: Stats,
    /// The panel that is open and not closing.
    pub open: Option<&'static str>,
    pub actions: Vec<Action>,
    /// Tooltips of the regions drawn in the current frame.
    pub tips: Vec<(Id, String)>,
    /// Where each widget was drawn last.
    pub places: HashMap<Widget, Rect>,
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
            Panel::Menu(_) => "menu",
        }
    }
}

impl Cx {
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
        let px = (r.w * ui.scale).round() as u32;
        let fade = id(("icon", source, px));
        match self.icons.get(source, px) {
            Slot::Loading => {
                ui.snap(fade, 0, 0.0);
            }
            Slot::Missing => ui.icon(r, Icon::WEB_ASSET, r.w * 0.8, 0.0, ui.s.on_surface_variant),
            Slot::Ready(bitmap) => {
                let bitmap = bitmap.clone();
                let alpha = ui.spring(fade, 0, 1.0, motion::SLOW_EFFECTS);
                let round = if self.config.appearance.icons == IconStyle::Themed { r.w * 0.28 } else { 0.0 };
                ui.image(&bitmap, r, round, alpha);
            }
        }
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
}

/// More than all visible icons of a large Start menu. At 48 px this is about 5 MB.
const MAX_ICONS: usize = 600;

impl Icons {
    pub fn new(loader: IconLoader) -> Self {
        Self { loader, slots: HashMap::new(), tint: None }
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

    /// Uploads what the loader finished.
    pub fn receive(&mut self, gfx: &Gfx) {
        for (source, px, image) in self.loader.take_ready() {
            let image: Option<Image> = match self.tint {
                Some((plate, glyph)) => image.map(|i| tint::themed(&i, plate, glyph)),
                None => image,
            };
            let slot = image.and_then(|i| gfx.bitmap(i.width, i.height, &i.bgra)).map_or(Slot::Missing, Slot::Ready);
            self.slots.insert((source, px), slot);
        }
    }

    pub fn clear(&mut self) {
        self.slots.clear();
    }
}

/// `m:ss` or `h:mm:ss`
pub fn duration_text(d: Duration) -> String {
    let s = d.as_secs();
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
