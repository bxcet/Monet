//! Wires providers, windows and views together.

mod hiding;
mod widgets;
pub(crate) use widgets::{Display, displays};

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::AcqRel},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

use monet_material::{Scheme, SchemeSpec, Spring, SpringSpec, motion, seed_from_pixels, shape, text};
use monet_media::{
    audio::AudioService,
    now_playing::{NowPlaying, NowPlayingService},
};
use monet_platform::{
    Image, Wake,
    apps::{self, App as InstalledApp},
    bluetooth::BluetoothService,
    brightness::BrightnessService,
    clipboard::ClipboardService,
    desktop::{self, Monitor},
    files::FileSearch,
    ground,
    icons::IconLoader,
    image,
    network::NetworkService,
    notifications::{Access, NotificationService},
    session,
    stats::StatsSampler,
    transfer,
    tray::{TrayClick, TrayHost, TrayIcon},
    uninstall::{self, Uninstaller},
    usage::UsageService,
    windows_list::{self, WindowList, WindowTracker},
};
use monet_prayer::{Date, Prayer, Timetable};
use monet_recovery::{CrashGuard, StartMode, TaskbarGuard};
use monet_search::{Item, Matcher, WINDOWS_SETTINGS};
use monet_ui::{Align, App, Event, Gfx, Icon, Id, Kind, Motion, Next, Rect, Ui, Window, clipboard, id, rect};
use monet_weather::{Request, WeatherService};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        System::{Diagnostics::Debug::MessageBeep, Power::RegisterPowerSettingNotification, SystemServices::GUID_CONSOLE_DISPLAY_STATE},
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{BOOL, Result, w},
};

use crate::{
    appbar::AppBar,
    automation, bar,
    cards::HISTORY,
    child::Keeper,
    clip::{self, ClipState},
    config::{self, CardKind, Config, Corner, Hide, IconStyle, Mode, Outside, Place, Source, Usage, Widget},
    custom,
    cx::{Action, Artwork, Cx, Icons, Panel},
    display::{self, DisplayState},
    emoji::{self, EmojiState},
    keys::{self, Keys},
    notify::{self, Banners, NotifyState},
    panels::{self, CalendarState, TrayState},
    prayer::{self, PrayerState},
    preview::{self, Preview},
    quick::{self, QuickState, View},
    run_box::{self, RunState},
    settings::{self, SettingsState},
    shelf::{self, Shelf, ShelfState},
    start::{self, StartState},
    switcher::{self, Switcher},
    time::{self, Zone},
    timers::{self, TimerState, Timers},
    trace::Trace,
    usage,
    wallpaper::{
        self, Moment, Shown, Stage, Wallpapers,
        live::{self, Live, Pictures, Runner, Show, Wanted},
        note::{self, Fail},
        page::{Key, PREVIEW, Pick},
        paint,
    },
    weather,
};

use widgets::{CardWindow, FrontKey};

const WM_WAKE: u32 = WM_APP + 1;
/// How often an open switcher looks whether Alt is still held.
const ALT_CHECK: Duration = Duration::from_millis(250);
const WM_BAR: u32 = WM_APP + 2;
const HOTKEY_START: i32 = 1;
/// Monitors answer questions about brightness only a while after they woke up.
const DISPLAY_WAKE: Duration = Duration::from_secs(4);
/// Slower than any token: a colour change of the whole screen should be calm.
const THEME_BLEND: SpringSpec = SpringSpec::new(1.0, 140.0);

#[derive(Clone, Copy)]
enum Topic {
    Apps,
    Audio,
    Media,
    Files,
    Icons,
    Windows,
    Tray,
    Weather,
    Brightness,
    Network,
    Bluetooth,
    Clipboard,
    Usage,
    Notifications,
    Wallpaper,
    /// The order of the windows changed.
    Ground,
    /// The process with the icons on the desktop has ended.
    Desk,
}

/// Results of one-off background work.
enum Loaded {
    /// A command that means nothing.
    NotStarted(String),
    /// Name of an app, and whether it is gone.
    Uninstalled(String, bool),
    /// Why its settings could not be written.
    NoEqualiser(String),
    Apps(Vec<InstalledApp>, Vec<String>),
    Avatar(Image),
    Power(Vec<session::PowerAction>),
    Wallpaper(Option<u32>),
    ArtSeed(usize, u32),
    /// What became of the chosen file: the number of days, or what is wrong with it.
    Timetable(std::result::Result<usize, String>),
    /// Files of the shelf that are not there any more.
    ShelfMissing(Vec<PathBuf>),
    /// Files that were on the clipboard.
    ShelfFiles(Vec<PathBuf>),
    /// What the displays have to show now, and when to look again.
    Stages(Vec<Monitor>, Vec<Stage>, Duration),
    /// Windows shows it, or why not.
    WallpaperShown(std::result::Result<Shown, Fail>),
    WallpaperBack,
    /// Somebody else has chosen another one.
    WallpaperElsewhere,
    WallpaperPicked(Pick, PathBuf),
    LyricsFolder(PathBuf),
    IconFolder(PathBuf),
    OwnIcon(String, PathBuf),
    IconPack(PathBuf, HashMap<String, PathBuf>),
    Lyrics(String, Option<crate::lyrics::Lyrics>),
    /// For which song, and the colour of it.
    Cover(String, Option<(Image, u32)>),
    WallpaperPreview(Key, Pictures),
    /// The front of the wallpaper on the widgets: which of them, where it is, and the picture.
    Fronts(Vec<FrontKey>, Vec<(u32, live::Pixels)>),
    Paint(Option<paint::Start>),
    MaskKept(std::result::Result<(), String>),
}

/// One pending flag per topic keeps a burst of provider events down to a single message.
static PENDING: [AtomicBool; 17] = [const { AtomicBool::new(false) }; 17];

fn waker(main: isize, topic: Topic) -> Wake {
    Arc::new(move || {
        if !PENDING[topic as usize].swap(true, AcqRel) {
            // SAFETY: posting to a window that is gone fails harmlessly.
            unsafe {
                let _ = PostMessageW(Some(HWND(main as _)), WM_WAKE, windows::Win32::Foundation::WPARAM(topic as usize), LPARAM(0));
            }
        }
    })
}

struct Bar {
    // Field order matters: the reservation is released before its window goes away.
    /// None while it hides by itself: windows then have the whole display.
    reservation: Option<AppBar>,
    window: Window,
    monitor: isize,
    area: RECT,
    scale: f32,
    slide: hiding::Slide,
}

struct OpenPanel {
    panel: Panel,
    /// Window of the taskbar that it belongs to.
    bar: isize,
    window: Window,
    /// Widget that the panel grows out of, in the window's dp.
    origin: Rect,
    /// Where it was drawn last.
    area: Rect,
    /// The largest the panel may get.
    room: Rect,
    closing: bool,
    gone: bool,
    /// The app that had the focus before.
    previous: HWND,
    start: StartState,
    calendar: CalendarState,
    tray: TrayState,
    prayer: PrayerState,
    display: DisplayState,
    quick: QuickState,
    timers: TimerState,
    clip: ClipState,
    signs: EmojiState,
    run: RunState,
    shelf: ShelfState,
    notify: NotifyState,
}

/// A message that leaves by itself.
struct Notice {
    icon: Icon,
    title: String,
    text: String,
    until: Instant,
    window: Window,
}

struct Tooltip {
    /// Window of the taskbar it belongs to.
    bar: isize,
    id: Id,
    text: String,
    window: Window,
}

pub struct Shell {
    gfx: Gfx,
    main: Window,
    bars: Vec<Bar>,
    panel: Option<OpenPanel>,
    settings: Option<(Window, SettingsState)>,
    tooltip: Option<Tooltip>,
    preview: Option<Preview>,
    /// Button that was just pressed. It shows no preview until the pointer has left it.
    unwanted_preview: Id,
    notice: Option<Notice>,
    /// When to look for displays with brightness control again.
    displays_at: Option<Instant>,
    displays_again: bool,
    /// When to look whether a prayer begins, and the last one that was announced.
    prayer_check: Option<Instant>,
    banners: Option<Banners>,
    /// Notifications that were there already.
    told: Option<HashSet<u32>>,
    /// When Alt was first found released although the switcher did not hear of it.
    alt_missing: Option<Instant>,
    /// Usage limits that were announced, with the end of their window.
    usage_told: HashSet<(String, Option<i64>)>,
    /// When the shelf opens because files are held over its widget, and on which taskbar.
    shelf_opens: Option<(Instant, isize)>,
    /// When the next timer ends.
    timer_check: Option<Instant>,
    announced: Option<(Date, Prayer)>,
    live: Runner,
    /// The widgets on the desktop.
    cards: Vec<CardWindow>,
    /// What the pictures on the widgets were made from.
    fronts: Vec<FrontKey>,
    /// The desktop is in front of all windows, so the widgets have to be too.
    cards_raised: bool,
    /// When to look whether widgets with something new can be seen.
    card_check: Option<Instant>,
    /// When to save tasks that are being typed.
    tasks_at: Option<Instant>,
    /// When to look at the rules of profiles again, and what was in front the last time.
    rules_at: Option<Instant>,
    rules_front: Option<isize>,
    rules_window: isize,
    /// What automation saw the last time, when to look again, and the lists it was made from.
    facts: Option<automation::Facts>,
    facts_at: Option<Instant>,
    facts_seen: Option<(Arc<WindowList>, Arc<monet_media::audio::AudioState>)>,
    sound_known: bool,
    ground: Option<ground::Watch>,
    /// The process with the icons on the desktop.
    icons: Keeper,
    _wallpaper_watch: Option<desktop::Watch>,
    cx: Cx,
    tracker: WindowTracker,
    sampler: StatsSampler,
    // Theme transition
    from: Scheme,
    to: Scheme,
    blend: Spring,
    last: Instant,
    wallpaper_seed: Option<u32>,
    applied: Config,
    /// Lives as long as the guard, and goes first: Explorer must be reachable when its taskbar returns.
    tray: Option<TrayHost>,
    last_tray_click: Option<(u64, Instant)>,
    guard: Option<TaskbarGuard>,
    /// Without it nobody could bring the Windows taskbar back after a crash, so it is not hidden then.
    has_watchdog: bool,
    /// The level meter of the microphone runs.
    listening: bool,
    keys: Option<Keys>,
    switcher: Option<Switcher>,
    crash: Option<CrashGuard>,
    apps_at: Instant,
    send: Sender<Loaded>,
    receive: Receiver<Loaded>,
    next_stats: Option<Instant>,
    trim_at: Option<Instant>,
    rebuild_at: Option<Instant>,
    /// When to write the equaliser. A slider changes it many times a second.
    equaliser_at: Option<Instant>,
    msg_command: u32,
    msg_taskbar_created: u32,
    msg_quit: u32,
    software: bool,
    trace: Option<Trace>,
    quit: bool,
    pub restart: std::rc::Rc<std::cell::Cell<bool>>,
}

impl Shell {
    pub fn new(crash: CrashGuard, mode: StartMode, restart: std::rc::Rc<std::cell::Cell<bool>>) -> Result<Self> {
        let started = Instant::now();
        let safe_mode = mode == StartMode::Safe;
        let mut config = if safe_mode { Config::default() } else { Config::load() };
        // After crashes the taskbar of Windows is the one to rely on.
        config.taskbar.replace_windows_taskbar &= !safe_mode;
        let software = std::env::var_os("MONET_SOFTWARE").is_some();
        let gfx = Gfx::new(software)?;
        // A hidden window that outlives the bars. It receives wake-ups, hot keys and broadcasts.
        let main = Window::new(&gfx, Kind::Overlay, w!("MonetMain"), "Monet", RECT::default())?;
        let hwnd = main.id();
        let (send, receive) = channel();
        let scheme = Scheme::new(spec(&config, None));
        let tracker = WindowTracker::start(waker(hwnd, Topic::Windows));
        let cx = make_cx(hwnd, tracker.snapshot(), &config, &scheme, safe_mode);
        // SAFETY: registering messages and a hot key for a window of this thread.
        let (msg_command, msg_taskbar_created, msg_quit) = unsafe {
            // Ends with the window.
            let _ = RegisterPowerSettingNotification(HANDLE(main.hwnd().0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
            let _ = RegisterHotKey(Some(main.hwnd()), HOTKEY_START, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, u32::from(VK_SPACE.0));
            (
                RegisterWindowMessageW(w!("MonetCommand")),
                RegisterWindowMessageW(w!("TaskbarCreated")),
                RegisterWindowMessageW(w!("MonetQuit")),
            )
        };
        let mut shell = Self {
            gfx,
            main,
            bars: vec![],
            panel: None,
            settings: None,
            tooltip: None,
            preview: None,
            unwanted_preview: 0,
            notice: None,
            displays_at: None,
            displays_again: false,
            prayer_check: None,
            usage_told: HashSet::new(),
            alt_missing: None,
            banners: None,
            told: None,
            shelf_opens: None,
            timer_check: Some(Instant::now()),
            announced: None,
            cards: vec![],
            fronts: vec![],
            cards_raised: false,
            card_check: None,
            tasks_at: None,
            rules_at: None,
            rules_front: None,
            rules_window: 0,
            facts: None,
            facts_at: None,
            facts_seen: None,
            sound_known: false,
            ground: None,
            icons: Keeper::new("--desktop", waker(hwnd, Topic::Desk)),
            live: Runner::new(waker(hwnd, Topic::Wallpaper)),
            _wallpaper_watch: desktop::Watch::start(waker(hwnd, Topic::Wallpaper)),
            cx,
            tracker,
            sampler: StatsSampler::new(),
            from: scheme.clone(),
            to: scheme,
            blend: Spring::at(1.0),
            last: Instant::now(),
            wallpaper_seed: None,
            applied: config,
            tray: None,
            last_tray_click: None,
            guard: None,
            has_watchdog: true,
            listening: false,
            keys: None,
            switcher: None,
            crash: Some(crash),
            apps_at: started,
            send,
            receive,
            next_stats: Some(Instant::now()),
            trim_at: None,
            rebuild_at: None,
            equaliser_at: None,
            msg_command,
            msg_taskbar_created,
            msg_quit,
            software,
            trace: Trace::from_env(started),
            quit: false,
            restart,
        };
        if let Err(error) = monet_recovery::spawn_watchdog() {
            monet_recovery::log(&format!("no watchdog, the Windows taskbar stays visible: {error}"));
            shell.has_watchdog = false;
        }
        shell.build_bars()?;
        shell.apply_system(true);
        shell.apply_services(None);
        shell.update_icons();
        shell.load_in_background();
        shell.media_changed();
        for i in 0..shell.bars.len() {
            shell.draw_bar(i);
        }
        if let Some(trace) = &shell.trace {
            trace.ready();
        }
        Ok(shell)
    }

    // ---- background work -------------------------------------------------------------------

    fn background(&self, work: impl FnOnce(&Sender<Loaded>) + Send + 'static) {
        let (send, wake) = (self.send.clone(), waker(self.main.id(), Topic::Apps));
        std::thread::spawn(move || {
            work(&send);
            wake();
        });
    }

    fn load_apps(&mut self) {
        self.apps_at = Instant::now();
        self.background(|send| {
            let apps = apps::installed();
            let pins = apps::taskbar_pins(&apps);
            let _ = send.send(Loaded::Apps(apps, pins));
        });
    }

    fn load_in_background(&mut self) {
        self.load_apps();
        let picture = self.cx.user.picture.clone();
        self.background(move |send| {
            let _ = send.send(Loaded::Power(session::available_actions()));
            if let Some(image) = picture.and_then(|p| image::load_file(&p, 96)) {
                let _ = send.send(Loaded::Avatar(image));
            }
        });
        self.load_wallpaper();
        self.look_at_wallpaper();
    }

    fn load_wallpaper(&self) {
        let wanted = self.cx.config.wallpaper.clone();
        self.background(move |send| {
            let _ = send.send(Loaded::Wallpaper(wallpaper::current_seed(&wanted)));
        });
    }

    // ---- wallpaper -------------------------------------------------------------------------

    /// The appearance that generated wallpapers follow. Each brings its own colour.
    fn wallpaper_base(&self) -> SchemeSpec {
        SchemeSpec { seed: 0, ..spec(&self.cx.config, None) }
    }

    /// Finds out what the displays have to show, and shows it if that is something new.
    fn look_at_wallpaper(&mut self) {
        let state = &mut self.cx.wallpapers;
        if self.cx.safe_mode {
            return;
        }
        // Also while something is on its way, or a time that has passed would keep the loop awake.
        state.next = None;
        if state.busy {
            state.again = true;
            return;
        }
        let wanted = self.cx.config.wallpaper.clone();
        if !wanted.enabled {
            self.live.stop();
            // Also after Monet was closed in between, or the configuration was replaced.
            if state.shown.take().is_some() || note::exists() {
                state.busy = true;
                self.background(|send| {
                    if let Err(error) = note::give_back() {
                        monet_recovery::log(&format!("the old wallpaper could not be brought back: {error}"));
                    }
                    let _ = send.send(Loaded::WallpaperBack);
                });
            }
            return;
        }
        state.busy = true;
        let now = self.moment();
        (self.cx.wallpapers.sun, self.cx.wallpapers.outside) = (now.sun, now.outside);
        self.background(move |send| {
            let monitors = desktop::monitors();
            let (stages, wait) = wallpaper::plan(&wanted, &monitors, &now);
            let _ = send.send(Loaded::Stages(monitors, stages, wait));
        });
    }

    fn moment(&self) -> Moment {
        let now = time::now();
        let today = prayer::date_of(&now);
        let offset = Zone::default().utc_offset(today.year, today.month, today.day);
        let sun = self.cx.config.location.as_ref().and_then(|l| {
            let place = monet_prayer::Place { latitude: l.latitude, longitude: l.longitude };
            monet_prayer::times(today, place, &config::Prayers::default().calculation(), offset)
        });
        // Sunrise, and Maghrib, which begins when the sun has set.
        let sun = sun.map_or((7 * 60, 19 * 60), |t| (t[1], t[4]));
        Moment { unix: time::unix_now(), minute: i32::from(now.wHour) * 60 + i32::from(now.wMinute), sun, outside: self.outside() }
    }

    fn outside(&self) -> Option<Outside> {
        let service = self.cx.weather.as_ref().filter(|_| self.cx.config.wallpaper.needs_weather())?;
        wallpaper::outside(&*service.snapshot().weather?, time::unix_now())
    }

    fn weather_changed(&mut self) {
        if self.cx.config.wallpaper.needs_weather() && self.outside() != self.cx.wallpapers.outside {
            self.look_at_wallpaper();
        }
        self.redraw_all();
    }

    fn show_stages(&mut self, stages: Vec<Stage>, wait: Duration) {
        // The weather came while this was found out, as it does at every start.
        if self.cx.wallpapers.again && self.outside() != self.cx.wallpapers.outside {
            return self.wallpaper_done();
        }
        let (fit, base) = (self.cx.config.wallpaper.fit, self.wallpaper_base());
        // Explorer may not be there yet. A display that has just changed has set an earlier time.
        let then = Instant::now() + if stages.is_empty() { Duration::from_secs(10) } else { wait };
        self.cx.wallpapers.next = Some(self.cx.wallpapers.next.map_or(then, |t| t.min(then)));
        if stages.is_empty() || self.cx.wallpapers.shown.as_ref().is_some_and(|s| s.is(&stages, fit, base)) {
            return self.wallpaper_done();
        }
        match wallpaper::stills(&self.gfx, &stages, base) {
            Ok(stills) => self.background(move |send| {
                let result = wallpaper::show(stills, fit).map(|looks| Shown { stages, fit, base, looks });
                let _ = send.send(Loaded::WallpaperShown(result));
            }),
            Err(error) => {
                self.cx.wallpapers.error = Some(error.message());
                self.wallpaper_done();
            }
        }
    }

    fn wallpaper_done(&mut self) {
        self.cx.wallpapers.busy = false;
        self.update_live();
        self.update_fronts();
        if std::mem::take(&mut self.cx.wallpapers.again) {
            self.look_at_wallpaper();
        }
        if let Some((window, _)) = &mut self.settings {
            window.dirty = true;
        }
    }

    fn pick_for_wallpaper(&self, pick: Pick) {
        self.background(move |send| {
            const KINDS: &str = "*.jpg;*.jpeg;*.png;*.bmp;*.gif;*.tif;*.tiff;*.webp;*.heic;*.avif";
            use monet_platform::dialog::{open_file, open_folder};
            let path = match pick {
                Pick::Picture => open_file("Wallpaper", KINDS),
                Pick::Video => {
                    let kinds: Vec<String> = monet_platform::video::KINDS.iter().map(|k| format!("*.{k}")).collect();
                    open_file("Wallpaper", &kinds.join(";"))
                }
                Pick::Mask => open_file("Mask with the front of the picture", "*.png;*.webp;*.bmp;*.tif;*.tiff"),
                Pick::Folder => open_folder("Folder with wallpapers"),
            };
            if let Some(path) = path {
                let _ = send.send(Loaded::WallpaperPicked(pick, path));
            }
        });
    }

    fn wallpaper_picked(&mut self, pick: Pick, path: PathBuf) {
        let ids: Vec<String> = self.cx.wallpapers.monitors.iter().map(|m| m.id.clone()).collect();
        let w = &mut self.cx.config.wallpaper;
        let source = match pick {
            Pick::Mask => {
                w.clock.mask = path;
                return self.config_changed();
            }
            Pick::Picture => Source::Picture { path },
            Pick::Video => Source::Video { path },
            Pick::Folder => Source::Folder { path, minutes: 30, shuffle: false, skip: 0 },
        };
        self.cx.wallpapers.edit.set(w, &ids, source);
        self.config_changed();
    }

    /// Starts, stops or informs the process that draws what moves and the clock.
    fn update_live(&mut self) {
        let shown = self.cx.wallpapers.shown.as_ref().filter(|s| wallpaper::live::is_needed(&self.cx.config, &s.stages));
        let show = shown.map(|shown| {
            let live = |(i, s): (usize, &Stage)| Live { stage: s.clone(), still: shown.still(i).unwrap_or_default() };
            Show { displays: shown.stages.iter().enumerate().map(live).collect() }
        });
        self.live.update(show, &self.cx.config, self.wallpaper_base().dark);
    }

    /// Windows shows another wallpaper, or the process on the desktop has ended.
    fn wallpaper_changed(&mut self) {
        self.load_wallpaper();
        if self.live.has_ended() {
            self.update_live();
        }
        if self.cx.wallpapers.shown.is_some() && !self.cx.wallpapers.busy {
            self.background(|send| {
                if note::is_changed_elsewhere() {
                    let _ = send.send(Loaded::WallpaperElsewhere);
                }
            });
        }
    }

    /// Somebody chose a wallpaper in Windows or another program. That is meant to stay. Displays that still show what Monet
    /// gave them get their old one back.
    fn wallpaper_elsewhere(&mut self) {
        if !self.cx.config.wallpaper.enabled {
            return;
        }
        self.cx.config.wallpaper.enabled = false;
        self.config_changed();
        self.show_notice(Icon::WALLPAPER, "Another wallpaper was chosen".into(), "Monet leaves it alone from now on".into());
    }

    fn receive_loaded(&mut self) {
        while let Ok(loaded) = self.receive.try_recv() {
            match loaded {
                Loaded::Apps(apps, pins) => {
                    let same = |(a, b): (&InstalledApp, &InstalledApp)| a.id == b.id && a.name == b.name;
                    if self.cx.apps_loaded && apps.len() == self.cx.apps.len() && apps.iter().zip(self.cx.apps.iter()).all(same) {
                        continue;
                    }
                    self.cx.items = apps
                        .iter()
                        .map(|a| Item {
                            id: a.id.clone(),
                            name: a.name.clone(),
                            keywords: a
                                .target
                                .as_ref()
                                .and_then(|t| t.file_stem())
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default(),
                        })
                        .collect();
                    self.cx.apps = Arc::new(apps);
                    self.cx.apps_loaded = true;
                    let config = &mut self.cx.config;
                    let first_start = config.taskbar.pinned.is_none();
                    config.taskbar.pinned.get_or_insert_with(|| pins.clone());
                    config.start.pinned.get_or_insert(pins);
                    if first_start && !self.cx.safe_mode {
                        self.cx.config.save();
                    }
                    self.applied = self.cx.config.clone();
                    self.load_icon_pack();
                    self.cx.regroup();
                    self.redraw_all();
                }
                Loaded::NotStarted(command) => {
                    self.show_notice(Icon::ERROR, "Windows cannot find it".into(), command);
                }
                Loaded::NoEqualiser(error) => {
                    self.cx.config.equaliser.on = false;
                    self.config_changed();
                    self.show_notice(Icon::ERROR, "The equaliser cannot be changed".into(), error);
                }
                Loaded::Uninstalled(name, true) => {
                    self.show_notice(Icon::DELETE, format!("{name} is gone"), "Windows removed it with its data".into());
                    self.load_apps();
                }
                Loaded::Uninstalled(name, false) => {
                    self.show_notice(Icon::ERROR, format!("{name} was not removed"), "Its uninstaller did not start or was stopped".into());
                }
                Loaded::Stages(monitors, stages, wait) => {
                    self.cx.wallpapers.monitors = monitors;
                    self.show_stages(stages, wait);
                }
                Loaded::WallpaperShown(result) => {
                    match result {
                        Ok(shown) => (self.cx.wallpapers.shown, self.cx.wallpapers.error) = (Some(shown), None),
                        Err(Fail::Elsewhere) => {
                            self.wallpaper_done();
                            self.wallpaper_elsewhere();
                            continue;
                        }
                        Err(Fail::Other(error)) => {
                            monet_recovery::log(&format!("wallpaper: {error}"));
                            // Some displays may have changed already.
                            (self.cx.wallpapers.shown, self.cx.wallpapers.error) = (None, Some(error));
                        }
                    }
                    self.load_wallpaper();
                    self.wallpaper_done();
                }
                Loaded::WallpaperBack => {
                    self.load_wallpaper();
                    self.wallpaper_done();
                }
                Loaded::WallpaperElsewhere => self.wallpaper_elsewhere(),
                Loaded::IconFolder(path) => {
                    self.cx.config.appearance.icon_pack = path;
                    self.config_changed();
                }
                Loaded::OwnIcon(app, path) => {
                    self.cx.config.appearance.own_icons.insert(app, path);
                    self.config_changed();
                }
                Loaded::IconPack(folder, pack) if folder == self.cx.config.appearance.icon_pack => self.replace_icons(pack),
                Loaded::IconPack(..) => {}
                Loaded::LyricsFolder(path) => {
                    self.cx.config.lyrics.folder = path;
                    self.config_changed();
                }
                Loaded::Lyrics(key, found) if key == self.cx.lyrics.0 => {
                    self.cx.lyrics.1 = found.map(Arc::new);
                    self.redraw_all();
                }
                Loaded::Lyrics(..) => {}
                Loaded::Cover(key, Some((i, seed))) if key == self.cx.cover.0 => {
                    self.cx.cover.1 = self.gfx.bitmap(i.width, i.height, &i.bgra);
                    if let (None, Some(bitmap)) = (&self.cx.art, self.cx.cover.1.clone()) {
                        let scheme = Some(Scheme::new(SchemeSpec { seed, ..spec(&self.cx.config, None) }));
                        self.cx.art = Some(Artwork { bitmap, scheme });
                    }
                    self.redraw_all();
                }
                Loaded::Cover(..) => {}
                Loaded::WallpaperPicked(pick, path) => self.wallpaper_picked(pick, path),
                Loaded::WallpaperPreview(key, pictures) => {
                    if self.cx.wallpapers.asked.as_ref() == Some(&key) {
                        self.cx.wallpapers.preview = Some(pictures.layers(&self.gfx, PREVIEW, &self.cx.config));
                        self.redraw_all();
                    }
                }
                Loaded::Fronts(keys, pictures) => self.set_fronts(&keys, pictures),
                Loaded::Paint(start) => {
                    if self.settings.is_some() {
                        self.cx.wallpapers.paint = start.map(paint::Painting::new);
                        self.redraw_all();
                    }
                }
                Loaded::MaskKept(result) => {
                    self.cx.wallpapers.error = result.err().map(|e| format!("the mask could not be kept: {e}"));
                    // Everything that shows the old one has to read it.
                    self.cx.wallpapers.asked = None;
                    self.live.forget();
                    self.update_live();
                    self.fronts.clear();
                    self.update_fronts();
                    self.redraw_all();
                }
                Loaded::Avatar(i) => self.cx.avatar = self.gfx.bitmap(i.width, i.height, &i.bgra),
                Loaded::Power(actions) => self.cx.power = actions,
                Loaded::Wallpaper(seed) => {
                    self.wallpaper_seed = seed;
                    self.retheme();
                }
                Loaded::Timetable(Ok(days)) => {
                    // Off and on again, so that a second import replaces the first.
                    self.cx.timetable = None;
                    self.applied.prayers.own_timetable = false;
                    self.cx.config.prayers.own_timetable = true;
                    self.config_changed();
                    self.show_notice(Icon::TASK_ALT, "Timetable imported".into(), format!("{days} days"));
                }
                Loaded::ShelfFiles(files) if files.is_empty() => {
                    self.show_notice(Icon::CONTENT_PASTE, "No files on the clipboard".into(), "Copy files in Explorer first".into());
                }
                Loaded::ShelfFiles(files) => self.put_on_shelf(files, None),
                Loaded::ShelfMissing(files) => {
                    self.cx.shelf.set_missing(files);
                    self.redraw_all();
                }
                Loaded::Timetable(Err(error)) => self.show_notice(Icon::ERROR, "This file cannot be used".into(), error),
                Loaded::ArtSeed(track, seed) => {
                    let current = self.cx.track.as_ref().and_then(|t| t.art.as_ref()).map_or(0, |a| Arc::as_ptr(a) as usize);
                    if current == track
                        && let Some(art) = &mut self.cx.art
                    {
                        art.scheme = Some(Scheme::new(SchemeSpec { seed, ..spec(&self.cx.config, None) }));
                        self.redraw_all();
                    }
                }
            }
        }
    }

    fn load_icon_pack(&self) {
        let folder = self.cx.config.appearance.icon_pack.clone();
        self.background(move |send| {
            let pack = crate::packs::read(&folder);
            let _ = send.send(Loaded::IconPack(folder, pack));
        });
    }

    /// Apps, the pack or the choice of the user have changed.
    fn replace_icons(&mut self, pack: HashMap<String, PathBuf>) {
        let new = crate::packs::Replaced::new(pack, &self.cx.config.appearance.own_icons, &self.cx.apps);
        if new != self.cx.icons.replaced {
            self.cx.icons.replaced = new;
            self.redraw_all();
        }
    }

    fn open_apps(&self) -> std::collections::HashSet<String> {
        self.cx.windows.windows.iter().filter_map(|w| Some(w.exe.file_name()?.to_string_lossy().to_lowercase())).collect()
    }

    fn facts(&self, apps: std::collections::HashSet<String>) -> automation::Facts {
        let t = time::now();
        // The sun is told in the time of the chosen place, which can be another one than that of this computer.
        let shift = time::Zone::default().offset_now() - self.cx.zone.offset_now();
        let sun = prayer::day(&self.cx, prayer::date_of(&self.cx.zone.now()));
        let at = |p: monet_prayer::Prayer| {
            let i = monet_prayer::Prayer::ALL.iter().position(|q| *q == p)?;
            Some(i64::from((sun?.get(i).copied().flatten()? + shift).rem_euclid(1440)))
        };
        automation::Facts {
            minute: time::minutes_ever(&t),
            sunrise: at(monet_prayer::Prayer::Sunrise),
            sunset: at(monet_prayer::Prayer::Maghrib),
            battery: custom::battery(),
            unplugged: custom::is_on_battery(),
            apps,
            outputs: self.cx.sound.outputs.iter().map(|o| o.name.clone()).collect(),
            displays: widgets::display_count(),
        }
    }

    /// Looks what has happened since the last time, and does what the rules say.
    fn automate(&mut self, now: Instant) {
        if self.cx.config.automation.iter().all(|a| a.off) || self.cx.safe_mode {
            (self.facts, self.facts_at, self.facts_seen) = (None, None, None);
            return;
        }
        let due = self.facts_at.is_none_or(|t| t <= now);
        let (same_windows, same_sound) = match &self.facts_seen {
            Some((w, s)) => (Arc::ptr_eq(w, &self.cx.windows), Arc::ptr_eq(s, &self.cx.sound)),
            None => (false, false),
        };
        if !due && same_windows && same_sound {
            return;
        }
        self.facts_seen = Some((self.cx.windows.clone(), self.cx.sound.clone()));
        let mut apps = self.open_apps();
        // Titles change all the time, which means nothing here.
        if !due && same_sound && self.facts.as_ref().is_some_and(|f| f.apps == apps) {
            return;
        }
        if let Some(old) = &self.facts {
            // On another virtual desktop, or hidden: a program is closed when it does not run any more.
            let hidden = old.apps.difference(&apps).filter(|a| monet_platform::windows_list::is_running(a)).cloned().collect::<Vec<_>>();
            apps.extend(hidden);
        }
        let mut new = self.facts(apps);
        let left = 60 * automation::wait(&self.cx.config.automation, &new) - i64::from(time::now().wSecond) + 1;
        self.facts_at = Some(now + Duration::from_secs(left.max(1) as u64));
        // What is so when Monet starts has not just happened.
        let Some(mut old) = self.facts.take() else {
            self.facts = Some(new);
            return;
        };
        // The sound service needs a moment to find its devices.
        if old.outputs.is_empty() && !self.sound_known {
            old.outputs.clone_from(&new.outputs);
        }
        self.sound_known |= !new.outputs.is_empty();
        // Clocks that go back do not make the same moment come again.
        if (1..=180).contains(&(old.minute - new.minute)) {
            new.minute = old.minute;
        }
        self.facts = Some(new.clone());
        let fired = |a: &&automation::Auto| !a.off && a.when.happened(&old, &new);
        let todo: Vec<automation::Auto> = self.cx.config.automation.iter().filter(fired).cloned().collect();
        let mut texts = vec![];
        for rule in todo {
            match &rule.then {
                automation::Then::Notice { text } => texts.push((rule.when.words(), text.clone())),
                _ => self.do_then(&rule),
            }
        }
        if let Some((title, _)) = texts.first() {
            let words = texts.iter().map(|t| &*t.1).collect::<Vec<_>>().join("  ·  ");
            self.show_notice(Icon::NOTIFICATIONS, title.clone(), words);
        }
    }

    fn do_then(&mut self, rule: &automation::Auto) {
        use automation::Then;
        match &rule.then {
            Then::Dark => self.cx.config.appearance.mode = Mode::Dark,
            Then::Light => self.cx.config.appearance.mode = Mode::Light,
            Then::Profile { name } => {
                let cx = &mut self.cx;
                if let Some(i) = cx.profiles.all.iter().position(|p| p.name == *name) {
                    cx.profiles.choose(i, &mut cx.config, &cx.now);
                    cx.profiles.save();
                }
            }
            // Several at once are one notice, see above.
            Then::Notice { .. } => return,
            Then::Volume { percent } => self.cx.audio.set_volume(*percent as f32 / 100.0),
            Then::Mute => self.cx.audio.set_muted(true),
            Then::Output { name } => {
                let part = name.trim().to_lowercase();
                let device = self.cx.sound.outputs.iter().find(|o| !part.is_empty() && o.name.to_lowercase().contains(&part));
                if let Some(device) = device {
                    self.cx.audio.set_default_output(&device.id);
                }
            }
        }
        self.config_changed();
    }

    /// Looks for the lyrics of the song that plays, when that or the folder is another one.
    fn find_lyrics(&mut self) {
        let crate::config::Lyrics { folder, online, .. } = self.cx.config.lyrics.clone();
        let Some(track) = self.cx.track.clone().filter(|t| (online || !folder.as_os_str().is_empty()) && !t.title.is_empty()) else {
            self.cx.lyrics = Default::default();
            return;
        };
        let key = format!("{}\n{online}\n{}\n{}", folder.display(), track.artist, track.title);
        if key != self.cx.lyrics.0 {
            self.cx.lyrics = (key.clone(), None);
            self.background(move |send| {
                let found = crate::lyrics::look(&folder, online, (&track.title, &track.artist, &track.album), track.duration);
                let _ = send.send(Loaded::Lyrics(key, found.unwrap_or_default()));
            });
        }
    }

    /// Looks for a larger cover than the one that the program with the song has given to Windows.
    fn find_cover(&mut self) {
        let small = |t: &NowPlaying| t.art.as_ref().is_none_or(|a| a.width.min(a.height) < 400);
        let track = self.cx.track.clone().filter(|t| self.cx.config.lyrics.covers && !t.title.is_empty() && small(t));
        let Some(track) = track else {
            self.cx.cover = Default::default();
            return;
        };
        let (title, artist) = crate::lyrics::tidy(&track.title, &track.artist);
        let key = format!("{artist}\n{title}\n{}", track.album);
        if key != self.cx.cover.0 {
            self.cx.cover = (key.clone(), None);
            self.background(move |send| {
                let found = monet_music::covers::find(&title, &artist, &track.album).and_then(|b| image::load_memory(&b, 640));
                let _ = send.send(Loaded::Cover(key, found.map(|i| (seed_of(&i.bgra), i)).map(|(seed, i)| (i, seed))));
            });
        }
    }

    /// Lets profiles come and go. Looks only when something that a rule can ask for may have changed.
    fn follow_rules(&mut self, now: Instant) {
        if !self.cx.profiles.has_rules() || self.cx.safe_mode {
            self.rules_at = None;
            return;
        }
        let front = self.cx.windows.foreground;
        let changed = std::mem::take(&mut self.cx.profiles.changed);
        if !changed && front == self.rules_front && self.rules_at.is_some_and(|t| t > now) {
            return;
        }
        self.rules_front = front;
        let windows = &self.cx.windows.windows;
        let name =
            |w: &monet_platform::windows_list::OpenWindow| w.exe.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        // A window of Monet or a menu in front does not mean that the program before it is gone.
        let ours = |n: &str| n.eq_ignore_ascii_case("monet.exe");
        if let Some(w) = windows.iter().find(|w| Some(w.hwnd) == front && !ours(&name(w))) {
            (self.rules_window, self.cx.now.app) = (w.hwnd, name(w));
        } else if !windows.iter().any(|w| w.hwnd == self.rules_window) {
            self.cx.now.app.clear();
        }
        let t = time::now();
        self.cx.now.hour = u32::from(t.wHour);
        self.cx.now.on_battery = custom::is_on_battery();
        // Everything else tells when it changes.
        self.rules_at = Some(now + Duration::from_secs(3601 - u64::from(t.wMinute) * 60 - u64::from(t.wSecond)));
        let cx = &mut self.cx;
        if cx.profiles.follow(&mut cx.config, &cx.now) {
            cx.profiles.save();
            self.config_changed();
        }
    }

    fn media_changed(&mut self) {
        let old = self.cx.track.as_ref().and_then(|t| t.art.clone());
        self.cx.track = self.cx.media.current();
        self.find_lyrics();
        self.find_cover();
        let new = self.cx.track.as_ref().and_then(|t| t.art.clone());
        let same = match (&old, &new) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b) && self.cx.art.is_some(),
            (None, None) => true,
            _ => false,
        };
        if !same {
            // The old colours stay until the new ones are known, so that the widget does not flash.
            let scheme = self.cx.art.take().and_then(|a| a.scheme);
            if let Some(art) = new {
                self.cx.art = self.gfx.bitmap(art.width, art.height, &art.bgra).map(|bitmap| Artwork { bitmap, scheme });
                self.background(move |send| {
                    let _ = send.send(Loaded::ArtSeed(Arc::as_ptr(&art) as usize, seed_of(&art.bgra)));
                });
            }
        }
        self.redraw_all();
    }

    // ---- theme -----------------------------------------------------------------------------

    fn retheme(&mut self) {
        let seed = self.wallpaper_seed.filter(|_| self.cx.config.appearance.wallpaper_color);
        let to = Scheme::new(spec(&self.cx.config, seed));
        let themed = self.cx.config.appearance.icons == IconStyle::Themed;
        let tint = themed.then_some((to.primary_container, to.on_primary_container));
        if tint != self.cx.icons.tint {
            self.cx.icons.tint = tint;
            self.cx.icons.clear();
        }
        if to != self.to {
            self.from = self.cx.scheme.clone();
            self.to = to;
            self.blend = Spring::at(0.0);
            self.blend.retarget(1.0);
            if self.icons.runs() {
                self.update_icons();
            }
            if self.cx.wallpapers.shown.as_ref().is_some_and(|s| s.base != self.wallpaper_base()) {
                self.look_at_wallpaper();
            }
            // Artwork colours depend on light or dark as well.
            if let (Some(art), Some(track)) = (&mut self.cx.art, &self.cx.track)
                && let Some(pixels) = &track.art
            {
                let seed = seed_of(&pixels.bgra);
                art.scheme = Some(Scheme::new(SchemeSpec { seed, ..spec(&self.cx.config, None) }));
            }
        }
        self.redraw_all();
    }

    fn step_theme(&mut self, dt: f32) {
        if self.blend.is_settled() {
            return;
        }
        if self.cx.config.appearance.reduced_motion {
            self.blend.snap(1.0);
        }
        self.blend.step(THEME_BLEND, dt);
        self.cx.scheme = if self.blend.is_settled() { self.to.clone() } else { self.from.lerp(&self.to, self.blend.value) };
        if let Some((window, _)) = &self.settings {
            window.set_frame_color(self.cx.scheme.outline_variant.to_rgb(), self.cx.scheme.dark);
        }
        self.redraw_all();
    }

    fn motion(&self) -> Motion {
        Motion { speed: self.cx.config.appearance.animation_speed, reduced: self.cx.config.appearance.reduced_motion }
    }

    fn redraw_all(&mut self) {
        for bar in &mut self.bars {
            bar.window.dirty = true;
        }
        if let Some(p) = &mut self.panel {
            p.window.dirty = true;
        }
        if let Some((w, _)) = &mut self.settings {
            w.dirty = true;
        }
        if let Some(p) = &mut self.preview {
            p.window.dirty = true;
        }
        if let Some(b) = &mut self.banners {
            b.window.dirty = true;
        }
        for c in &mut self.cards {
            c.window_mut().dirty = true;
        }
    }

    fn watch_ground(&self) -> ground::Watch {
        let wake = waker(self.main.id(), Topic::Ground);
        ground::Watch::start(move || wake())
    }

    // ---- taskbar windows -------------------------------------------------------------------

    fn build_bars(&mut self) -> Result<()> {
        (self.tooltip, self.preview) = (None, None);
        self.bars.clear();
        self.cx.left_out.clear();
        self.facts_at = None;
        let (height, hides) = (self.bar_height(), self.hides());
        let mut monitors = monitors();
        // The primary display always starts at the origin.
        monitors.sort_by_key(|m| (m.1.left != 0 || m.1.top != 0, m.1.left));
        if !self.cx.config.taskbar.all_monitors {
            monitors.truncate(1);
        }
        for (monitor, area, scale) in monitors {
            let window = Window::new(&self.gfx, Kind::Bar, w!("MonetTaskbar"), "Monet taskbar", RECT { bottom: area.top + 1, ..area })?;
            let mut bar = Bar { reservation: None, window, monitor, area, scale, slide: hiding::Slide::new() };
            place_bar(&mut bar, height, self.tray.as_ref(), hides);
            bar.window.show(false);
            self.bars.push(bar);
        }
        // The bars take room from the displays, so the widgets come after them.
        self.update_cards();
        Ok(())
    }

    fn hides(&self) -> bool {
        self.cx.config.taskbar.auto_hide.when != Hide::Never
    }

    fn place_bars(&mut self) {
        let (height, hides) = (self.bar_height(), self.hides());
        for bar in &mut self.bars {
            place_bar(bar, height, self.tray.as_ref(), hides);
        }
    }

    fn bar_height(&self) -> f32 {
        let t = &self.cx.config.taskbar;
        t.height + if t.floating { 2.0 * bar::FLOAT } else { 0.0 }
    }

    /// Hides the bars of displays that a fullscreen app covers.
    fn update_visibility(&mut self) {
        if self.cx.windows.fullscreen_monitor.is_some() {
            // A film or a game has begun while they were there.
            self.banners = None;
        }
        self.slide_bars(Instant::now(), 0.0);
    }

    // ---- configuration ---------------------------------------------------------------------

    fn config_changed(&mut self) {
        let new = self.cx.config.clone();
        let old = std::mem::replace(&mut self.applied, new.clone());
        if new == old {
            return;
        }
        if !self.cx.safe_mode {
            new.save();
        }
        if new.appearance != old.appearance {
            self.retheme();
        }
        let looks = |c: &Config| (c.wallpaper.clone(), c.location.clone(), c.clock.clone(), c.appearance.clone());
        if looks(&new) != looks(&old) {
            self.look_at_wallpaper();
        }
        if new.taskbar.all_monitors != old.taskbar.all_monitors {
            self.rebuild_at = Some(Instant::now());
        } else if (new.taskbar.height, new.taskbar.floating) != (old.taskbar.height, old.taskbar.floating)
            || new.taskbar.auto_hide != old.taskbar.auto_hide
        {
            // The strips at the edge have the old size.
            self.bars.iter_mut().for_each(|b| b.slide.edge = None);
            self.place_bars();
        }
        if new.desktop != old.desktop {
            self.update_cards();
        }
        // Icons keep away from the widgets of the main display.
        let areas = |c: &Config| c.desktop.cards.iter().map(|c| (c.display.clone(), c.x, c.y, c.w, c.h)).collect::<Vec<_>>();
        if new.desktop.icons != old.desktop.icons || new.appearance != old.appearance || areas(&new) != areas(&old) {
            self.update_icons();
        }
        if new.equaliser != old.equaliser && (new.equaliser.on || old.equaliser.on) {
            self.equaliser_at.get_or_insert_with(|| Instant::now() + Duration::from_millis(150));
        }
        if new.files != old.files {
            widgets::tell_files();
        }
        if new.taskbar.pinned != old.taskbar.pinned {
            self.cx.regroup();
        }
        if new.appearance.icon_pack != old.appearance.icon_pack {
            self.load_icon_pack();
        } else if new.appearance.own_icons != old.appearance.own_icons {
            self.replace_icons(self.cx.icons.replaced.pack());
        }
        if new.automation != old.automation || new.location != old.location {
            // A new rule is not about what was before it.
            (self.facts, self.facts_at) = (None, None);
        }
        if new.lyrics != old.lyrics {
            self.find_lyrics();
            self.find_cover();
        }
        self.apply_system(false);
        self.apply_services(Some(&old));
        self.next_stats.get_or_insert_with(Instant::now);
        self.redraw_all();
    }

    /// Applies the settings that change how Windows itself behaves.
    fn apply_system(&mut self, starting: bool) {
        let replace = self.cx.config.taskbar.replace_windows_taskbar && self.has_watchdog && !self.bars.is_empty();
        if replace && self.guard.is_none() {
            match TaskbarGuard::hide() {
                Ok(guard) => self.guard = Some(guard),
                Err(error) => monet_recovery::log(&format!("could not hide the Windows taskbar: {error}")),
            }
        } else if !replace {
            self.release_taskbar();
            if starting && monet_recovery::has_saved_state() {
                monet_recovery::restore();
            }
        }
        self.tray.take_if(|t| !t.is_running());
        if self.guard.is_some() && self.tray.is_none() {
            self.tray = TrayHost::start(waker(self.main.id(), Topic::Tray));
        }
        let (config, shortcuts) = (&self.cx.config, &self.cx.config.shortcuts);
        let on = keys::On {
            windows_key: config.start.windows_key,
            alt_tab: config.switcher.alt_tab,
            tasks: shortcuts.tasks,
            snip: shortcuts.snip,
            clipboard: shortcuts.clipboard,
            emoji: shortcuts.emoji,
            run: shortcuts.run,
        };
        let wanted = on.any() && !self.cx.safe_mode;
        if wanted && self.keys.is_none() {
            self.keys = Keys::watch(self.main.hwnd(), self.msg_command);
        } else if !wanted {
            self.keys = None;
        }
        if let Some(keys) = &self.keys {
            keys.set(on);
        }
    }

    /// Gives tray and taskbar back to Windows.
    fn release_taskbar(&mut self) {
        self.tray = None;
        self.cx.tray.clear();
        self.guard = None;
    }

    fn time_jumped(&mut self) {
        // The file holds times of the clock, which may have been set.
        self.cx.act(Action::TimersChanged);
        self.look_at_wallpaper();
        if self.prayer_check.is_some() {
            self.prayer_check = Some(Instant::now());
        }
        self.redraw_all();
    }

    fn tray_changed(&mut self) {
        let Some(tray) = &self.tray else { return };
        let new = tray.icons();
        // Icons in the panel may change many times a second. The bar shows only their number.
        let on_bar = |icons: &[TrayIcon]| {
            let pinned = icons.iter().filter(|i| self.cx.is_tray_pinned(i));
            (icons.len(), pinned.map(|i| (i.id, i.image.as_ref().map(Arc::as_ptr))).collect::<Vec<_>>())
        };
        if on_bar(&new) != on_bar(&self.cx.tray) {
            for bar in &mut self.bars {
                bar.window.dirty = true;
            }
        }
        self.cx.tray_bitmaps.retain(|id, _| new.iter().any(|i| i.id == *id));
        self.cx.tray = new;
        if let Some(p) = &mut self.panel
            && matches!(p.panel, Panel::Tray)
        {
            p.window.dirty = true;
        }
    }

    fn tray_click(&mut self, source: isize, icon: u64, click: TrayClick, cell: Rect) {
        let window = self.panel.as_ref().map(|p| &p.window).filter(|w| w.id() == source);
        let window = window.or_else(|| self.bars.iter().map(|b| &b.window).find(|w| w.id() == source));
        let (Some(tray), Some(window)) = (&self.tray, window) else { return };
        // The first click of a double click counts as a click, as in Windows.
        let again = |last: &(u64, Instant)| last.0 == icon && last.1.elapsed() < Duration::from_millis(double_click_time());
        let double = click == TrayClick::Left && self.last_tray_click.as_ref().is_some_and(again);
        self.last_tray_click = (click == TrayClick::Left && !double).then(|| (icon, Instant::now()));
        // Programs open their menu at this place: at the mouse, or at the icon when the keyboard was used.
        let r = to_screen(window, cell);
        let mut at = POINT::default();
        // SAFETY: plain query.
        let known = unsafe { GetCursorPos(&mut at) }.is_ok();
        if !known || at.x < r.left || at.x >= r.right || at.y < r.top || at.y >= r.bottom {
            at = POINT { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2 };
        }
        tray.click(icon, if double { TrayClick::Double } else { click }, (at.x, at.y));
    }

    /// Starts what the configuration uses and stops the rest.
    fn apply_services(&mut self, old: Option<&Config>) {
        let config = &self.cx.config;
        let main = self.main.id();
        let quick = config.taskbar.shows(Widget::QuickSettings);
        if !quick {
            // Both can be inside a call to Windows that takes a while.
            let services = (self.cx.network.take(), self.cx.bluetooth.take());
            if services.0.is_some() {
                std::thread::spawn(move || drop(services));
            }
        } else if self.cx.network.is_none() {
            self.cx.network = Some(NetworkService::start(waker(main, Topic::Network)));
            self.cx.bluetooth = Some(BluetoothService::start(waker(main, Topic::Bluetooth)));
        }
        if config.keeps_clipboard() {
            let rules = clip::rules(&config.clipboard);
            match &self.cx.clipboard {
                Some(service) => service.set_rules(rules),
                None => self.cx.clipboard = Some(ClipboardService::start(rules, waker(main, Topic::Clipboard))),
            }
        } else {
            self.cx.clipboard = None;
            self.cx.clip_bitmaps.clear();
        }
        if !config.taskbar.shows(Widget::Notifications) {
            (self.cx.notifications, self.cx.seen_notifications) = (None, None);
            (self.told, self.banners) = (None, None);
        } else if self.cx.notifications.is_none() {
            self.cx.notifications = NotificationService::start(waker(main, Topic::Notifications));
        }
        if !config.uses(Widget::Usage) {
            self.cx.limits = None;
        } else if self.cx.limits.is_none() {
            let file = monet_recovery::state_dir().join(usage::CLAUDE_FILE);
            self.cx.limits = UsageService::start(file, waker(main, Topic::Usage));
        }
        if !quick && !config.taskbar.shows(Widget::Brightness) {
            // It ends only after the monitor has answered, which can take seconds.
            if let Some(service) = self.cx.brightness.take() {
                std::thread::spawn(move || drop(service));
            }
        } else if self.cx.brightness.is_none() {
            self.cx.brightness = Some(BrightnessService::start(waker(main, Topic::Brightness)));
        }
        if old.is_none_or(|o| o.location != config.location) {
            self.cx.zone = config.location.as_ref().map(|l| Zone::named(&l.timezone)).unwrap_or_default();
        }
        let is_shown = config.taskbar.shows(Widget::Weather) || config.needs_weather();
        let place = config.location.as_ref().filter(|_| config.weather.enabled && is_shown);
        let request =
            place.map(|l| Request { latitude: l.latitude, longitude: l.longitude, every_minutes: config.weather.refresh_minutes });
        if request.is_some() || self.cx.weather.is_some() {
            let start = || WeatherService::start(monet_recovery::state_dir(), waker(main, Topic::Weather));
            let service = self.cx.weather.get_or_insert_with(start);
            // Without a request the service forgets the last forecast, on the disk as well.
            service.set_request(request);
            if request.is_none() {
                self.cx.weather = None;
            }
        } else if old.is_none() {
            // Left behind when Monet ended before it could delete it.
            monet_weather::forget(&monet_recovery::state_dir());
        }
        if config.prayers.own_timetable != old.is_some_and(|o| o.prayers.own_timetable) {
            let read = || Timetable::parse(&std::fs::read_to_string(config::timetable_path()).ok()?).ok();
            self.cx.timetable = config.prayers.own_timetable.then(read).flatten();
            if !config.prayers.own_timetable {
                let _ = std::fs::remove_file(config::timetable_path());
            }
        }
        let notify = config.prayers.notify && config.location.is_some();
        self.prayer_check = notify.then(Instant::now);
    }

    /// Announces a prayer in the minute in which it begins, then waits for the next minute.
    fn check_prayer(&mut self, now: Instant) {
        let t = self.cx.zone.now();
        let today = prayer::date_of(&t);
        let minute = i32::from(t.wHour) * 60 + i32::from(t.wMinute);
        let day = |d| prayer::day(&self.cx, d).unwrap_or_default();
        let begins = prayer::beginning(day(today.previous()), day(today), minute);
        if let Some((prayer, late)) = begins
            && let key = (if late { today.previous() } else { today }, prayer)
            && self.announced.replace(key) != Some(key)
        {
            let place = self.cx.config.location.as_ref().map_or_else(String::new, |l| l.name.clone());
            let text = format!("{} · {place}", prayer::clock_text(&self.cx, minute));
            self.show_notice(Icon::MOSQUE, format!("Time for {}", prayer.name()), text);
        }
        let left = 60_020 - u64::from(t.wSecond) * 1000 - u64::from(t.wMilliseconds);
        self.prayer_check = Some(now + Duration::from_millis(left));
    }

    fn put_on_shelf(&mut self, files: Vec<PathBuf>, at: Option<usize>) {
        if !self.cx.shelf.insert(files, at) {
            self.show_notice(Icon::FOLDER_OPEN, "The shelf is full".into(), "Not all files were added".into());
        }
        self.cx.act(Action::ShelfChanged);
    }

    fn notified(&mut self) {
        let Some(service) = &self.cx.notifications else { return };
        let config = &self.cx.config.notifications;
        let new = notify::fresh(&service.state(), &mut self.told, &config.muted, config.banners);
        // Nobody wants them over a film or a game. They wait in the panel.
        let open = self.cx.open == Some("notifications");
        // In the panel they are there already, and a banner would lie over its buttons.
        if !new.is_empty() && !open && self.cx.windows.fullscreen_monitor.is_none() {
            let until = Instant::now() + Duration::from_secs(u64::from(config.seconds));
            if self.banners.is_none() {
                let place = RECT { left: 0, top: 0, right: 1, bottom: 1 };
                match Window::new(&self.gfx, Kind::Bar, w!("MonetBanners"), "Notifications", place) {
                    Ok(window) => self.banners = Some(Banners::new(window)),
                    Err(error) => monet_recovery::log(&format!("could not show a banner: {error}")),
                }
            }
            if let Some(b) = &mut self.banners {
                b.add(new, until);
            }
            if config.sound {
                // SAFETY: plain call; plays in the background.
                let _ = unsafe { MessageBeep(MB_ICONINFORMATION) };
            }
        }
        if open || self.cx.seen_notifications.is_none() {
            self.see_notifications();
        }
        if let Some(p) = self.panel.as_mut().filter(|_| open) {
            // Another one may lie under the pointer now, and removing cannot be undone.
            p.window.mem.ignore_presses(Duration::from_millis(double_click_time()));
        }
        self.redraw_all();
    }

    /// All that are there now do not count as new any more.
    fn see_notifications(&mut self) {
        let Some(service) = &self.cx.notifications else { return };
        let state = service.state();
        if state.access != Access::Unknown {
            self.cx.seen_notifications = Some(state.items.iter().map(|n| n.id).collect());
        }
    }

    fn draw_banners(&mut self) {
        let (motion, scheme) = (self.motion(), self.cx.scheme.clone());
        let (Some(b), Some(bar)) = (&mut self.banners, self.bars.first()) else { return };
        let px = |v: f32| (v * bar.scale).round() as i32;
        let (w, h) = b.size();
        let (w, h, gap) = (px(w), px(h), px(12.0));
        let corner = self.cx.config.notifications.corner;
        let left = if matches!(corner, Corner::TopLeft | Corner::BottomLeft) { bar.area.left + gap } else { bar.area.right - gap - w };
        let below = bar.window.area().top - gap - h;
        let top = if matches!(corner, Corner::TopLeft | Corner::TopRight) { bar.area.top + gap } else { below };
        let area = RECT { left, top, right: left + w, bottom: top + h };
        if b.window.area() != area {
            b.window.set_area(area);
        }
        let cx = &mut self.cx;
        let (window, cards) = b.split();
        let result = window.draw(&self.gfx, &scheme, motion, |ui| notify::draw_banners(ui, cx, cards));
        if !window.is_visible() {
            window.show(false);
        }
        self.check(result);
    }

    fn check_usage(&mut self) {
        if let Some(limits) = &self.cx.limits {
            let notice = usage::warning(&limits.state(), self.cx.config.usage.warn_at, &mut self.usage_told, time::unix_now());
            if let Some((title, text)) = notice {
                self.show_notice(Icon::SPEED, title, text);
            }
        }
        self.redraw_all();
    }

    fn check_timers(&mut self) {
        let ended = self.cx.timers.take_ended(timers::ticks());
        // A little late rather than early: the tick count moves in steps of up to 16 ms.
        let next = self.cx.timers.next(timers::ticks());
        self.timer_check = next.map(|ms| Instant::now() + Duration::from_millis(ms as u64 + 20));
        if !ended.is_empty() {
            self.cx.timers.save();
            let (title, text) = timers::notice(&ended);
            self.show_notice(Icon::TIMER, title, text);
            // SAFETY: plain call; plays a sound of the user's sound scheme in the background.
            let _ = unsafe { MessageBeep(MB_ICONINFORMATION) };
            self.redraw_all();
        }
    }

    // ---- app switcher ----------------------------------------------------------------------

    fn open_switcher(&mut self, back: bool, stays: bool) {
        self.close_switcher();
        self.close_panel(false);
        (self.tooltip, self.preview) = (None, None);
        let kind = if stays { Kind::Popup } else { Kind::Bar };
        let window = match Window::new(&self.gfx, kind, w!("MonetSwitcher"), "App switcher", RECT { left: 0, top: 0, right: 1, bottom: 1 })
        {
            Ok(window) => window,
            Err(error) => {
                keys::released();
                return monet_recovery::log(&format!("could not open the app switcher: {error}"));
            }
        };
        // A short press only switches. The pictures would just flash.
        let shows_at = Instant::now() + if stays { Duration::ZERO } else { Duration::from_millis(90) };
        self.switcher = Switcher::new(window, &self.cx.windows, back, stays, shows_at);
        if self.switcher.is_none() {
            keys::released();
        }
        self.alt_missing = None;
    }

    fn close_switcher(&mut self) {
        if self.switcher.take().is_some() {
            keys::released();
            self.trim_at = Some(Instant::now() + Duration::from_secs(3));
        }
    }

    /// Answers the keyboard hook and the switcher itself.
    fn switch(&mut self, command: usize) {
        keys::answered();
        match command {
            keys::NEXT | keys::PREVIOUS if self.switcher.is_none() => self.open_switcher(command == keys::PREVIOUS, false),
            // These do not say that the keys are free: the hook knows, and may have begun the next round already.
            keys::CANCEL => self.switcher = None,
            keys::DONE => {
                if let Some(s) = self.switcher.take() {
                    self.trim_at = Some(Instant::now() + Duration::from_secs(3));
                    windows_list::activate(s.selected());
                }
            }
            keys::CLOSE => {
                if let Some(s) = &self.switcher {
                    windows_list::close(s.selected());
                }
            }
            _ => {
                if let Some(s) = &mut self.switcher {
                    s.go(command);
                }
            }
        }
    }

    fn draw_switcher(&mut self) {
        let (motion, scheme) = (self.motion(), self.cx.scheme.clone());
        // On the display of the window in front.
        let front = self.cx.windows.foreground.and_then(|f| self.cx.windows.windows.iter().find(|w| w.hwnd == f)).map(|w| w.monitor);
        let Some(bar) = self.bars.iter().find(|b| Some(b.monitor) == front).or(self.bars.first()) else { return self.close_switcher() };
        let (screen, scale) = (bar.area, bar.scale);
        let Some(s) = &mut self.switcher else { return };
        s.refresh(&self.cx);
        if s.is_empty() && !s.stays {
            return self.close_switcher();
        }
        let room = |a: i32, b: i32| (b - a) as f32 / scale;
        let room = (room(screen.left, screen.right) * 0.9, room(screen.top, screen.bottom) * 0.85);
        let (w, h) = s.layout(self.cx.config.switcher.size, room);
        let (w, h) = ((w * scale).round() as i32, (h * scale).round() as i32);
        let (left, top) = ((screen.left + screen.right - w) / 2, (screen.top + screen.bottom - h) / 2);
        let area = RECT { left, top, right: left + w, bottom: top + h };
        if s.window.area() != area {
            s.window.set_area(area);
        }
        let cx = &mut self.cx;
        let mut alpha = 0.0;
        let (window, parts) = s.split();
        let result = window.draw(&self.gfx, &scheme, motion, |ui| alpha = switcher::draw(ui, cx, parts));
        s.place_pictures(alpha);
        if !s.window.is_visible() {
            s.window.show(s.stays);
        }
        self.check(result);
    }

    // ---- notices ---------------------------------------------------------------------------

    fn show_notice(&mut self, icon: Icon, title: String, text: String) {
        let Some(bar) = self.bars.first() else { return };
        let (scale, area) = (bar.scale, bar.area);
        let top = bar.window.area().top;
        let px = |v: f32| (v * scale).round() as i32;
        let width = self.gfx.measure(&title, text::TITLE_SMALL).max(self.gfx.measure(&text, text::BODY_MEDIUM)) + 100.0;
        let width = px(width.clamp(260.0, 560.0));
        let left = (area.left + area.right - width) / 2;
        let place = RECT { left, top: top - px(96.0), right: left + width, bottom: top - px(12.0) };
        self.notice = None;
        match Window::new(&self.gfx, Kind::Overlay, w!("MonetNotice"), &title, place) {
            Ok(window) => {
                self.notice = Some(Notice { icon, title, text, until: Instant::now() + Duration::from_secs(8), window });
                self.draw_notice();
                if let Some(n) = &self.notice {
                    n.window.show(false);
                }
            }
            Err(error) => monet_recovery::log(&format!("could not show a notice: {error}")),
        }
    }

    fn draw_notice(&mut self) {
        let (motion, scheme) = (self.motion(), self.cx.scheme.clone());
        let Some(n) = &mut self.notice else { return };
        let leaving = n.until <= Instant::now();
        let mut gone = false;
        let result = n.window.draw(&self.gfx, &scheme, motion, |ui| {
            let t = ui.spring_from(id("notice"), 0, 0.0, if leaving { 0.0 } else { 1.0 }, motion::DEFAULT_SPATIAL);
            gone = leaving && t < 0.02;
            let s = ui.s;
            let card = ui.bounds.inset(8.0).translate(0.0, (1.0 - t) * 40.0);
            ui.with_alpha(t, |ui| {
                ui.shadow(card, shape::XL, 0.8);
                ui.fill(card, shape::XL, s.inverse_surface);
                let mut inner = card.inset_xy(18.0, 0.0);
                ui.icon(inner.cut_left(28.0), n.icon, 28.0, 1.0, s.inverse_primary);
                inner.cut_left(16.0);
                let block = inner.centered(inner.w, 42.0);
                ui.text(rect(block.x, block.y, block.w, 22.0), &n.title, text::TITLE_SMALL, s.inverse_on_surface, Align::Start);
                ui.text(rect(block.x, block.y + 22.0, block.w, 20.0), &n.text, text::BODY_MEDIUM, s.inverse_on_surface, Align::Start);
            });
            ui.wake_after(n.until.saturating_duration_since(Instant::now()).max(Duration::from_millis(1)));
        });
        if !self.check(result) || gone {
            self.notice = None;
        }
    }

    fn import_timetable(&self) {
        self.background(move |send| {
            let Some(path) = monet_platform::dialog::open_file("Mosque timetable", "*.csv;*.txt") else { return };
            let read = std::fs::read(&path).map_err(|e| e.to_string());
            let text = read.map(|b| String::from_utf8_lossy(&b).into_owned());
            let result = text.and_then(|t| {
                let table = Timetable::parse(&t)?;
                config::write_atomic("timetable.csv", &t).map_err(|e| e.to_string())?;
                Ok(table.len())
            });
            let _ = send.send(Loaded::Timetable(result));
        });
    }

    // ---- panels ----------------------------------------------------------------------------

    fn toggle(&mut self, source: isize, panel: Panel, origin: Rect) {
        if let Some(open) = &self.panel
            && !open.closing
            && open.panel.name() == panel.name()
            && !matches!(panel, Panel::Menu(_))
        {
            return self.close_panel(true);
        }
        if let Err(error) = self.open_panel(source, panel, origin) {
            monet_recovery::log(&format!("could not open a panel: {error}"));
        }
    }

    fn open_panel(&mut self, source: isize, panel: Panel, origin: Rect) -> Result<()> {
        let since = Instant::now();
        // Opened with keys, these come where the user is looking.
        let config = &self.cx.config;
        let at_mouse = source == 0
            && match panel {
                Panel::Clipboard => config.clipboard.at_mouse,
                Panel::Emoji => config.emoji.at_mouse,
                Panel::Run => config.run.at_mouse,
                _ => false,
            };
        let follows = source == 0 && matches!(panel, Panel::Clipboard | Panel::Emoji | Panel::Run);
        let mut mouse = POINT::default();
        // SAFETY: plain queries.
        let near = unsafe {
            let known = GetCursorPos(&mut mouse).is_ok();
            let front = MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTONEAREST).0 as isize;
            let has = |a: &RECT| known && (a.left..a.right).contains(&mouse.x) && (a.top..a.bottom).contains(&mouse.y);
            self.bars.iter().find(|b| follows && if at_mouse { has(&b.area) } else { b.monitor == front })
        };
        let at_mouse = at_mouse && near.is_some();
        let bar = near.or(self.bars.iter().find(|b| b.window.id() == source)).or(self.bars.first());
        let Some(bar) = bar else { return Ok(()) };
        let bar_id = bar.window.id();
        let mut bar_at = RECT::default();
        // SAFETY: plain queries.
        let previous = unsafe {
            GetWindowRect(bar.window.hwnd(), &mut bar_at)?;
            GetForegroundWindow()
        };
        let card = self.card_anchor(source);
        // From a widget on the desktop it opens on the display of that, which may have no taskbar.
        let (at, a, scale) = card.unwrap_or((bar_at, bar.area, bar.window.scale()));
        let screen =
            rect(a.left as f32 / scale, a.top as f32 / scale, (a.right - a.left) as f32 / scale, (a.bottom - a.top) as f32 / scale);
        let origin = origin.translate(at.left as f32 / scale, at.top as f32 / scale);
        let floating = self.cx.config.taskbar.floating;
        let bottom = match card {
            Some(_) => screen.bottom() - 8.0,
            None => bar_at.top as f32 / scale - if floating { 0.0 } else { 8.0 },
        };
        let (origin, bottom) = if at_mouse {
            let (x, y) = (mouse.x as f32 / scale, mouse.y as f32 / scale);
            (rect(x, y, 2.0, 2.0), bottom)
        } else {
            (origin, bottom)
        };
        let (w, h) =
            panel_size(&panel, &self.cx, (&PrayerState::default(), &QuickState::default(), &TimerState::default(), &RunState::default()));
        // Lyrics can come later, and a window does not grow without a flicker.
        let w = if matches!(panel, Panel::NowPlaying) { panels::NOW_PLAYING } else { w };
        // Beside the mouse it hangs down from there, as far as the taskbar lets it.
        let bottom = if at_mouse { (origin.y + 16.0 + h).min(bottom) } else { bottom };
        const EDGE: f32 = 8.0;
        let w = w.min(screen.w - 2.0 * EDGE);
        let over = match (&panel, self.cx.config.start.place) {
            (Panel::Start, Place::Left) => screen.x,
            (Panel::Start, Place::Middle) => screen.center().x,
            _ => origin.center().x,
        };
        let x = (over - w / 2.0).max(screen.x + EDGE).min(screen.right() - EDGE - w);
        let space = bottom - screen.y - EDGE;
        // These grow and shrink with their content.
        let room = if matches!(
            panel,
            Panel::Volume
                | Panel::Tray
                | Panel::Weather
                | Panel::Prayer
                | Panel::Brightness
                | Panel::Quick
                | Panel::Timers
                | Panel::Clipboard
                | Panel::Emoji
                | Panel::Run
                | Panel::Shelf
                | Panel::Usage
                | Panel::Notifications
        ) {
            space
        } else {
            h.min(space)
        };
        let room = if matches!(panel, Panel::Menu(_)) && card.is_some() {
            // Beside the mouse, and above it where there is no room below.
            let y = if origin.bottom() + 4.0 + h <= bottom { origin.bottom() + 4.0 } else { (origin.y - 4.0 - h).max(screen.y + EDGE) };
            rect(origin.x.min(screen.right() - EDGE - w).max(screen.x + EDGE), y, w, h)
        } else {
            rect(x, bottom - room, w, room)
        };
        // The window covers the panel, its shadow and the widget it grows out of.
        const SHADOW: f32 = 24.0;
        let left = (room.x - SHADOW).min(origin.x).max(screen.x);
        let top = (room.y - SHADOW).min(origin.y).max(screen.y);
        // The widget on the taskbar is always the lowest.
        let low =
            if card.is_some() || at_mouse { origin.bottom().max(room.bottom() + SHADOW).min(screen.bottom()) } else { origin.bottom() };
        let right = (room.right() + SHADOW).max(origin.right()).min(screen.right());
        let px = |v: f32| (v * scale).round() as i32;
        let area = RECT { left: px(left), top: px(top), right: px(right), bottom: px(low) };

        // One panel at a time. A closing one makes room at once.
        let previous = self.panel.take().map_or(previous, |p| p.previous);
        (self.tooltip, self.preview) = (None, None);
        self.trim_at = None;
        let window = Window::new(&self.gfx, Kind::Popup, w!("MonetPanel"), panel_title(&panel), area)?;
        let (dx, dy) = (-area.left as f32 / scale, -area.top as f32 / scale);
        self.cx.open = Some(panel.name());
        if matches!(panel, Panel::Quick)
            && let Some(bluetooth) = &self.cx.bluetooth
        {
            bluetooth.refresh();
        }
        if matches!(panel, Panel::Shelf) {
            // Not here, because a network drive can take seconds to say no.
            let files = self.cx.shelf.paths();
            self.background(move |send| {
                let _ = send.send(Loaded::ShelfMissing(files.into_iter().filter(|f| !f.exists()).collect()));
            });
        }
        if matches!(panel, Panel::Notifications)
            && let Some(service) = &self.cx.notifications
        {
            service.refresh();
            self.see_notifications();
        }
        if matches!(panel, Panel::Usage)
            && let Some(limits) = &self.cx.limits
        {
            limits.refresh();
        }
        // Finds apps that were installed or removed since. The menu opens with the list it has.
        if matches!(panel, Panel::Start) && self.apps_at.elapsed() > Duration::from_secs(60) {
            self.load_apps();
        }
        let mut window = window;
        if matches!(panel, Panel::Shelf) {
            window.set_drop_area(Some(room.translate(dx, dy)), transfer::files);
        }
        self.panel = Some(OpenPanel {
            panel,
            bar: bar_id,
            window,
            area: room.translate(dx, dy),
            origin: origin.translate(dx, dy),
            room: room.translate(dx, dy),
            closing: false,
            gone: false,
            previous,
            start: StartState::default(),
            calendar: CalendarState::default(),
            tray: TrayState::default(),
            prayer: PrayerState::default(),
            display: DisplayState::default(),
            quick: QuickState::default(),
            timers: TimerState::default(),
            clip: ClipState::default(),
            signs: EmojiState::default(),
            run: RunState::default(),
            shelf: ShelfState::default(),
            notify: NotifyState::default(),
        });
        // The first frame is drawn before the window appears, so nothing flashes.
        self.draw_panel();
        if let Some(p) = &self.panel {
            p.window.show(true);
            if let Some(trace) = &self.trace {
                trace.opened(&p.panel, since);
            }
        }
        self.redraw_all();
        Ok(())
    }

    /// Closes the panel, and says which window was in front before it.
    fn leave_panel(&mut self) -> isize {
        let to = self.panel.as_ref().map_or(0, |p| p.previous.0 as isize);
        self.close_panel(true);
        to
    }

    fn close_panel(&mut self, give_back_focus: bool) {
        let Some(p) = &mut self.panel else { return };
        if p.closing {
            return;
        }
        p.closing = true;
        p.window.dirty = true;
        self.cx.open = None;
        // SAFETY: plain calls; a window that is gone makes them fail harmlessly.
        unsafe {
            if give_back_focus && GetForegroundWindow() == p.window.hwnd() && !p.previous.is_invalid() {
                let _ = SetForegroundWindow(p.previous);
            }
        }
        for bar in &mut self.bars {
            bar.window.dirty = true;
        }
    }

    fn draw_panel(&mut self) {
        let since = Instant::now();
        let motion = self.motion();
        let scheme = self.cx.scheme.clone();
        let Some(p) = &mut self.panel else { return };
        let OpenPanel {
            panel,
            window,
            origin,
            area,
            room,
            closing,
            gone,
            start,
            calendar,
            tray,
            prayer,
            display,
            quick,
            timers,
            clip,
            signs,
            run,
            shelf,
            notify,
            ..
        } = p;
        let cx = &mut self.cx;
        let color = match panel {
            Panel::Menu(_) => scheme.surface_container_low,
            Panel::NowPlaying => panels::now_playing_color(cx),
            _ => scheme.surface_container,
        };
        let radius = if matches!(panel, Panel::Menu(_)) { shape::L_INCREASED } else { shape::XL };
        let result = window.draw(&self.gfx, &scheme, motion, |ui| {
            let key = id("panel");
            let (w, h) = panel_size(panel, cx, (prayer, quick, timers, run));
            // Only the player is ever narrower than its window. It stays over its widget as far as it can.
            let w = ui.spring(key, 2, w.min(room.w), motion::DEFAULT_SPATIAL).min(room.w);
            let x = (origin.center().x - w / 2.0).min(room.right() - w).max(room.x);
            let h = ui.spring(key, 1, h.min(room.h), motion::DEFAULT_SPATIAL).min(room.h);
            let full = rect(x, room.bottom() - h, w, h);
            *area = full;
            let spring = if *closing { motion::SLOW_EFFECTS } else { motion::DEFAULT_SPATIAL };
            let t = ui.spring_from(key, 0, 0.0, if *closing { 0.0 } else { 1.0 }, spring);
            *gone = *closing && t < 0.02;
            let shown = origin.lerp(full, t);
            let corner = origin.h.min(48.0) / 2.0 * (1.0 - t) + radius * t;
            let seen = (t * 5.0).min(1.0);
            ui.with_alpha(seen, |ui| {
                ui.shadow(shown, corner, t.clamp(0.0, 1.0));
                ui.fill(shown, corner, color);
            });
            let fade = ((t - 0.3) / 0.6).clamp(0.0, 1.0);
            let mut content = |ui: &mut Ui| {
                ui.with_alpha(fade, |ui| {
                    ui.without_input(*closing, |ui| match panel {
                        Panel::Start => start::draw(ui, cx, start, full),
                        Panel::NowPlaying => panels::now_playing(ui, cx, full),
                        Panel::Volume => panels::volume(ui, cx, full),
                        Panel::Calendar => panels::calendar(ui, cx, calendar, full),
                        Panel::Tray => panels::tray(ui, cx, tray, full),
                        Panel::Weather => weather::panel(ui, cx, full),
                        Panel::Prayer => prayer::panel(ui, cx, prayer, full),
                        Panel::Brightness => display::panel(ui, cx, display, full),
                        Panel::Quick => quick::panel(ui, cx, quick, full),
                        Panel::Timers => timers::panel(ui, cx, timers, full),
                        Panel::Clipboard => clip::panel(ui, cx, clip, full),
                        Panel::Emoji => emoji::panel(ui, cx, signs, full),
                        Panel::Run => run_box::panel(ui, cx, run, full),
                        Panel::Shelf => shelf::panel(ui, cx, shelf, full),
                        Panel::Usage => usage::panel(ui, cx, full),
                        Panel::Notifications => notify::panel(ui, cx, notify, full),
                        Panel::Menu(menu) => {
                            if panels::menu(ui, cx, menu, full) {
                                cx.act(Action::ClosePanel);
                            }
                        }
                    });
                });
            };
            if (0..3).any(|c| ui.is_moving(key, c)) {
                ui.with_shape(shown, corner, content);
            } else {
                content(ui);
            }
            if ui.take_key(VK_ESCAPE) {
                cx.act(Action::ClosePanel);
            }
            if !*closing {
                ui.hints();
            }
        });
        self.traced("panel", since);
        if !self.check(result)
            && let Some(p) = &mut self.panel
        {
            // It cannot finish its closing animation.
            p.gone = p.closing;
        }
    }

    fn traced(&mut self, window: &'static str, since: Instant) {
        if let Some(trace) = &mut self.trace {
            trace.frame(window, since);
        }
    }

    fn draw_bar(&mut self, index: usize) {
        let since = Instant::now();
        // Tooltips change without a wake-up.
        self.tray_changed();
        let (motion, scheme) = (self.motion(), self.cx.scheme.clone());
        let bar = &mut self.bars[index];
        let monitor = bar.monitor;
        let cx = &mut self.cx;
        cx.tips.clear();
        let before = cx.left_out.get(&monitor).cloned();
        let result = bar.window.draw(&self.gfx, &scheme, motion, |ui| bar::draw(ui, cx, monitor));
        // The settings say which widgets have no room.
        if cx.left_out.get(&monitor) != before.as_ref()
            && let Some((window, _)) = &mut self.settings
        {
            window.dirty = true;
        }
        // Quicker when a preview is open already, but not so quick that it changes on the way to it.
        let pause = Duration::from_millis(if self.preview.is_some() { 150 } else { 400 });
        let hovered = bar.window.mem.rested_on(pause);
        let rested = bar.window.mem.rested_on(Duration::from_millis(600));
        let tip = rested.and_then(|(id, at)| cx.tips.iter().find(|t| t.0 == id).map(|t| (id, at, t.1.clone())));
        let shelf = cx.config.taskbar.shows(Widget::Shelf).then(|| cx.places.get(&Widget::Shelf).copied()).flatten();
        bar.window.set_drop_area(shelf, transfer::files);
        if let (Some(tray), 0) = (&self.tray, index) {
            let (mut button, mut icons) = (RECT::default(), Vec::new());
            for (id, r) in &cx.tray_places {
                match id {
                    0 => button = to_screen(&bar.window, *r),
                    _ => icons.push((*id, to_screen(&bar.window, *r))),
                }
            }
            tray.set_places(button, icons);
        }
        self.traced("taskbar", since);
        if self.check(result) {
            self.update_preview(index, hovered);
            self.update_tooltip(index, tip);
        }
    }

    fn update_preview(&mut self, bar: usize, hovered: Option<(Id, Rect)>) {
        // Every bar is drawn after a click, so the button can be on another one than this.
        if self.unwanted_preview != 0 && self.bars.iter().any(|b| b.window.mem.hot() == self.unwanted_preview) {
            return;
        }
        let Some(bar) = self.bars.get(bar) else { return };
        self.unwanted_preview = 0;
        let owner = bar.window.id();
        let Some((key, at)) = hovered.filter(|_| self.panel.is_none()) else { return };
        let found = self.cx.groups.iter().find(|g| id(("app", &g.app, bar.monitor)) == key && !g.windows.is_empty());
        let Some((app, count)) = found.map(|g| (g.app.clone(), g.windows.len())) else {
            return self.preview = None;
        };
        if self.preview.as_ref().is_some_and(|p| p.key == key && p.bar == owner) {
            return;
        }
        let Some(area) = self.preview_area(bar, at.center().x, count) else {
            // shortcut: too many windows for one row show no pictures; the button opens a list of them.
            return self.preview = None;
        };
        if self.preview.as_ref().is_some_and(|p| p.bar != owner) {
            self.preview = None;
        }
        if let Some(p) = &mut self.preview {
            p.switch(key, app);
            p.window.set_area(area);
        } else {
            match Window::new(&self.gfx, Kind::Bar, w!("MonetPreview"), "Window previews", area) {
                Ok(window) => self.preview = Some(Preview::new(owner, key, app, window)),
                Err(error) => return monet_recovery::log(&format!("could not open a preview: {error}")),
            }
        }
        self.draw_preview();
        if let Some(p) = &self.preview {
            p.window.show(false);
        }
    }

    /// Place above the taskbar button, or `None` when the display is too narrow for the pictures.
    fn preview_area(&self, bar: &Bar, center: f32, windows: usize) -> Option<RECT> {
        let scale = bar.window.scale();
        let px = |v: f32| (v * scale).round() as i32;
        let r = bar.window.area();
        let (w, h) = preview::size(windows);
        let first = bar.area.left + px(4.0);
        let last = bar.area.right - px(w + 4.0);
        let bottom = r.top + px(if self.cx.config.taskbar.floating { 4.0 } else { -4.0 });
        let left = (r.left + px(center - w / 2.0)).min(last).max(first);
        (last >= first).then_some(RECT { left, top: bottom - px(h), right: left + px(w), bottom })
    }

    fn draw_preview(&mut self) {
        let (motion, scheme) = (self.motion(), self.cx.scheme.clone());
        let Some(p) = &self.preview else { return };
        let group = self.cx.groups.iter().find(|g| g.app == p.app() && !g.windows.is_empty()).cloned();
        let bar = self.bars.iter().find(|b| b.window.id() == p.bar);
        let (Some(group), Some(bar)) = (group, bar) else { return self.preview = None };
        // Windows come and go while it is open. It keeps its middle then.
        let old = p.window.area();
        let middle = ((old.left + old.right) / 2 - bar.window.area().left) as f32 / bar.window.scale();
        let Some(area) = self.preview_area(bar, middle, group.windows.len()) else { return self.preview = None };
        let Some(p) = &mut self.preview else { return };
        if area.right - area.left != old.right - old.left {
            p.resize(area);
        }
        p.follow(&group.windows);
        let cx = &mut self.cx;
        let mut alpha = 0.0;
        let result = p.window.draw(&self.gfx, &scheme, motion, |ui| alpha = preview::draw(ui, cx, &group.icon, &group.windows));
        p.place(alpha);
        self.check(result);
    }

    fn update_tooltip(&mut self, bar: usize, tip: Option<(Id, Rect, String)>) {
        let owner = self.bars[bar].window.id();
        let Some((id, at, words)) = tip.filter(|_| self.panel.is_none() && self.preview.is_none()) else {
            self.tooltip.take_if(|t| t.bar == owner);
            return;
        };
        if self.tooltip.as_ref().is_some_and(|t| t.id == id && t.text == words) {
            return;
        }
        let bar = &self.bars[bar];
        let scale = bar.window.scale();
        let mut r = RECT::default();
        // SAFETY: plain query.
        if unsafe { GetWindowRect(bar.window.hwnd(), &mut r) }.is_err() {
            return;
        }
        let w = (self.gfx.measure(&words, text::BODY_SMALL) + 18.0).min(320.0);
        let px = |v: f32| (v * scale).round() as i32;
        let center = r.left + px(at.center().x);
        let left = (center - px(w / 2.0)).clamp(bar.area.left + px(4.0), (bar.area.right - px(w + 4.0)).max(bar.area.left + px(4.0)));
        let bottom = r.top + px(if self.cx.config.taskbar.floating { 4.0 } else { -4.0 });
        let area = RECT { left, top: bottom - px(28.0), right: left + px(w), bottom };
        let known = self.tooltip.take();
        let window = match known {
            Some(mut t) => {
                t.window.set_area(area);
                Ok(t.window)
            }
            None => Window::new(&self.gfx, Kind::Overlay, w!("MonetTooltip"), "", area),
        };
        if let Ok(window) = window {
            self.tooltip = Some(Tooltip { bar: owner, id, text: words, window });
            self.draw_tooltip();
            if let Some(t) = &self.tooltip {
                t.window.show(false);
            }
        }
    }

    fn draw_tooltip(&mut self) {
        let (motion, scheme) = (self.motion(), self.cx.scheme.clone());
        let Some(Tooltip { text: words, window, .. }) = &mut self.tooltip else { return };
        let result = window.draw(&self.gfx, &scheme, motion, |ui| {
            let t = ui.spring_from(id("tip"), 0, 0.0, 1.0, motion::DEFAULT_EFFECTS);
            ui.with_alpha(t, |ui| {
                ui.fill(ui.bounds, shape::S, ui.s.inverse_surface);
                ui.text(ui.bounds.inset_xy(9.0, 0.0), words, text::BODY_SMALL, ui.s.inverse_on_surface, Align::Center);
            });
        });
        self.check(result);
    }

    fn open_settings(&mut self, page: settings::Page) {
        if let Some((window, state)) = &mut self.settings {
            state.page = page;
            window.dirty = true;
            // SAFETY: plain call.
            unsafe {
                if IsIconic(window.hwnd()).as_bool() {
                    let _ = ShowWindow(window.hwnd(), SW_RESTORE);
                }
            }
            window.show(true);
            return;
        }
        let Some(bar) = self.bars.first() else { return };
        let (area, scale) = (bar.area, bar.scale);
        let (w, h) = ((1080.0 * scale) as i32, (760.0 * scale) as i32);
        let (w, h) = (w.min(area.right - area.left), h.min((area.bottom - area.top) * 9 / 10));
        let left = area.left + (area.right - area.left - w) / 2;
        let top = area.top + (area.bottom - area.top - h) * 2 / 5;
        let area = RECT { left, top, right: left + w, bottom: top + h };
        match Window::new(&self.gfx, Kind::App, w!("MonetSettings"), "Monet Settings", area) {
            Ok(mut window) => {
                crate::programs::SETTINGS.dress(&mut window);
                window.set_frame_color(self.cx.scheme.outline_variant.to_rgb(), self.cx.scheme.dark);
                self.settings = Some((window, SettingsState::at(page)));
                self.draw_settings();
                if let Some((window, _)) = &self.settings {
                    window.show(true);
                }
            }
            Err(error) => monet_recovery::log(&format!("could not open settings: {error}")),
        }
    }

    fn draw_settings(&mut self) {
        let since = Instant::now();
        let (motion, scheme) = (self.motion(), self.cx.scheme.clone());
        let Some((window, state)) = &mut self.settings else { return };
        let cx = &mut self.cx;
        let result = window.draw(&self.gfx, &scheme, motion, |ui| {
            settings::draw(ui, cx, state);
            ui.hints();
        });
        self.traced("settings", since);
        self.check(result);
    }

    /// Recovers from a lost graphics device. Returns whether drawing worked.
    fn check(&mut self, result: Result<()>) -> bool {
        let Err(error) = result else { return true };
        if !self.gfx.is_lost() {
            monet_recovery::log(&format!("a frame failed: {error}"));
            return false;
        }
        monet_recovery::log("graphics device lost, creating a new one");
        let Ok(gfx) = Gfx::new(self.software) else { return false };
        self.gfx = gfx;
        // Bitmaps belong to the old device.
        self.cx.icons.clear();
        self.cx.tray_bitmaps.clear();
        self.cx.clip_bitmaps.clear();
        (self.cx.art, self.cx.avatar, self.cx.cover) = (None, None, Default::default());
        (self.cx.wallpapers.preview, self.cx.wallpapers.asked) = (None, None);
        if let Some(paint) = &mut self.cx.wallpapers.paint {
            paint.drop_bitmaps();
        }
        let windows = self
            .bars
            .iter_mut()
            .map(|b| &mut b.window)
            .chain(self.panel.as_mut().map(|p| &mut p.window))
            .chain(self.settings.as_mut().map(|s| &mut s.0))
            .chain(self.cards.iter_mut().map(CardWindow::window_mut))
            .chain([&mut self.main]);
        for window in windows {
            let _ = window.attach(&self.gfx);
        }
        (self.tooltip, self.preview, self.notice, self.banners) = (None, None, None, None);
        self.close_switcher();
        self.cards.iter_mut().for_each(CardWindow::forget_front);
        self.fronts.clear();
        self.update_fronts();
        self.load_in_background();
        self.media_changed();
        false
    }

    // ---- actions ---------------------------------------------------------------------------

    fn run_actions(&mut self, source: isize) {
        while !self.cx.actions.is_empty() {
            for action in std::mem::take(&mut self.cx.actions) {
                self.run_action(source, action);
            }
        }
    }

    fn run_action(&mut self, source: isize, action: Action) {
        // Starting something can take a while and must not hold up the interface.
        let start = |what: &'static str, work: Box<dyn FnOnce() -> Result<()> + Send>| {
            // SAFETY: plain call. The new app may come to the front.
            unsafe {
                let _ = AllowSetForegroundWindow(ASFW_ANY);
            }
            std::thread::spawn(move || {
                if let Err(error) = work() {
                    monet_recovery::log(&format!("could not {what}: {error}"));
                }
            });
        };
        match action {
            Action::Toggle(panel, origin) => self.toggle(source, panel, origin),
            Action::ClosePanel => {
                // An action before this one may have opened something that wants the focus.
                self.close_panel(false);
            }
            Action::Settings(page) => self.open_settings(page),
            Action::SettingsWindow(what) => {
                if let Some((window, _)) = &self.settings {
                    // SAFETY: plain calls on a window of this thread.
                    unsafe {
                        let _ = match what {
                            0 => {
                                self.settings = None;
                                let state = &mut self.cx.wallpapers;
                                (state.preview, state.asked, state.paint) = (None, None, None);
                                self.trim_at = Some(Instant::now() + Duration::from_secs(1));
                                return;
                            }
                            1 if IsZoomed(window.hwnd()).as_bool() => ShowWindow(window.hwnd(), SW_RESTORE),
                            1 => ShowWindow(window.hwnd(), SW_MAXIMIZE),
                            _ => ShowWindow(window.hwnd(), SW_MINIMIZE),
                        };
                    }
                }
            }
            Action::Launch(app) => {
                self.cx.usage.record(&app);
                start("start an app", Box::new(move || apps::launch(&app)));
            }
            Action::LaunchAsAdmin(app) => start("start an app as administrator", Box::new(move || apps::launch_as_admin(&app))),
            Action::Open(target) => start("open an item", Box::new(move || apps::open(&target))),
            Action::ShowInFolder(path) => start("show a file", Box::new(move || apps::show_in_folder(&path))),
            Action::Activate(hwnd) => windows_list::activate(hwnd),
            Action::Minimize(hwnd) => windows_list::minimize(hwnd),
            Action::CloseWindow(hwnd) => windows_list::close(hwnd),
            Action::ClosePreview => self.preview = None,
            Action::Switch(command) => self.switch(command),
            Action::HideBanner(id) => {
                if let Some(b) = &mut self.banners {
                    b.hide(id);
                }
            }
            Action::SwitchTo(hwnd) => {
                self.close_switcher();
                windows_list::activate(hwnd);
            }
            Action::ShelfChanged => {
                self.cx.shelf.save();
                self.redraw_all();
            }
            Action::ShelfPaste => {
                self.background(|send| {
                    let _ = send.send(Loaded::ShelfFiles(transfer::clipboard_files().0));
                });
            }
            Action::DragOut(content) => monet_ui::run_modal(move || transfer::drag(&content)),
            Action::TimersChanged => {
                self.cx.timers.save();
                self.timer_check = Some(Instant::now());
                self.redraw_all();
            }
            Action::PinToTaskbar(app, pin) => {
                set_member(self.cx.config.taskbar.pinned.get_or_insert_default(), app, pin);
                self.cx.regroup();
                self.config_changed();
            }
            Action::Nothing | Action::AskUninstall(..) => {}
            Action::Paste(content, plain) => {
                let to = self.leave_panel();
                transfer::copy_then(content, plain, move || keys::put_into(HWND(to as _), keys::Input::Paste));
            }
            Action::Insert(text) => {
                let to = self.leave_panel();
                keys::put_into(HWND(to as _), keys::Input::Text(text));
            }
            Action::Run(command, admin, keep) => {
                let remember = self.cx.config.run.remember;
                self.background(move |send| match monet_platform::run::start(&command, admin, keep) {
                    Ok(started) => {
                        if started && remember {
                            run_box::remember(&command);
                        }
                    }
                    // Not in the log: a command can have a password in it.
                    Err(_) => drop(send.send(Loaded::NotStarted(command))),
                });
            }
            Action::HideInStart(app, hide) => {
                set_member(&mut self.cx.config.start.hidden, app, hide);
                self.config_changed();
            }
            Action::Uninstall(how, name) => self.background(move |send| {
                let done = match &how {
                    Uninstaller::Command(command) => uninstall::run(command),
                    Uninstaller::Package(family) => uninstall::remove_package(family),
                };
                if let Err(error) = &done {
                    monet_recovery::log(&format!("uninstall {name}: {error}"));
                }
                // A program with a window of its own says itself how it went.
                if done.is_err() || matches!(how, Uninstaller::Package(_)) {
                    let _ = send.send(Loaded::Uninstalled(name, done.is_ok()));
                }
            }),
            Action::PinToStart(app, pin) => {
                set_member(self.cx.config.start.pinned.get_or_insert_default(), app, pin);
                self.config_changed();
            }
            Action::Tray(icon, click, cell) => self.tray_click(source, icon, click, cell),
            Action::Power(action) => start("change the power state", Box::new(move || session::perform(action))),
            Action::Copy(text) => clipboard::set_text(&text),
            Action::ConfigChanged => self.config_changed(),
            Action::ShowDesktop => start("show the desktop", Box::new(|| apps::open("shell:::{3080F90D-D7AD-11D9-BD98-0000947B0257}"))),
            Action::Program(program) => {
                // A panel that is still closing would be in a picture of the screen.
                let wait = if self.panel.is_some() || program.id == crate::programs::SNIP.id { 350 } else { 0 };
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(wait));
                    program.start();
                });
            }
            Action::Files => {
                // SAFETY: plain call. The new window may come to the front.
                let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
                crate::files::open_window(Path::new(""));
            }
            Action::PickForWallpaper(pick) => self.pick_for_wallpaper(pick),
            Action::PreviewWallpaper(key) => self.background(move |send| {
                let all = rect(0.0, 0.0, PREVIEW.0, PREVIEW.1);
                let pictures = live::load(&Wanted {
                    still: &key.still,
                    fit: key.fit,
                    clock: &key.clock,
                    seed: None,
                    display: all,
                    all,
                    part: all,
                    back: true,
                    depth: true,
                });
                let _ = send.send(Loaded::WallpaperPreview(key, pictures));
            }),
            Action::PaintMask(picture, anew) => {
                let clock = self.cx.config.wallpaper.clock.clone();
                self.background(move |send| {
                    let _ = send.send(Loaded::Paint(paint::start(picture, &clock, anew)));
                });
            }
            Action::KeepMask => {
                if let Some(paint) = self.cx.wallpapers.paint.take() {
                    let start = paint.finish();
                    self.background(move |send| {
                        let _ = send.send(Loaded::MaskKept(start.save()));
                    });
                }
                self.redraw_all();
            }
            Action::PickIcons => self.background(|send| {
                if let Some(path) = monet_platform::dialog::open_folder("Folder with an icon pack") {
                    let _ = send.send(Loaded::IconFolder(path));
                }
            }),
            Action::PickIcon(app) => self.background(move |send| {
                if let Some(path) = monet_platform::dialog::open_file("Picture for this icon", "*.png;*.ico;*.webp;*.jpg;*.jpeg;*.bmp") {
                    let _ = send.send(Loaded::OwnIcon(app, path));
                }
            }),
            Action::ForgetIcon(app) => {
                self.cx.config.appearance.own_icons.remove(&app);
                self.config_changed();
            }
            Action::PickLyrics => self.background(|send| {
                if let Some(path) = monet_platform::dialog::open_folder("Folder with lyrics") {
                    let _ = send.send(Loaded::LyricsFolder(path));
                }
            }),
            Action::ArrangeCards(on) => self.set_arranging(on),
            Action::AddCard(kind) => self.add_card(kind),
            Action::RemoveCard(id) => self.remove_card(id),
            Action::ImportTimetable => self.import_timetable(),
            Action::Restart => {
                self.restart.set(true);
                self.quit = true;
            }
            Action::Quit => self.quit = true,
        }
    }

    /// Commands from `monet --start` and from the Windows key.
    fn command(&mut self, code: usize) {
        let (panel, place) = match code {
            1 => (Panel::Start, Widget::Start),
            2 => return self.open_settings(settings::Page::Appearance),
            18 => return self.open_settings(settings::Page::Desktop),
            19 => return self.open_settings(settings::Page::Wallpaper),
            3 => (Panel::Volume, Widget::Volume),
            4 => (Panel::NowPlaying, Widget::NowPlaying),
            5 => (Panel::Calendar, Widget::Clock),
            6 => return self.quit = true,
            7 if self.tray.is_some() => (Panel::Tray, Widget::Tray),
            8 => (Panel::Weather, Widget::Weather),
            9 => (Panel::Prayer, Widget::Prayer),
            11 => (Panel::Quick, Widget::QuickSettings),
            12 => (Panel::Timers, Widget::Timer),
            13 if self.cx.clipboard.is_some() => (Panel::Clipboard, Widget::Clipboard),
            // These have no widget.
            20 => (Panel::Emoji, Widget::Clipboard),
            21 => (Panel::Run, Widget::Clipboard),
            14 => (Panel::Shelf, Widget::Shelf),
            15 if self.cx.limits.is_some() => (Panel::Usage, Widget::Usage),
            16 => return self.open_switcher(false, true),
            17 if self.cx.notifications.is_some() => (Panel::Notifications, Widget::Notifications),
            keys::NEXT..=keys::CANCEL => return self.switch(code),
            crate::USAGE_CHANGED => {
                if let Some(limits) = &self.cx.limits {
                    limits.refresh();
                }
                return;
            }
            10 if self.cx.brightness.is_some() => (Panel::Brightness, Widget::Brightness),
            _ => return,
        };
        // Without its widget on the bar, a panel grows out of the corner.
        let mut origin = self.cx.places.get(&place).copied().unwrap_or(rect(8.0, 6.0, 44.0, 44.0));
        if matches!(panel, Panel::Emoji | Panel::Run) || matches!(panel, Panel::Clipboard) && !self.cx.places.contains_key(&place) {
            // Out of the middle of the taskbar.
            let middle = self.bars.first().map_or(400.0, |b| (b.area.right - b.area.left) as f32 / b.scale / 2.0);
            origin = rect(middle - 22.0, 6.0, 44.0, 44.0);
        }
        self.toggle(0, panel, origin);
    }

    fn system_event(&mut self, msg: u32, wparam: usize, lparam: isize) {
        match msg {
            WM_WAKE => {
                // Any program can post this message, so the number is not to be trusted.
                let Some(pending) = PENDING.get(wparam) else { return };
                pending.store(false, std::sync::atomic::Ordering::Release);
                const APPS: usize = Topic::Apps as usize;
                const AUDIO: usize = Topic::Audio as usize;
                const MEDIA: usize = Topic::Media as usize;
                const FILES: usize = Topic::Files as usize;
                const ICONS: usize = Topic::Icons as usize;
                const TRAY: usize = Topic::Tray as usize;
                const WEATHER: usize = Topic::Weather as usize;
                const BRIGHTNESS: usize = Topic::Brightness as usize;
                const NETWORK: usize = Topic::Network as usize;
                const BLUETOOTH: usize = Topic::Bluetooth as usize;
                const CLIPBOARD: usize = Topic::Clipboard as usize;
                const USAGE: usize = Topic::Usage as usize;
                const NOTIFICATIONS: usize = Topic::Notifications as usize;
                const WALLPAPER: usize = Topic::Wallpaper as usize;
                const GROUND: usize = Topic::Ground as usize;
                const DESK: usize = Topic::Desk as usize;
                match wparam {
                    WALLPAPER => self.wallpaper_changed(),
                    GROUND => self.ground_changed(),
                    DESK => {
                        if self.icons.has_ended() {
                            self.update_icons();
                        }
                    }
                    APPS => self.receive_loaded(),
                    AUDIO => {
                        self.cx.sound = self.cx.audio.state();
                        self.redraw_all();
                    }
                    MEDIA => self.media_changed(),
                    FILES => {
                        if let Some(p) = &mut self.panel {
                            p.window.dirty = true;
                        }
                    }
                    ICONS => {
                        self.cx.icons.receive(&self.gfx);
                        self.redraw_all();
                    }
                    TRAY => self.tray_changed(),
                    WEATHER => self.weather_changed(),
                    BRIGHTNESS | NETWORK | BLUETOOTH => self.redraw_all(),
                    USAGE => self.check_usage(),
                    NOTIFICATIONS => self.notified(),
                    CLIPBOARD => {
                        let entries = self.cx.clipboard.as_ref().map(|c| c.entries()).unwrap_or_default();
                        self.cx.clip_bitmaps.retain(|id, _| entries.iter().any(|e| e.id == *id));
                        self.redraw_all();
                    }
                    _ => {
                        let old = std::mem::replace(&mut self.cx.windows, self.tracker.snapshot());
                        if let Some(guard) = &self.guard {
                            guard.keep_hidden();
                        }
                        self.cx.regroup();
                        self.update_visibility();
                        if let Some(p) = &mut self.preview {
                            p.window.dirty = true;
                        }
                        if let Some(s) = &mut self.switcher {
                            s.window.dirty = true;
                        }
                        // Elsewhere titles show in tooltips only, and some programs animate theirs.
                        if !same_buttons(&old, &self.cx.windows) {
                            for bar in &mut self.bars {
                                bar.window.dirty = true;
                            }
                        }
                    }
                }
            }
            WM_HOTKEY if wparam as i32 == HOTKEY_START => self.command(1),
            WM_DISPLAYCHANGE => {
                self.rebuild_at = Some(Instant::now() + Duration::from_millis(400));
                if self.cx.config.wallpaper.enabled {
                    self.cx.wallpapers.next = Some(Instant::now() + Duration::from_secs(2));
                }
                (self.displays_at, self.displays_again) = (Some(Instant::now() + DISPLAY_WAKE), true);
            }
            // The clock jumped, or the computer slept: timers that count minutes are wrong now.
            WM_TIMECHANGE => {
                (self.rules_at, self.facts_at) = (None, None);
                self.time_jumped();
            }
            WM_POWERBROADCAST if wparam as u32 == PBT_APMPOWERSTATUSCHANGE => (self.rules_at, self.facts_at) = (None, None),
            WM_POWERBROADCAST if wparam as u32 == PBT_APMRESUMEAUTOMATIC => {
                (self.rules_at, self.facts_at) = (None, None);
                self.time_jumped();
                if let Some(weather) = &self.cx.weather {
                    weather.refresh();
                }
            }
            // The only power setting that is registered: a display went to sleep or woke up.
            WM_POWERBROADCAST if wparam as u32 == PBT_POWERSETTINGCHANGE => {
                (self.displays_at, self.displays_again) = (Some(Instant::now() + DISPLAY_WAKE), true);
            }
            WM_SETTINGCHANGE => {
                // Colours, wallpaper and the light or dark setting all arrive here.
                if wparam as u32 == SPI_SETDESKWALLPAPER.0 || wparam == 0 {
                    self.wallpaper_changed();
                }
                // A taskbar takes more or less room.
                if wparam as u32 == SPI_SETWORKAREA.0 {
                    if self.hides() {
                        self.place_bars();
                    }
                    self.update_cards();
                }
                self.retheme();
            }
            WM_ENDSESSION if wparam != 0 => {
                self.release_taskbar();
                self.quit = true;
            }
            _ if msg == self.msg_command && (keys::NEXT..=keys::CANCEL).contains(&wparam) && keys::is_stale(lparam) => keys::answered(),
            _ if msg == self.msg_command => self.command(wparam),
            _ if msg == self.msg_quit => self.quit = true,
            _ if msg == self.msg_taskbar_created => {
                // Explorer restarted: it forgot the reservations and shows its taskbar again.
                if let Some(tray) = &self.tray {
                    tray.explorer_started();
                }
                self.rebuild_at = Some(Instant::now() + Duration::from_millis(400));
            }
            _ => {
                let _ = lparam;
            }
        }
    }
}

impl App for Shell {
    fn event(&mut self, window: isize, event: Event) {
        if window == self.main.id() {
            if let Event::System { msg, wparam, lparam } = event {
                self.system_event(msg, wparam, lparam);
            }
            return self.run_actions(0);
        }
        if self.edge_event(window, &event) {
            return;
        }
        if let Some(i) = self.bars.iter().position(|b| b.window.id() == window) {
            match event {
                Event::System { msg: WM_BAR, wparam: 1, .. } => {
                    // ABN_POSCHANGED: another bar moved, so this one may have to as well.
                    let (height, hides) = (self.bar_height(), self.hides());
                    place_bar(&mut self.bars[i], height, self.tray.as_ref(), hides);
                }
                Event::System { .. } | Event::Close => {}
                Event::Drag(at) => {
                    self.cx.shelf_over = at.is_some();
                    let due = Instant::now() + Duration::from_millis(500);
                    self.shelf_opens = at.map(|_| self.shelf_opens.unwrap_or((due, window)));
                    self.redraw_all();
                }
                Event::Drop(files, _) => self.put_on_shelf(files, None),
                Event::Resized if self.bars[i].window.scale() != self.bars[i].scale => {
                    self.rebuild_at = Some(Instant::now() + Duration::from_millis(200));
                }
                event => {
                    let pressed = matches!(event, Event::PointerDown(..) | Event::PointerUp(..));
                    self.bars[i].window.input(event);
                    if pressed {
                        self.preview = None;
                        self.unwanted_preview = self.bars[i].window.mem.hot();
                    }
                    if self.bars[i].window.mem.has_action() {
                        self.draw_bar(i);
                    }
                }
            }
        } else if self.panel.as_ref().is_some_and(|p| p.window.id() == window) {
            match event {
                Event::Activated(false) => self.close_panel(false),
                Event::PointerDown(_, at) => {
                    let p = self.panel.as_mut().unwrap();
                    if !p.area.contains(at) {
                        return self.close_panel(true);
                    }
                    p.window.input(event);
                }
                Event::System { .. } | Event::Close => {}
                Event::Drag(at) => {
                    let p = self.panel.as_mut().unwrap();
                    p.shelf.over = at;
                    p.window.dirty = true;
                }
                Event::Drop(files, at) => {
                    let to = self.panel.as_ref().map(|p| p.shelf.index_at(at));
                    self.put_on_shelf(files, to);
                }
                event => {
                    let p = self.panel.as_mut().unwrap();
                    p.window.input(event);
                    if p.window.mem.has_action() {
                        self.draw_panel();
                    }
                }
            }
        } else if self.preview.as_ref().is_some_and(|p| p.window.id() == window) {
            if !matches!(event, Event::System { .. } | Event::Close) {
                let p = self.preview.as_mut().unwrap();
                p.window.input(event);
                if p.window.mem.has_action() {
                    self.draw_preview();
                }
            }
        } else if self.banners.as_ref().is_some_and(|b| b.window.id() == window) {
            if !matches!(event, Event::System { .. } | Event::Close) {
                let b = self.banners.as_mut().unwrap();
                b.window.input(event);
                if b.window.mem.has_action() {
                    self.draw_banners();
                }
            }
        } else if self.switcher.as_ref().is_some_and(|s| s.window.id() == window) {
            match event {
                Event::Activated(false) => self.close_switcher(),
                Event::System { .. } | Event::Close => {}
                event => {
                    let s = self.switcher.as_mut().unwrap();
                    s.window.input(event);
                    if s.window.mem.has_action() {
                        self.draw_switcher();
                    }
                }
            }
        } else if let Some(i) = self.cards.iter().position(|c| c.id() == window) {
            self.card_event(i, event);
        } else if self.settings.as_ref().is_some_and(|s| s.0.id() == window) {
            match event {
                Event::Close => self.cx.act(Action::SettingsWindow(0)),
                Event::System { .. } => {}
                event => {
                    let (w, _) = self.settings.as_mut().unwrap();
                    w.input(event);
                    if w.mem.has_action() {
                        self.draw_settings();
                    }
                }
            }
        }
        self.run_actions(window);
    }

    fn frame(&mut self) -> Next {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        self.step_theme(dt);
        self.step_cards(dt);

        if self.equaliser_at.is_some_and(|t| t <= now) {
            self.equaliser_at = None;
            let on = self.cx.config.equaliser.on;
            let write = crate::equaliser::write(crate::equaliser::curves(&self.cx.config.equaliser));
            self.background(move |send| {
                if let Err(error) = write()
                    && on
                {
                    let _ = send.send(Loaded::NoEqualiser(error.to_string()));
                }
            });
        }
        if self.rebuild_at.is_some_and(|t| t <= now) {
            self.rebuild_at = None;
            self.panel = None;
            // The windows that would say that a drag is over are gone.
            (self.shelf_opens, self.cx.shelf_over) = (None, false);
            // They come back with the next notification, at the right place.
            self.banners = None;
            self.cx.open = None;
            if let Err(error) = self.build_bars() {
                monet_recovery::log(&format!("could not create the taskbar, trying again: {error}"));
                self.bars.clear();
                self.rebuild_at = Some(now + Duration::from_secs(2));
                self.check(Err(error));
            }
            // Gives the Windows taskbar back while Monet has none, and hides it again afterwards.
            self.apply_system(false);
            if let Some(guard) = &self.guard {
                guard.reapply();
            }
            // At the broadcast Explorer may not have been ready yet.
            if let Some(tray) = &self.tray {
                tray.explorer_started();
            }
            self.update_visibility();
            // It ended with the desktop of Explorer, maybe several times.
            self.live.retry();
            self.update_live();
            self.icons.retry();
            self.update_icons();
        }
        if self.next_stats.is_some_and(|t| t <= now) {
            let config = &self.cx.config;
            let in_text = config.taskbar.shows(Widget::Text) && custom::needs_stats(&config.text.content);
            let shown = in_text || config.uses(Widget::System);
            let graph = config.desktop.has(CardKind::System);
            self.next_stats = shown.then(|| now + Duration::from_secs(2));
            if shown {
                let old = std::mem::replace(&mut self.cx.stats, self.sampler.sample());
                if graph {
                    let history = &mut self.cx.history;
                    if history.len() == HISTORY {
                        history.pop_front();
                    }
                    history.push_back((self.cx.stats.cpu, self.cx.stats.memory));
                    let shows =
                        |c: &&mut CardWindow| self.cx.config.desktop.cards.iter().any(|w| w.id == c.card() && w.kind == CardKind::System);
                    self.cards.iter_mut().filter(shows).for_each(|c| c.window_mut().dirty = true);
                } else {
                    self.cx.history.clear();
                }
                let coarse = |s: &monet_platform::stats::Stats| ((s.cpu * 50.0).round() as i32, (s.memory * 50.0).round() as i32);
                if coarse(&old) != coarse(&self.cx.stats) {
                    for bar in &mut self.bars {
                        bar.window.dirty = true;
                    }
                }
            }
        }
        if self.displays_at.is_some_and(|t| t <= now) {
            // Once more later, for monitors that are slow to wake up.
            self.displays_at = std::mem::take(&mut self.displays_again).then(|| now + 4 * DISPLAY_WAKE);
            if let Some(brightness) = &self.cx.brightness {
                brightness.refresh();
            }
        }
        if self.prayer_check.is_some_and(|t| t <= now) {
            self.check_prayer(now);
        }
        if let Some((_, bar)) = self.shelf_opens.take_if(|s| s.0 <= now)
            && self.cx.open != Some("shelf")
            && let Some(place) = self.cx.places.get(&Widget::Shelf).copied()
        {
            self.toggle(bar, Panel::Shelf, place);
        }
        if self.cx.wallpapers.next.is_some_and(|t| t <= now) {
            self.look_at_wallpaper();
        }
        if self.timer_check.is_some_and(|t| t <= now) {
            self.check_timers();
        }
        if self.trim_at.is_some_and(|t| t <= now) {
            self.trim_at = None;
            self.gfx.trim();
        }

        self.slide_bars(now, dt);
        let due = |w: &Window| w.dirty || w.mem.wake.is_some_and(|t| t <= now);
        for i in 0..self.bars.len() {
            if self.bars.get(i).is_some_and(|b| b.window.is_visible() && due(&b.window)) {
                self.draw_bar(i);
                let source = self.bars.get(i).map_or(0, |b| b.window.id());
                self.run_actions(source);
            }
        }
        if self.panel.as_ref().is_some_and(|p| due(&p.window)) {
            self.draw_panel();
            let source = self.panel.as_ref().map_or(0, |p| p.window.id());
            self.run_actions(source);
            if self.panel.as_ref().is_some_and(|p| p.gone) {
                self.panel = None;
                self.trim_at = Some(now + Duration::from_secs(3));
            }
        }
        for i in 0..self.cards.len() {
            if self.cards.get(i).is_some_and(|c| due(c.window())) {
                self.draw_card(i);
                let source = self.cards.get(i).map_or(0, CardWindow::id);
                self.run_actions(source);
            }
        }
        self.follow_rules(now);
        self.automate(now);
        if self.tasks_at.take_if(|t| *t <= now).is_some() {
            self.config_changed();
        }
        if self.card_check.is_some_and(|t| t <= now) {
            self.ground_changed();
        }
        // The microphone is listened to only while its page shows the level. Checked on every frame, because a rebuild
        // drops the panel without closing it.
        let wanted = self.panel.as_ref().is_some_and(|p| matches!(p.panel, Panel::Quick) && !p.closing && p.quick.view == View::Microphone);
        if wanted != self.listening {
            self.listening = wanted;
            self.cx.audio.listen(wanted);
        }
        if self.settings.as_ref().is_some_and(|s| s.0.is_visible() && due(&s.0)) {
            self.draw_settings();
            self.run_actions(0);
        }
        if let Some(p) = &mut self.preview {
            let on_button = self.bars.iter().any(|b| b.window.id() == p.bar && b.window.mem.hot() == p.key);
            if p.expired(on_button, now) {
                self.preview = None;
            }
        }
        let mut banners_until = None;
        if let (Some(b), Some(service)) = (&mut self.banners, &self.cx.notifications) {
            banners_until = b.next(&service.state(), now);
            if banners_until.is_none() {
                self.banners = None;
                self.trim_at = Some(now + Duration::from_secs(3));
            }
        }
        if self.banners.as_ref().is_some_and(|b| due(&b.window) || !b.window.is_visible()) {
            self.draw_banners();
            self.run_actions(0);
        }
        if let Some(s) = &mut self.switcher {
            if s.shows_at.take_if(|t| *t <= now).is_some() {
                s.window.dirty = true;
            }
            // The release of Alt went somewhere else, for example to the lock screen.
            if s.stays || keys::is_alt_down() {
                self.alt_missing = None;
            } else if now - *self.alt_missing.get_or_insert(now) > ALT_CHECK {
                self.close_switcher();
            }
        }
        if self.switcher.as_ref().is_some_and(|s| s.shows_at.is_none() && (due(&s.window) || !s.window.is_visible())) {
            self.draw_switcher();
            self.run_actions(0);
        }
        if self.preview.as_ref().is_some_and(|p| due(&p.window)) {
            self.draw_preview();
            self.run_actions(0);
        }
        if self.tooltip.as_ref().is_some_and(|t| due(&t.window)) {
            self.draw_tooltip();
        }
        if self.notice.as_ref().is_some_and(|n| due(&n.window)) {
            self.draw_notice();
        }

        if self.quit {
            self.finish();
            return Next::Quit;
        }
        let shown = || {
            self.bars
                .iter()
                .map(|b| &b.window)
                .chain(self.panel.as_ref().map(|p| &p.window))
                .chain(self.settings.as_ref().map(|s| &s.0))
                .chain(self.tooltip.as_ref().map(|t| &t.window))
                .chain(self.preview.as_ref().map(|p| &p.window))
                .chain(self.switcher.as_ref().map(|s| &s.window))
                .chain(self.banners.as_ref().map(|b| &b.window))
                .chain(self.notice.as_ref().map(|n| &n.window))
                .chain(self.cards.iter().map(CardWindow::window))
                .filter(|w| w.is_visible())
        };
        if !self.blend.is_settled()
            || self.bars.iter().any(|b| b.slide.is_moving())
            || shown().any(|w| w.dirty)
            || self.cards.iter().any(CardWindow::is_moving)
        {
            return Next::Animate;
        }
        let leaves = self.preview.as_ref().and_then(|p| p.leaves);
        let switcher =
            self.switcher.as_ref().filter(|s| !s.stays || s.shows_at.is_some()).map(|s| s.shows_at.unwrap_or(Instant::now() + ALT_CHECK));
        let timers = [
            banners_until,
            switcher,
            self.shelf_opens.map(|s| s.0),
            leaves,
            self.next_stats,
            self.trim_at,
            self.rebuild_at,
            self.equaliser_at,
            self.prayer_check,
            self.cx.wallpapers.next,
            self.timer_check,
            self.displays_at,
            self.card_check,
            self.tasks_at,
            self.rules_at,
            self.facts_at,
        ];
        let slides = self.bars.iter().filter_map(|b| b.slide.at);
        Next::Wait(shown().filter_map(|w| w.mem.wake).chain(timers.into_iter().flatten()).chain(slides).min())
    }
}

impl Shell {
    fn finish(&mut self) {
        if let Some(trace) = &self.trace {
            trace.report();
        }
        (self.keys, self.switcher, self.banners) = (None, None, None);
        self.live.stop();
        self.stop_icons();
        self.release_taskbar();
        monet_recovery::icons::restore_within(Duration::from_secs(3));
        if self.tasks_at.take().is_some() && !self.cx.safe_mode {
            self.cx.config.save();
        }
        (self.panel, self.settings, self.tooltip, self.preview, self.notice) = (None, None, None, None, None);
        self.cards.clear();
        self.bars.clear();
        if let Some(crash) = self.crash.take() {
            crash.clean_exit();
        }
    }
}

/// Everything that the views read, with the services behind it.
fn make_cx(hwnd: isize, windows: Arc<WindowList>, config: &Config, scheme: &Scheme, safe_mode: bool) -> Cx {
    let audio = AudioService::start(waker(hwnd, Topic::Audio));
    let media = NowPlayingService::start(waker(hwnd, Topic::Media));
    Cx {
        sound: audio.state(),
        track: media.current(),
        windows,
        audio,
        media,
        files: FileSearch::start(waker(hwnd, Topic::Files)),
        icons: Icons::new(IconLoader::start(waker(hwnd, Topic::Icons))),
        settings_items: WINDOWS_SETTINGS
            .iter()
            .map(|s| Item { id: s.uri.into(), name: s.name.into(), keywords: s.keywords.into() })
            .collect(),
        matcher: Matcher::new(),
        usage: Usage::load(),
        user: session::current_user(),
        avatar: None,
        power: vec![],
        stats: Default::default(),
        history: VecDeque::with_capacity(HISTORY),
        arranging: false,
        displays: vec![],
        timers: Timers::load(),
        weather: None,
        brightness: None,
        network: None,
        bluetooth: None,
        timetable: None,
        zone: Default::default(),
        tray: vec![],
        tray_bitmaps: HashMap::new(),
        clip_bitmaps: HashMap::new(),
        clipboard: None,
        limits: None,
        notifications: None,
        seen_notifications: None,
        shelf: Shelf::load(),
        shelf_over: false,
        tray_places: vec![],
        apps: Default::default(),
        apps_loaded: false,
        items: vec![],
        groups: vec![],
        art: None,
        open: None,
        actions: vec![],
        tips: vec![],
        places: HashMap::new(),
        left_out: HashMap::new(),
        lyrics: Default::default(),
        lyrics_open: true,
        equaliser: Default::default(),
        cover: Default::default(),
        profiles: crate::profiles::Profiles::load(),
        now: Default::default(),
        drag: None,
        safe_mode,
        scheme: scheme.clone(),
        config: config.clone(),
        wallpapers: Wallpapers::default(),
    }
}

fn same_buttons(a: &WindowList, b: &WindowList) -> bool {
    a.foreground == b.foreground
        && a.windows.len() == b.windows.len()
        && a.windows
            .iter()
            .zip(&b.windows)
            .all(|(a, b)| (a.hwnd, &a.app_id, a.minimized, a.attention) == (b.hwnd, &b.app_id, b.minimized, b.attention))
}

fn set_member(list: &mut Vec<String>, entry: String, present: bool) {
    list.retain(|e| *e != entry);
    if present {
        list.push(entry);
    }
}

fn panel_title(panel: &Panel) -> &'static str {
    match panel {
        Panel::Start => "Start",
        Panel::NowPlaying => "Now playing",
        Panel::Volume => "Sound",
        Panel::Calendar => "Calendar",
        Panel::Tray => "Tray icons",
        Panel::Weather => "Weather",
        Panel::Prayer => "Prayer times",
        Panel::Brightness => "Brightness",
        Panel::Quick => "Quick settings",
        Panel::Timers => "Timers",
        Panel::Clipboard => "Clipboard",
        Panel::Emoji => "Emoji and symbols",
        Panel::Run => "Run",
        Panel::Shelf => "File shelf",
        Panel::Usage => "Claude and Codex usage",
        Panel::Notifications => "Notifications",
        Panel::Menu(_) => "Menu",
    }
}

fn panel_size(panel: &Panel, cx: &Cx, state: (&PrayerState, &QuickState, &TimerState, &RunState)) -> (f32, f32) {
    match panel {
        Panel::Start => start::size(cx),
        Panel::NowPlaying => panels::now_playing_size(cx),
        Panel::Volume => panels::volume_size(cx),
        Panel::Calendar => panels::CALENDAR_SIZE,
        Panel::Tray => panels::tray_size(cx),
        Panel::Weather => weather::panel_size(cx),
        Panel::Prayer => prayer::panel_size(cx, state.0),
        Panel::Brightness => display::panel_size(cx),
        Panel::Quick => quick::panel_size(cx, state.1),
        Panel::Timers => timers::panel_size(cx, state.2),
        Panel::Clipboard => clip::panel_size(cx),
        Panel::Emoji => emoji::panel_size(cx),
        Panel::Run => run_box::panel_size(state.3),
        Panel::Shelf => shelf::panel_size(cx),
        Panel::Usage => usage::panel_size(cx),
        Panel::Notifications => notify::panel_size(cx),
        Panel::Menu(menu) => panels::menu_size(menu),
    }
}

/// Physical screen pixels of a rectangle in a window.
fn to_screen(window: &Window, r: Rect) -> RECT {
    let (area, scale) = (window.area(), window.scale());
    let px = |v: f32| (v * scale).round() as i32;
    RECT { left: area.left + px(r.x), top: area.top + px(r.y), right: area.left + px(r.right()), bottom: area.top + px(r.bottom()) }
}

pub fn double_click_time() -> u64 {
    // SAFETY: plain query.
    u64::from(unsafe { GetDoubleClickTime() })
}

fn place_bar(bar: &mut Bar, height: f32, tray: Option<&TrayHost>, hides: bool) {
    let px = (height * bar.scale).round() as i32;
    let area = if hides {
        bar.reservation = None;
        // Above a taskbar of Windows that is still there.
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // SAFETY: a query with a sized structure.
        let known = unsafe { GetMonitorInfoW(HMONITOR(bar.monitor as _), &mut info) }.as_bool();
        let bottom = if known { info.rcWork.bottom } else { bar.area.bottom };
        windows_list::set_strip(px + bar.area.bottom - bottom);
        RECT { top: bottom - px, bottom, ..bar.area }
    } else {
        windows_list::set_strip(0);
        let (monitor, hwnd) = (bar.area, bar.window.hwnd());
        let reservation = bar.reservation.get_or_insert_with(|| AppBar::new(hwnd, WM_BAR));
        let reserve = || reservation.reserve(monitor, px);
        tray.map_or_else(reserve, |t| t.step_aside(reserve))
    };
    if area != bar.window.area() {
        bar.window.set_area(area);
    }
}

pub fn spec(config: &Config, wallpaper: Option<u32>) -> SchemeSpec {
    let a = &config.appearance;
    SchemeSpec {
        seed: wallpaper.unwrap_or_else(|| a.seed()),
        variant: a.variant,
        dark: match a.mode {
            Mode::Auto => image::system_uses_dark(),
            Mode::Light => false,
            Mode::Dark => true,
        },
        contrast: a.contrast,
        oled: a.oled_black,
    }
}

/// Seed colour of premultiplied BGRA pixels. Looks at no more than about 12 000 of them.
pub fn seed_of(bgra: &[u8]) -> u32 {
    let pixels = bgra.as_chunks::<4>().0;
    let step = (pixels.len() / 12_000).max(1);
    seed_from_pixels(pixels.iter().step_by(step).map(|p| u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0])))
}

/// Handle, area and scale of each display.
fn monitors() -> Vec<(isize, RECT, f32)> {
    extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the enumeration.
        unsafe {
            let list = &mut *(list.0 as *mut Vec<(isize, RECT, f32)>);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                let (mut x, mut y) = (96, 96);
                let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
                list.push((monitor.0 as isize, info.rcMonitor, x as f32 / 96.0));
            }
        }
        BOOL(1)
    }
    let mut list: Vec<(isize, RECT, f32)> = Vec::new();
    // SAFETY: see `add`.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize));
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use monet_media::audio::{AudioState, Device};

    /// Draws panels and pages without a window, to look at them. `MONET_SHOTS` is the folder for the pictures, and
    /// `MONET_HOME` should be one for tests.
    #[test]
    #[ignore = "draws pictures to look at"]
    fn pictures() {
        let folder = PathBuf::from(std::env::var("MONET_SHOTS").unwrap());
        // SAFETY: once on this thread.
        unsafe { windows::Win32::System::Ole::OleInitialize(None).unwrap() };
        let gfx = Gfx::new(false).unwrap();
        let mut config = Config::load();
        for dark in [false, true] {
            config.appearance.mode = if dark { Mode::Dark } else { Mode::Light };
            config.lyrics.asked = !dark;
            config.taskbar.auto_hide.when = Hide::Always;
            let scheme = Scheme::new(spec(&config, None));
            let mut cx = make_cx(0, Default::default(), &config, &scheme, false);
            cx.apps = Arc::new(apps::installed());
            cx.apps_loaded = true;
            cx.config.start.pinned = Some(cx.apps.iter().take(9).map(|a| a.id.clone()).collect());
            let track = NowPlaying {
                title: "Evening on the Seine".into(),
                artist: "Claude & the Lilies".into(),
                album: "Impressions".into(),
                status: monet_media::now_playing::Status::Playing,
                duration: Some(Duration::from_secs(200)),
                position: Duration::from_secs(14),
                position_at: Instant::now(),
                can_next: true,
                can_prev: true,
                can_toggle: true,
                can_seek: true,
                app_id: String::new(),
                shuffle: Some(false),
                repeat: None,
                rate: 1.0,
                art: None,
            };
            cx.track = Some(Arc::new(track));
            let shot = |name: &str, (w, h): (f32, f32), cx: &mut Cx, draw: &mut dyn FnMut(&mut Ui, &mut Cx, Rect)| {
                // Twice, because icons and heights are known only after the first time.
                for last in [false, true] {
                    let picture = gfx.render(w as u32, h as u32, &scheme, |ui| {
                        ui.fill(ui.bounds, 0.0, ui.s.surface_container);
                        draw(ui, cx, ui.bounds);
                    });
                    if last {
                        let (width, height) = (w as u32, h as u32);
                        let picture = Image { width, height, bgra: picture.unwrap().into_bgra() };
                        let file = folder.join(format!("{name}-{}.png", if dark { "dark" } else { "light" }));
                        std::fs::write(file, image::encode_png(&picture).unwrap()).unwrap();
                    } else {
                        std::thread::sleep(Duration::from_millis(700));
                        cx.icons.receive(&gfx);
                    }
                }
            };
            shot("player", panels::now_playing_size(&cx), &mut cx, &mut panels::now_playing);
            let line = |s: u64, t: &str| (Duration::from_secs(s), t.to_owned());
            let lines = vec![
                line(2, "The river takes the light"),
                line(9, "And gives it back in pieces"),
                line(16, "Slow blue, slow gold"),
                line(23, "Somebody paints what is left of the day"),
                line(30, ""),
            ];
            cx.lyrics.1 = Some(Arc::new(crate::lyrics::Lyrics { lines, is_timed: true, words: vec![] }));
            shot("lyrics", panels::now_playing_size(&cx), &mut cx, &mut panels::now_playing);
            let device = Device { id: "{0}.{1}".into(), name: "Speakers".into(), is_default: true };
            cx.sound = Arc::new(AudioState { volume: 0.4, outputs: vec![device.clone()], device: Some(device), ..Default::default() });
            shot("volume", panels::volume_size(&cx), &mut cx, &mut panels::volume);
            cx.equaliser.open = true;
            shot("equaliser-none", (384.0, 460.0), &mut cx, &mut panels::volume);
            cx.config.equaliser.on = true;
            cx.config.equaliser.devices.entry("{0}.{1}".into()).or_default().bands[0].gain = 6.0;
            cx.config.equaliser.devices.entry("{0}.{1}".into()).or_default().bands[3].gain = -4.0;
            // SAFETY: this test runs alone.
            unsafe { std::env::set_var("MONET_EQUALISER", &folder) };
            cx.equaliser = crate::equaliser::EqualiserState::for_picture();
            shot("equaliser", panels::volume_size(&cx), &mut cx, &mut panels::volume);
            // SAFETY: this test runs alone.
            unsafe { std::env::remove_var("MONET_EQUALISER") };
            cx.equaliser = Default::default();
            for height in [44.0, 56.0] {
                cx.config.taskbar.height = height;
                shot(&format!("bar{height}"), (1500.0, height), &mut cx, &mut |ui, cx, _| bar::draw(ui, cx, 0));
            }
            let mut signs = EmojiState::default();
            shot("emoji", emoji::panel_size(&cx), &mut cx, &mut |ui, cx, r| emoji::panel(ui, cx, &mut signs, r));
            let mut run = RunState::default();
            shot("run", (500.0, 460.0), &mut cx, &mut |ui, cx, r| run_box::panel(ui, cx, &mut run, r));
            let mut st = StartState::default();
            shot("start", start::size(&cx), &mut cx, &mut |ui, cx, r| start::draw(ui, cx, &mut st, r));
            for (page, name) in [
                (settings::Page::Taskbar, "taskbar"),
                (settings::Page::Start, "start"),
                (settings::Page::Clipboard, "clipboard"),
                (settings::Page::Keys, "keys"),
                (settings::Page::Files, "files"),
            ] {
                let mut st = SettingsState::at(page);
                shot(&format!("settings-{name}"), (1000.0, 1900.0), &mut cx, &mut |ui, cx, _| settings::draw(ui, cx, &mut st));
            }
        }
    }

    /// Prints the colour that Monet takes from each picture of a folder, by default the wallpapers that come with Windows.
    /// `cargo test -p monet-shell wallpaper_colours -- --ignored --nocapture`, with `MONET_PICTURES` for another folder.
    #[test]
    #[ignore = "prints colours to look at"]
    fn wallpaper_colours() {
        let mut folders = vec![PathBuf::from(std::env::var("MONET_PICTURES").unwrap_or(r"C:\Windows\Web\Wallpaper".into()))];
        while let Some(folder) = folders.pop() {
            for path in std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()) {
                if path.is_dir() {
                    folders.push(path);
                } else if let Some(picture) = image::load_file(&path, 112) {
                    let scheme = Scheme::new(spec(&Config::default(), Some(seed_of(&picture.bgra))));
                    println!("#{:06x} #{:06x} {}", seed_of(&picture.bgra) & 0xff_ffff, scheme.primary.to_rgb(), path.display());
                }
            }
        }
    }
}
