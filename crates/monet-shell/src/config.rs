//! User configuration: one human-readable TOML file, always written as a whole.

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    io::{self, Write},
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use monet_material::Variant;
use monet_platform::{
    desktop::Fit,
    equaliser::{Band, MOST},
};
use monet_prayer::{Asr, HighLatitude, Method, Settings as Calculation};
use serde::{Deserialize, Serialize};

/// 2 added the tray widget, 3 the quick settings widget, 4 the end that shows the desktop, and hides the Windows taskbar.
pub const VERSION: u32 = 4;
pub const DEFAULT_SEED: u32 = 0x4c6fd8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IconStyle {
    #[default]
    Original,
    Themed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Appearance {
    pub mode: Mode,
    /// Take the accent colour from the wallpaper when it is an image.
    pub wallpaper_color: bool,
    /// `#rrggbb`
    pub accent: String,
    pub variant: Variant,
    /// -1 to 1
    pub contrast: f32,
    pub oled_black: bool,
    pub icons: IconStyle,
    /// Folder with pictures that are named like programs. Empty for none.
    pub icon_pack: PathBuf,
    /// Pictures that the user chose for single apps.
    pub own_icons: std::collections::BTreeMap<String, PathBuf>,
    pub animation_speed: f32,
    pub reduced_motion: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            mode: Mode::Auto,
            wallpaper_color: true,
            accent: format!("#{DEFAULT_SEED:06x}"),
            variant: Variant::TonalSpot,
            contrast: 0.0,
            oled_black: false,
            icons: IconStyle::Original,
            icon_pack: PathBuf::new(),
            own_icons: Default::default(),
            animation_speed: 1.0,
            reduced_motion: false,
        }
    }
}

/// Reads `#rrggbb`.
pub fn hex(text: &str) -> Option<u32> {
    let digits = text.trim().trim_start_matches('#');
    u32::from_str_radix(digits, 16).ok().filter(|_| digits.len() == 6)
}

impl Appearance {
    pub fn seed(&self) -> u32 {
        hex(&self.accent).unwrap_or(DEFAULT_SEED)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Widget {
    Start,
    Search,
    Apps,
    NowPlaying,
    Tray,
    Weather,
    Prayer,
    Brightness,
    Volume,
    QuickSettings,
    System,
    Timer,
    Text,
    Clipboard,
    Shelf,
    Usage,
    Notifications,
    Clock,
    ShowDesktop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Hide {
    #[default]
    Never,
    /// Whenever the mouse is somewhere else.
    Always,
    /// While a window lies over its place.
    Covered,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Pace {
    AtOnce,
    Slow,
    #[default]
    Normal,
    Fast,
}

/// A taskbar that slides away.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct AutoHide {
    pub when: Hide,
    /// Milliseconds that the mouse has to stay at the edge.
    pub show_after: u32,
    /// Milliseconds after the mouse has left.
    pub hide_after: u32,
    /// Height in dp of the strip at the edge that calls it.
    pub edge: f32,
    pub pace: Pace,
    /// A line at the edge while it is away.
    pub line: bool,
    /// It comes when a program asks for attention.
    pub attention: bool,
}

impl Default for AutoHide {
    fn default() -> Self {
        Self { when: Hide::Never, show_after: 100, hide_after: 500, edge: 2.0, pace: Pace::Normal, line: false, attention: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Taskbar {
    pub height: f32,
    pub floating: bool,
    pub all_monitors: bool,
    /// Hide the Windows taskbar while Monet runs.
    pub replace_windows_taskbar: bool,
    pub auto_hide: AutoHide,
    /// Widgets grow until no room is left between them.
    pub fill: bool,
    pub left: Vec<Widget>,
    pub center: Vec<Widget>,
    pub right: Vec<Widget>,
    /// Application ids. `None` until the first start, which copies the pins of the Windows taskbar.
    pub pinned: Option<Vec<String>>,
    /// Programs whose tray icons are always visible, by file name.
    pub tray_pinned: Vec<String>,
}

impl Default for Taskbar {
    fn default() -> Self {
        Self {
            height: 56.0,
            floating: false,
            all_monitors: true,
            replace_windows_taskbar: true,
            auto_hide: AutoHide::default(),
            fill: false,
            left: vec![Widget::Start, Widget::Search, Widget::Apps],
            center: vec![Widget::NowPlaying],
            right: vec![Widget::Tray, Widget::System, Widget::Volume, Widget::QuickSettings, Widget::Clock, Widget::ShowDesktop],
            pinned: None,
            tray_pinned: vec![],
        }
    }
}

impl Taskbar {
    pub fn shows(&self, widget: Widget) -> bool {
        self.zones().iter().any(|z| z.contains(&widget))
    }

    /// Adds the widget in the middle, or removes it.
    pub fn set_shown(&mut self, widget: Widget, shown: bool) {
        if shown && !self.shows(widget) {
            self.center.push(widget);
        } else if !shown {
            self.zones_mut().into_iter().for_each(|z| z.retain(|w| *w != widget));
        }
    }

    pub fn zones(&self) -> [&Vec<Widget>; 3] {
        [&self.left, &self.center, &self.right]
    }

    pub fn zones_mut(&mut self) -> [&mut Vec<Widget>; 3] {
        [&mut self.left, &mut self.center, &mut self.right]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    /// Over its button.
    #[default]
    Button,
    Left,
    Middle,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Start {
    pub pinned: Option<Vec<String>>,
    /// Apps that are only found by a search.
    pub hidden: Vec<String>,
    /// A press of the Windows key alone opens Monet's Start instead of the Windows one.
    pub windows_key: bool,
    pub place: Place,
    pub columns: u32,
    pub height: f32,
    pub icon: f32,
    pub names: bool,
    /// Rows instead of tiles.
    pub list: bool,
    /// The search field is below the apps.
    pub search_below: bool,
    pub show_pinned: bool,
    pub show_used: bool,
    pub show_all: bool,
    /// All apps under their first letters.
    pub letters: bool,
    pub account: bool,
    pub files: bool,
    pub settings: bool,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            pinned: None,
            hidden: vec![],
            windows_key: false,
            place: Place::Button,
            columns: 6,
            height: 760.0,
            icon: 44.0,
            names: true,
            list: false,
            search_below: false,
            show_pinned: true,
            show_used: false,
            show_all: true,
            letters: false,
            account: true,
            files: true,
            settings: true,
        }
    }
}

/// Keys that open a program of Monet instead of the one of Windows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Shortcuts {
    /// Ctrl + Shift + Esc
    pub tasks: bool,
    /// Windows + Shift + S
    pub snip: bool,
    /// Windows + V
    pub clipboard: bool,
    /// Windows + period, and Windows + semicolon
    pub emoji: bool,
    /// Windows + R
    pub run: bool,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self { tasks: true, snip: true, clipboard: true, emoji: true, run: true }
    }
}

/// The panel for emoji, emoticons and symbols.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Emoji {
    /// 0 is the usual yellow, 1 to 5 are the skin tones of Unicode.
    pub tone: u32,
    /// Size of a cell in dp.
    pub size: f32,
    /// Remembers what was used last.
    pub recent: bool,
    /// Several are chosen before they are put in.
    pub collect: bool,
    /// Opens beside the mouse and not over the taskbar.
    pub at_mouse: bool,
}

impl Default for Emoji {
    fn default() -> Self {
        Self { tone: 0, size: 46.0, recent: true, collect: false, at_mouse: false }
    }
}

/// The box for a command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Run {
    pub remember: bool,
    /// Consoles stay open when the command is done.
    pub keep_open: bool,
    pub at_mouse: bool,
}

impl Default for Run {
    fn default() -> Self {
        Self { remember: true, keep_open: false, at_mouse: false }
    }
}

/// The equaliser of one output device.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Tone {
    /// Quieter before the bands, in dB.
    pub before: f32,
    /// Frequency, gain in dB and Q of each.
    #[serde(with = "bands")]
    pub bands: Vec<Band>,
}

impl Default for Tone {
    fn default() -> Self {
        Self { before: 0.0, bands: [60.0, 230.0, 910.0, 3600.0, 14_000.0].map(|hertz| Band { hertz, gain: 0.0, q: 1.0 }).to_vec() }
    }
}

impl Tone {
    pub fn gains(&self) -> [f32; 5] {
        std::array::from_fn(|i| self.bands.get(i).map_or(0.0, |b| b.gain))
    }
}

mod bands {
    use super::Band;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(bands: &[Band], s: S) -> Result<S::Ok, S::Error> {
        bands.iter().map(|b| [b.hertz, b.gain, b.q]).collect::<Vec<_>>().serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Band>, D::Error> {
        Ok(Vec::<[f32; 3]>::deserialize(d)?.into_iter().map(|[hertz, gain, q]| Band { hertz, gain, q }).collect())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Equaliser {
    pub on: bool,
    /// Makes everything quieter by as much as the bands add.
    pub guard: bool,
    /// By the identity that Windows has for each output.
    pub devices: BTreeMap<String, Tone>,
}

impl Default for Equaliser {
    fn default() -> Self {
        Self { on: false, guard: true, devices: BTreeMap::new() }
    }
}

/// What a window of Files begins with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FilesStart {
    #[default]
    Home,
    /// The tabs of the window that was closed last.
    Last,
    Folder,
}

/// How Files looks and behaves. What is chosen in its own window is in `files.toml`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Files {
    pub start: FilesStart,
    pub folder: String,
    /// Height of a line in dp.
    pub row: f32,
    pub checkboxes: bool,
    /// One click opens, as in a browser.
    pub single_click: bool,
    /// Names with their endings.
    pub endings: bool,
    /// Folders lie before the files.
    pub folders_first: bool,
    /// Small pictures of what is in a file, also in the lists.
    pub pictures: bool,
    pub stripes: bool,
    /// The columns beside the name.
    pub date: bool,
    pub kind: bool,
    pub size: bool,
    /// The list at the side, and what is in it.
    pub side: bool,
    pub side_width: f32,
    pub side_recent: bool,
    pub side_folders: bool,
    pub side_drives: bool,
    pub side_tags: bool,
    pub side_bin: bool,
    /// The line at the bottom.
    pub status: bool,
}

impl Default for Files {
    fn default() -> Self {
        Self {
            start: FilesStart::Home,
            folder: String::new(),
            row: 36.0,
            checkboxes: false,
            single_click: false,
            endings: true,
            folders_first: true,
            pictures: false,
            stripes: false,
            date: true,
            kind: true,
            size: true,
            side: true,
            side_width: 216.0,
            side_recent: true,
            side_folders: true,
            side_drives: true,
            side_tags: true,
            side_bin: true,
            status: true,
        }
    }
}

/// The app switcher.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Switching {
    /// Alt + Tab opens it instead of the one of Windows.
    pub alt_tab: bool,
    /// Height of the pictures in dp.
    pub size: f32,
}

impl Default for Switching {
    fn default() -> Self {
        Self { alt_tab: false, size: 150.0 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Search {
    pub files: bool,
    pub settings: bool,
    pub calculator: bool,
}

impl Default for Search {
    fn default() -> Self {
        Self { files: true, settings: true, calculator: true }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Clock {
    pub hours_24: bool,
    pub seconds: bool,
    pub date: bool,
}

impl Default for Clock {
    fn default() -> Self {
        Self { hours_24: true, seconds: false, date: true }
    }
}

/// The clipboard history. It runs only while its widget is on the taskbar, and is never written to the disk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Clipboard {
    pub size: u32,
    /// 0 keeps entries until Monet quits.
    pub keep_hours: u32,
    /// Records nothing.
    pub private: bool,
    /// Leaves out card numbers, private keys and access tokens.
    pub skip_secrets: bool,
    /// File names of programs, separated by commas.
    pub excluded: String,
    /// A click puts the entry into the program in front, and does not only copy it.
    pub paste: bool,
    /// Rows with one line and no more.
    pub compact: bool,
    /// Lines of text in other rows.
    pub lines: u32,
    /// Rows before the list scrolls.
    pub rows: u32,
    pub width: f32,
    pub pinned_first: bool,
    /// Program and age under each entry.
    pub details: bool,
    pub at_mouse: bool,
}

impl Default for Clipboard {
    fn default() -> Self {
        // Most of these mark their copies as private as well.
        let excluded = "1password.exe, bitwarden.exe, dashlane.exe, enpass.exe, keepass.exe, keepassxc.exe, lastpass.exe, nordpass.exe, protonpass.exe";
        Self {
            size: 50,
            keep_hours: 24,
            private: false,
            skip_secrets: true,
            excluded: excluded.into(),
            paste: true,
            compact: false,
            lines: 2,
            rows: 6,
            width: 440.0,
            pinned_first: false,
            details: true,
            at_mouse: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Notifications {
    /// Monet shows banners while Do Not Disturb of Windows is on.
    pub banners: bool,
    pub corner: Corner,
    pub seconds: u32,
    /// Banners say only which program it is.
    pub hide_text: bool,
    pub sound: bool,
    /// App ids of programs without banners, or names where Windows knows no id.
    pub muted: Vec<String>,
}

impl Default for Notifications {
    fn default() -> Self {
        Self { banners: false, corner: Corner::default(), seconds: 6, hide_text: false, sound: false, muted: vec![] }
    }
}

/// Limits of Claude and Codex.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Limits {
    /// Percent of a limit that brings a notice. 0 turns it off.
    pub warn_at: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self { warn_at: 90 }
    }
}

/// The text widget. Names in braces stand for live values, see `custom.rs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Text {
    pub content: String,
    /// A program, file, folder or address that a click opens.
    pub open: String,
    /// The same text as on the taskbar when empty.
    pub tooltip: String,
    pub bold: bool,
    pub accent: bool,
}

impl Default for Text {
    fn default() -> Self {
        Self { content: "Hello, {username}".into(), open: String::new(), tooltip: String::new(), bold: false, accent: false }
    }
}

/// A generated picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Style {
    #[default]
    Shapes,
    Waves,
    Rings,
    Aurora,
    Contours,
}

impl Style {
    pub const ALL: [(Self, &str); 5] =
        [(Self::Shapes, "Shapes"), (Self::Waves, "Waves"), (Self::Rings, "Rings"), (Self::Aurora, "Aurora"), (Self::Contours, "Contours")];
}

/// The weather, as far as a picture shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outside {
    #[default]
    Clear,
    Clouds,
    Overcast,
    Fog,
    Rain,
    Snow,
    Storm,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Light {
    #[default]
    Day,
    /// Around sunrise and sunset.
    Dusk,
    Night,
}

/// What a wallpaper is made from. Colours are `#rrggbb`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Source {
    Picture {
        path: PathBuf,
    },
    /// Plays without sound, again and again.
    Video {
        path: PathBuf,
    },
    /// All pictures of a folder, one after the other.
    Folder {
        path: PathBuf,
        minutes: u32,
        #[serde(default)]
        shuffle: bool,
        /// How often "Next picture" was pressed.
        #[serde(default)]
        skip: u32,
    },
    Color {
        color: String,
    },
    Gradient {
        from: String,
        to: String,
        /// Direction, clockwise from downwards.
        #[serde(default)]
        turns: f32,
    },
    Scene {
        style: Style,
        color: String,
        /// Another number is another picture.
        #[serde(default)]
        number: u32,
    },
    /// The weather and the light at the place of the weather settings. Shown as the `Sky` that fits.
    Weather {
        #[serde(default)]
        number: u32,
    },
    Sky {
        outside: Outside,
        light: Light,
        #[serde(default)]
        number: u32,
    },
}

impl Default for Source {
    fn default() -> Self {
        Self::Scene { style: Style::Shapes, color: format!("#{DEFAULT_SEED:06x}"), number: 1 }
    }
}

/// From this time of the day on: `sunrise`, `sunset` or a time such as `18:30`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub at: String,
    pub source: Source,
}

/// The clock on the desktop, which can stand behind what is in the front of the picture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct DepthClock {
    pub enabled: bool,
    /// Puts the clock behind the front of the picture.
    pub depth: bool,
    pub front: FrontOf,
    /// How different from the sky something has to be, 0 to 1.
    pub tolerance: f32,
    /// A picture of the same shape in which only the front is not transparent. Used instead of the sky.
    pub mask: PathBuf,
    /// Centre of the clock, as a part of the display.
    pub x: f32,
    pub y: f32,
    /// Height of the figures, as a part of the height of the display.
    pub size: f32,
    pub weight: f32,
    /// Hours above minutes.
    pub stacked: bool,
    pub color: ClockColor,
    /// Softens the picture behind the clock, 0 to 1.
    pub blur: f32,
    /// Shadow that the front casts on the clock, 0 to 1.
    pub separation: f32,
}

/// What Monet takes for the front of a picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FrontOf {
    /// Everything but the sky.
    #[default]
    Sky,
    /// People and things, which a model finds.
    Things,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ClockColor {
    #[default]
    Primary,
    Secondary,
    Tertiary,
    Light,
    Dark,
}

impl Default for DepthClock {
    fn default() -> Self {
        Self {
            enabled: false,
            depth: true,
            front: FrontOf::Sky,
            tolerance: 0.35,
            mask: PathBuf::new(),
            x: 0.5,
            y: 0.3,
            size: 0.28,
            weight: 700.0,
            stacked: false,
            color: ClockColor::Primary,
            blur: 0.0,
            separation: 0.4,
        }
    }
}

/// The wallpaper. Windows draws it, except for what moves and the clock, for which Monet starts a process of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Wallpaper {
    /// Monet chooses the wallpaper. Turning this off brings the old one back.
    pub enabled: bool,
    pub fit: Fit,
    /// Generated pictures move.
    pub motion: bool,
    /// Pictures follow the mouse a little while it is on the desktop.
    pub parallax: bool,
    pub source: Source,
    /// Displays that show something else, by the name that Windows gives them.
    pub displays: BTreeMap<String, Source>,
    /// Replaces `source` when it is not empty.
    pub schedule: Vec<Slot>,
    pub clock: DepthClock,
}

impl Wallpaper {
    /// Whether the weather has to be known for it.
    pub fn needs_weather(&self) -> bool {
        let mut all = std::iter::once(&self.source).chain(self.displays.values()).chain(self.schedule.iter().map(|s| &s.source));
        self.enabled && all.any(|s| matches!(s, Source::Weather { .. }))
    }

    /// Everything that can be shown at some time, or on some display.
    fn sources(&mut self) -> impl Iterator<Item = &mut Source> {
        std::iter::once(&mut self.source).chain(self.displays.values_mut()).chain(self.schedule.iter_mut().map(|s| &mut s.source))
    }

    fn repair(&mut self) {
        for source in self.sources() {
            match source {
                Source::Folder { minutes, .. } => *minutes = (*minutes).clamp(1, 7 * 24 * 60),
                Source::Gradient { turns, .. } if !turns.is_finite() => *turns = 0.0,
                _ => {}
            }
        }
        let (c, base) = (&mut self.clock, DepthClock::default());
        for (value, low, high, usual) in [
            (&mut c.x, 0.0, 1.0, base.x),
            (&mut c.y, 0.0, 1.0, base.y),
            (&mut c.size, 0.05, 0.6, base.size),
            (&mut c.weight, 100.0, 800.0, base.weight),
            (&mut c.tolerance, 0.0, 1.0, base.tolerance),
            (&mut c.blur, 0.0, 1.0, base.blur),
            (&mut c.separation, 0.0, 1.0, base.separation),
        ] {
            *value = if value.is_finite() { value.clamp(low, high) } else { usual };
        }
    }
}

/// What a widget on the desktop shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CardKind {
    #[default]
    Clock,
    /// A clock with hands.
    Dial,
    Date,
    Calendar,
    Weather,
    Media,
    System,
    Timer,
    Prayer,
    Usage,
    Tasks,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Task {
    pub text: String,
    pub done: bool,
}

/// A widget on the desktop.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Card {
    /// Different for each.
    #[serde(default)]
    pub id: u32,
    pub kind: CardKind,
    /// The name that Windows gives the monitor. Empty for the main display.
    #[serde(default)]
    pub display: String,
    /// Upper left corner in dp, from that of the display without its taskbars.
    pub x: f32,
    pub y: f32,
    /// Size in cells of the grid.
    pub w: u8,
    pub h: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<Task>,
}

/// The order of the icons on the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Arrange {
    /// Each where it was put.
    #[default]
    Free,
    Name,
    Kind,
    /// The newest first.
    Modified,
}

/// Icons of Monet on the desktop, instead of those of Explorer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct DeskIcons {
    pub enabled: bool,
    /// Edge of the pictures, and room between the cells, in dp.
    pub size: f32,
    pub spacing: f32,
    pub labels: bool,
    pub snap: bool,
    pub arrange: Arrange,
    /// Shows the Recycle Bin.
    pub bin: bool,
    pub computer: bool,
    /// The folder of the user.
    pub home: bool,
    pub network: bool,
    /// The display they are on, by the name that Windows gives it. Empty for the main one.
    pub display: String,
    /// On all of them instead.
    pub all: bool,
}

impl Default for DeskIcons {
    fn default() -> Self {
        Self {
            enabled: false,
            size: 48.0,
            spacing: 8.0,
            labels: true,
            snap: true,
            arrange: Arrange::Free,
            bin: true,
            computer: false,
            home: false,
            network: false,
            display: String::new(),
            all: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parked {
    pub card: u32,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Desktop {
    /// Of the background of the widgets, 0 to 1.
    pub opacity: f32,
    /// What stands in front of the sky in the wallpaper hides a part of the widgets.
    pub depth: bool,
    pub cards: Vec<Card>,
    /// Tasks of a widget that was removed, for the next one.
    pub kept_tasks: Vec<Task>,
    /// Tasks of widgets that the profile does not have, until they come back.
    pub parked: Vec<Parked>,
    pub icons: DeskIcons,
}

impl Default for Desktop {
    fn default() -> Self {
        Self { opacity: 1.0, depth: false, cards: vec![], kept_tasks: vec![], parked: vec![], icons: DeskIcons::default() }
    }
}

impl Desktop {
    pub fn has(&self, kind: CardKind) -> bool {
        self.cards.iter().any(|c| c.kind == kind)
    }

    fn repair(&mut self) {
        self.opacity = if self.opacity.is_finite() { self.opacity.clamp(0.2, 1.0) } else { 1.0 };
        let i = &mut self.icons;
        i.size = if i.size.is_finite() { i.size.clamp(24.0, 128.0) } else { 48.0 };
        i.spacing = if i.spacing.is_finite() { i.spacing.clamp(0.0, 64.0) } else { 8.0 };
        self.cards.truncate(40);
        let mut seen = vec![0];
        for c in &mut self.cards {
            if seen.contains(&c.id) {
                c.id = seen.iter().max().unwrap_or(&0) + 1;
            }
            seen.push(c.id);
            (c.w, c.h) = crate::cards::clamp(c.kind, (c.w, c.h));
            for v in [&mut c.x, &mut c.y] {
                *v = if v.is_finite() { v.clamp(0.0, 16_000.0) } else { 0.0 };
            }
        }
    }
}

/// The place for weather and prayer times. Never found out automatically.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Location {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
    /// Windows name of the time zone. Empty for the zone of this computer.
    #[serde(default)]
    pub timezone: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Weather {
    /// Allows the requests to Open-Meteo. Nothing is sent while this is off.
    pub enabled: bool,
    pub fahrenheit: bool,
    pub miles: bool,
    pub refresh_minutes: u32,
}

impl Default for Weather {
    fn default() -> Self {
        Self { enabled: false, fahrenheit: false, miles: false, refresh_minutes: 30 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Prayers {
    pub method: Method,
    pub asr: Asr,
    pub high_latitude: HighLatitude,
    /// Minutes added to Fajr, sunrise, Dhuhr, Asr, Maghrib and Isha.
    pub adjust: [i32; 6],
    pub hijri_adjust: i32,
    /// Show a notice when a prayer begins.
    pub notify: bool,
    /// Use the times in `timetable.csv` in the data folder. Dates that it lacks are calculated.
    pub own_timetable: bool,
}

impl Prayers {
    pub fn calculation(&self) -> Calculation {
        Calculation { method: self.method, asr: self.asr, high_latitude: self.high_latitude, adjust: self.adjust }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Tile {
    Internet,
    Bluetooth,
    Microphone,
    Sound,
    DarkTheme,
    ThemedIcons,
    Screenshot,
    NightLight,
    Project,
    Focus,
}

impl Tile {
    pub const ALL: [Tile; 10] = [
        Tile::Internet,
        Tile::Bluetooth,
        Tile::Microphone,
        Tile::Sound,
        Tile::Screenshot,
        Tile::DarkTheme,
        Tile::ThemedIcons,
        Tile::NightLight,
        Tile::Project,
        Tile::Focus,
    ];
}

/// A tile of Quick Settings. A large one is two columns wide and shows its state in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placed {
    pub tile: Tile,
    pub large: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Quick {
    pub tiles: Vec<Placed>,
    /// Programs that may use the microphone without a mark on the taskbar, such as an audio mixer
    /// that does it all day.
    pub quiet_microphone_apps: Vec<String>,
}

impl Default for Quick {
    fn default() -> Self {
        let large = |t: &Tile| matches!(t, Tile::Internet | Tile::Bluetooth | Tile::Microphone | Tile::DarkTheme);
        // The last two only open Windows settings, so they wait in the editor.
        Self { tiles: Tile::ALL[..8].iter().map(|t| Placed { tile: *t, large: large(t) }).collect(), quiet_microphone_apps: vec![] }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Config {
    pub version: u32,
    pub appearance: Appearance,
    pub taskbar: Taskbar,
    pub start: Start,
    pub search: Search,
    pub clock: Clock,
    pub location: Option<Location>,
    pub weather: Weather,
    pub prayers: Prayers,
    pub quick: Quick,
    pub text: Text,
    pub clipboard: Clipboard,
    pub usage: Limits,
    pub switcher: Switching,
    pub shortcuts: Shortcuts,
    pub emoji: Emoji,
    pub run: Run,
    pub files: Files,
    pub equaliser: Equaliser,
    pub notifications: Notifications,
    pub wallpaper: Wallpaper,
    pub desktop: Desktop,
    pub lyrics: Lyrics,
    pub automation: Vec<crate::automation::Auto>,
}

/// Texts of songs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Lyrics {
    /// Empty when there are none.
    pub folder: PathBuf,
    /// Asks LRCLIB, which then sees the names of the songs.
    pub online: bool,
    /// Asks MusicBrainz and the Cover Art Archive for larger covers.
    pub covers: bool,
    /// The question in the panel was answered.
    pub asked: bool,
    pub looks: crate::lyrics::Looks,
}

fn path(name: &str) -> PathBuf {
    monet_recovery::state_dir().join(name)
}

/// The mosque timetable that the user imported.
pub fn timetable_path() -> PathBuf {
    path("timetable.csv")
}

/// Replaces the file in one step, so that a crash cannot leave half of it.
pub fn write_atomic(name: &str, text: &str) -> io::Result<()> {
    fs::create_dir_all(monet_recovery::state_dir())?;
    let temp = path(&format!("{name}.tmp"));
    let mut file = fs::File::create(&temp)?;
    file.write_all(text.as_bytes())?;
    // Without this, a power cut after the rename can leave an empty file.
    file.sync_all()?;
    drop(file);
    fs::rename(temp, path(name))
}

impl Config {
    /// Whether something shows what a widget is about, on the taskbar or on the desktop.
    pub fn uses(&self, widget: Widget) -> bool {
        let card = match widget {
            Widget::Weather => Some(CardKind::Weather),
            Widget::System => Some(CardKind::System),
            Widget::Usage => Some(CardKind::Usage),
            _ => None,
        };
        self.taskbar.shows(widget) || card.is_some_and(|c| self.desktop.has(c))
    }

    /// Whether the weather is shown somewhere else than on the taskbar.
    pub fn needs_weather(&self) -> bool {
        self.wallpaper.needs_weather() || self.desktop.has(CardKind::Weather)
    }

    /// Reads the configuration. A damaged file is set aside and the last good one is used.
    pub fn load() -> Self {
        let text = match fs::read_to_string(path("config.toml")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::repaired(Self::default()),
            text => text,
        };
        // Everything that is not a readable, non-empty file counts as damaged, so that it is kept.
        let parsed = text.map_err(|e| e.to_string()).and_then(|t| if t.trim().is_empty() { Err("empty file".into()) } else { Ok(t) });
        match parsed.and_then(|t| Self::parse(&t).map(|c| (c, t)).map_err(|e| e.message().to_owned())) {
            Ok((config, text)) => {
                let _ = write_atomic("config.last-good.toml", &text);
                config
            }
            Err(error) => {
                monet_recovery::log(&format!("config.toml is damaged, using the last good one: {error}"));
                let _ = fs::copy(path("config.toml"), path("config.broken.toml"));
                let last = fs::read_to_string(path("config.last-good.toml")).ok();
                last.and_then(|t| Self::parse(&t).ok()).unwrap_or_else(|| Self::repaired(Self::default()))
            }
        }
    }

    fn parse(text: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(text).map(Self::repaired)
    }

    pub fn repaired(mut config: Self) -> Self {
        config.repair();
        config
    }

    /// Brings hand-edited values into range, so that no view has to.
    fn repair(&mut self) {
        // Files from before the tray widget would otherwise never show it. The loop below removes it
        // again where it is there already.
        if self.version < 2 {
            self.taskbar.right.insert(0, Widget::Tray);
        }
        if self.version < 3 {
            let right = &mut self.taskbar.right;
            let clock = right.iter().position(|w| *w == Widget::Clock).unwrap_or(right.len());
            right.insert(clock, Widget::QuickSettings);
        }
        if self.version < 4 {
            self.taskbar.replace_windows_taskbar = true;
            if !self.taskbar.shows(Widget::ShowDesktop) {
                self.taskbar.right.push(Widget::ShowDesktop);
            }
        }
        self.version = VERSION;
        let mut seen = Vec::new();
        self.quick.tiles.retain(|t| {
            !seen.contains(&t.tile) && {
                seen.push(t.tile);
                true
            }
        });
        let a = &mut self.appearance;
        a.contrast = if a.contrast.is_finite() { a.contrast.clamp(-1.0, 1.0) } else { 0.0 };
        a.animation_speed = if a.animation_speed.is_finite() { a.animation_speed.clamp(0.25, 4.0) } else { 1.0 };
        let t = &mut self.taskbar;
        let s = &mut self.start;
        s.columns = s.columns.clamp(4, 10);
        s.height = if s.height.is_finite() { s.height.clamp(420.0, 1200.0) } else { 760.0 };
        s.icon = if s.icon.is_finite() { s.icon.clamp(24.0, 64.0) } else { 44.0 };
        let h = &mut t.auto_hide;
        h.edge = if h.edge.is_finite() { h.edge.clamp(1.0, 16.0) } else { 2.0 };
        (h.show_after, h.hide_after) = (h.show_after.min(2000), h.hide_after.min(10_000));
        t.height = if t.height.is_finite() { t.height.clamp(44.0, 80.0) } else { 56.0 };
        if self.location.as_ref().is_some_and(|l| !(-90.0..=90.0).contains(&l.latitude) || !(-180.0..=180.0).contains(&l.longitude)) {
            self.location = None;
        }
        self.notifications.seconds = self.notifications.seconds.clamp(2, 30);
        self.switcher.size = if self.switcher.size.is_finite() { self.switcher.size.clamp(80.0, 300.0) } else { 150.0 };
        self.usage.warn_at = self.usage.warn_at.min(100);
        let c = &mut self.clipboard;
        (c.lines, c.rows) = (c.lines.clamp(1, 5), c.rows.clamp(3, 12));
        c.width = if c.width.is_finite() { c.width.clamp(360.0, 720.0) } else { 440.0 };
        for tone in self.equaliser.devices.values_mut() {
            let usual = Tone::default();
            let good = |v: f32, low: f32, high: f32, usual: f32| if v.is_finite() { v.clamp(low, high) } else { usual };
            tone.before = good(tone.before, -20.0, 0.0, 0.0);
            tone.bands.truncate(usual.bands.len());
            tone.bands.extend_from_slice(&usual.bands[tone.bands.len()..]);
            for (b, usual) in tone.bands.iter_mut().zip(&usual.bands) {
                b.hertz = good(b.hertz, 20.0, 20_000.0, usual.hertz);
                b.gain = good(b.gain, -MOST, MOST, 0.0);
                b.q = good(b.q, 0.3, 6.0, 1.0);
            }
        }
        let f = &mut self.files;
        f.row = if f.row.is_finite() { f.row.clamp(24.0, 56.0) } else { 36.0 };
        f.side_width = if f.side_width.is_finite() { f.side_width.clamp(160.0, 340.0) } else { 216.0 };
        self.emoji.tone = self.emoji.tone.min(5);
        self.emoji.size = if self.emoji.size.is_finite() { self.emoji.size.clamp(36.0, 64.0) } else { 46.0 };
        self.clipboard.size = self.clipboard.size.clamp(10, 200);
        self.automation.iter_mut().for_each(crate::automation::Auto::repair);
        self.wallpaper.repair();
        self.desktop.repair();
        self.clipboard.keep_hours = self.clipboard.keep_hours.min(168);
        self.weather.refresh_minutes = self.weather.refresh_minutes.clamp(10, 720);
        self.prayers.adjust = self.prayers.adjust.map(|m| m.clamp(-60, 60));
        self.prayers.hijri_adjust = self.prayers.hijri_adjust.clamp(-2, 2);
        let mut seen = Vec::new();
        for zone in self.taskbar.zones_mut() {
            zone.retain(|w| {
                !seen.contains(w) && {
                    seen.push(*w);
                    true
                }
            });
        }
    }

    /// The history runs for its widget and for Windows + V.
    pub fn keeps_clipboard(&self) -> bool {
        self.taskbar.shows(Widget::Clipboard) || self.shortcuts.clipboard
    }

    pub fn save(&self) {
        if let Err(error) = toml::to_string(self).map_err(io::Error::other).and_then(|t| write_atomic("config.toml", &t)) {
            monet_recovery::log(&format!("could not save config.toml: {error}"));
        }
    }
}

/// How often and how recently apps were launched. Stays on this computer.
#[derive(Default, Serialize, Deserialize)]
pub struct Usage {
    #[serde(default)]
    apps: HashMap<String, (u32, u64)>,
}

fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Usage {
    pub fn load() -> Self {
        fs::read_to_string(path("usage.toml")).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn record(&mut self, app: &str) {
        let entry = self.apps.entry(app.to_owned()).or_default();
        *entry = (entry.0.saturating_add(1), unix_now());
        if let Ok(text) = toml::to_string(self) {
            let _ = write_atomic("usage.toml", &text);
        }
    }

    /// The apps that were launched most, best first.
    pub fn most(&self) -> Vec<&str> {
        let mut all: Vec<_> = self.apps.iter().collect();
        all.sort_by_key(|(id, used)| (std::cmp::Reverse(**used), id.as_str()));
        all.into_iter().map(|(id, _)| id.as_str()).collect()
    }

    pub fn of(&self, app: &str) -> monet_search::Usage {
        self.apps.get(app).map_or_else(Default::default, |(launches, last)| monet_search::Usage {
            launches: *launches,
            days_since_last: Some(unix_now().saturating_sub(*last) as f32 / 86_400.0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let mut c = Config::parse("").unwrap();
        c.taskbar.pinned = Some(vec!["a\\b!c".into()]);
        c.appearance.variant = Variant::FruitSalad;
        assert_eq!(Config::parse(&toml::to_string(&c).unwrap()).unwrap(), c);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_kept_and_the_last_good_one_used() {
        let dir = std::env::temp_dir().join(format!("monet-config-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        // SAFETY: no other test in this binary reads the environment.
        unsafe { std::env::set_var("MONET_HOME", &dir) };
        assert_eq!(Config::load().taskbar.height, 56.0);
        fs::write(dir.join("config.toml"), "[taskbar]\nheight = 64.0").unwrap();
        assert_eq!(Config::load().taskbar.height, 64.0);
        for damaged in [&b"\xff\xfe[\0t\0"[..], b"", b"height = = 3"] {
            fs::write(dir.join("config.toml"), damaged).unwrap();
            assert_eq!(Config::load().taskbar.height, 64.0);
            assert_eq!(fs::read(dir.join("config.broken.toml")).unwrap(), damaged);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn older_files_get_new_widgets_once() {
        let right = |version: u32| Config::parse(&format!("version = {version}\n[taskbar]\nright = [\"clock\"]")).unwrap().taskbar.right;
        assert_eq!(right(1), [Widget::Tray, Widget::QuickSettings, Widget::Clock, Widget::ShowDesktop]);
        // Removed by the user in version 2, so the tray stays away.
        assert_eq!(right(2), [Widget::QuickSettings, Widget::Clock, Widget::ShowDesktop]);
        assert_eq!(right(VERSION), [Widget::Clock]);
        assert_eq!(
            Config::repaired(Config::default()).taskbar.zones().iter().flat_map(|z| z.iter()).filter(|w| **w == Widget::Tray).count(),
            1
        );
    }

    #[test]
    fn missing_and_unknown_keys_are_fine_and_bad_values_are_repaired() {
        let c = Config::parse(
            "future = 1\n[taskbar]\nheight = 9000.0\nleft = [\"start\", \"start\"]\ncenter = [\"start\"]\n[appearance]\ncontrast = nan\naccent = \"purple\"",
        )
        .unwrap();
        assert_eq!(c.taskbar.height, 80.0);
        assert_eq!((c.taskbar.left.len(), c.taskbar.center.len()), (1, 0));
        assert_eq!(c.appearance.contrast, 0.0);
        assert_eq!(c.appearance.seed(), DEFAULT_SEED);
        assert_eq!(Appearance { accent: "#fff".into(), ..Default::default() }.seed(), DEFAULT_SEED);
        assert_eq!(Appearance { accent: "#102030".into(), ..Default::default() }.seed(), 0x102030);
        let far =
            Config::parse("[location]\nname = \"x\"\nlatitude = nan\nlongitude = 0.0\n[prayers]\nadjust = [900, 0, 0, 0, 0, 0]").unwrap();
        assert_eq!((far.location, far.prayers.adjust[0]), (None, 60));
        assert!(Config::parse("taskbar = 3").is_err());
    }
}
