//! What moves on the desktop, and the clock: `monet --live-wallpaper <process id of the shell>`.
//!
//! A process of its own, because its windows are children of a window of Explorer (ADR 8). It ends with the shell. Windows goes on showing the still picture that lies under it.

use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};

use monet_material::{Scheme, SchemeSpec, Spring, SpringSpec};
use monet_platform::{
    Image, Wake,
    desktop::Fit,
    image,
    rest::{self, Displays},
    video::Video,
};
use monet_ui::{App, Event, Gfx, Kind, Motion, Next, Rect, Window, desktop_layer, rect};
use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HWND, LPARAM, RECT, WPARAM},
        System::Threading::{INFINITE, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW, WM_APP, WM_CLOSE},
    },
    core::{PCWSTR, Result, w},
};

use super::{
    Stage,
    clock::{self, Front, Layer},
    depth, draw_moving, scene, seed, theme,
};
use crate::{
    app::{seed_of, spec},
    config::{Appearance, Clock, Config, DepthClock, Source, Wallpaper},
    time,
};

/// Written by the shell, read here.
pub const FILE: &str = "wallpaper-live.toml";
const WM_LOADED: u32 = WM_APP + 1;
/// Slow movement does not need more, and every frame costs power.
const FRAME: Duration = Duration::from_millis(33);
/// How often to look whether anybody sees the movement. Windows has no message for that.
const CHECK: Duration = Duration::from_secs(1);
/// Longest side of a picture that is read. A photo in its own size can be larger.
const LARGEST: u32 = 7680;
/// How far a picture reaches over each edge of the display to follow the mouse, as a part of the display.
const REACH: f32 = 0.012;
/// Twice as often shows no difference, but costs as much again.
const SMOOTH: Duration = Duration::from_millis(12);
/// Calm, and never beyond the mouse, or the edge of the picture would show.
const FOLLOW: SpringSpec = SpringSpec::new(1.0, 60.0);
/// How often to look for the mouse while it rests. Windows can report every movement, but that is up to a thousand times in a second,
/// also over other windows.
const LOOK: Duration = Duration::from_millis(100);
/// How long a video that nobody sees keeps its memory, which is a lot. Longer than what the shell takes for a crash.
const LET_GO: Duration = Duration::from_secs(30);

/// One display, and the picture that Windows shows there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Live {
    pub stage: Stage,
    /// Empty when it is a plain colour.
    pub still: PathBuf,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Show {
    pub displays: Vec<Live>,
}

impl Show {
    fn load() -> Self {
        let text = std::fs::read_to_string(monet_recovery::state_dir().join(FILE)).unwrap_or_default();
        toml::from_str(&text).unwrap_or_default()
    }
}

fn moves(config: &Config, stage: &Stage) -> bool {
    matches!(stage.source, Source::Scene { .. } | Source::Sky { .. }) && config.wallpaper.motion && !config.appearance.reduced_motion
}

fn plays(config: &Config, stage: &Stage) -> bool {
    matches!(stage.source, Source::Video { .. }) && !config.appearance.reduced_motion
}

fn shifts(config: &Config, stage: &Stage) -> bool {
    let can = match stage.source {
        // Beside the others one would see the still picture under it.
        Source::Picture { .. } => matches!(config.wallpaper.fit, Fit::Fill | Fit::Stretch | Fit::Span),
        Source::Scene { .. } | Source::Sky { .. } => true,
        _ => false,
    };
    can && config.wallpaper.parallax && !config.appearance.reduced_motion
}

/// Whether the wallpaper needs this process.
pub fn is_needed(config: &Config, stages: &[Stage]) -> bool {
    let w = &config.wallpaper;
    w.enabled && (w.clock.enabled || stages.iter().any(|s| moves(config, s) || plays(config, s) || shifts(config, s)))
}

/// Where a picture of this size lies on a display, as Windows places it. All in pixels, seen from the corner of the display.
fn place(fit: Fit, picture: (u32, u32), display: Rect, all: Rect) -> Option<Rect> {
    let (w, h) = (picture.0 as f32, picture.1 as f32);
    let on = if fit == Fit::Span { all } else { display };
    let zoom = match fit {
        Fit::Fill | Fit::Span => (on.w / w).max(on.h / h),
        Fit::Fit => (on.w / w).min(on.h / h),
        Fit::Center => 1.0,
        Fit::Stretch => return Some(rect(0.0, 0.0, display.w, display.h)),
        // Many of them.
        Fit::Tile => return None,
    };
    let (w, h) = (w * zoom, h * zoom);
    // Of a picture that is too high, Windows cuts off half as much at the top as at the bottom.
    let down = if h > on.h { 3.0 } else { 2.0 };
    Some(rect(on.x - display.x + (on.w - w) / 2.0, on.y - display.y + (on.h - h) / down, w, h))
}

/// Pixels for a layer, before they are on the graphics card.
pub struct Pixels {
    image: Image,
    /// In pixels, seen from the corner of the display.
    area: Rect,
}

impl Pixels {
    fn layer(&self, gfx: &Gfx, (w, h): (f32, f32)) -> Option<Layer> {
        let bitmap = gfx.bitmap(self.image.width, self.image.height, &self.image.bgra)?;
        let a = self.area;
        Some(Layer { bitmap, area: rect(a.x / w, a.y / h, a.w / w, a.h / h) })
    }
}

/// What the clock needs from a picture.
#[derive(Default)]
pub struct Pictures {
    back: Option<Pixels>,
    front: Option<(Pixels, Pixels)>,
    seed: Option<u32>,
    /// Around the clock it is so light that the clock has to be dark.
    light: bool,
}

/// The same, ready to be drawn.
pub struct Layers {
    pub back: Option<Layer>,
    pub front: Option<Front>,
    /// In the colour of the picture, and dark on a light one.
    pub scheme: Scheme,
}

impl Pictures {
    /// `size` is that of the display in pixels.
    pub fn layers(self, gfx: &Gfx, size: (f32, f32), config: &Config) -> Layers {
        let front = self.front.and_then(|(cut, shadow)| Some(Front { cut: cut.layer(gfx, size)?, shadow: shadow.layer(gfx, size)? }));
        let spec = spec(config, self.seed);
        Layers { back: self.back.and_then(|b| b.layer(gfx, size)), front, scheme: Scheme::new(SchemeSpec { dark: !self.light, ..spec }) }
    }
}

/// Which pictures are wanted.
pub struct Wanted<'a> {
    pub still: &'a Path,
    pub fit: Fit,
    pub clock: &'a DepthClock,
    /// The colour of the wallpaper, where it is known without looking.
    pub seed: Option<u32>,
    /// The display and all displays together, in pixels of the screen.
    pub display: Rect,
    pub all: Rect,
    /// The part of the display that is drawn.
    pub part: Rect,
    /// The picture itself as well, and not only when it is to be soft.
    pub back: bool,
    pub depth: bool,
}

/// Reads the pictures and finds the front. Everything outside of the part is left out of it.
pub fn load(w: &Wanted) -> Pictures {
    let c = w.clock;
    let seed = w.seed.or_else(|| image::load_file(w.still, 112).map(|i| seed_of(&i.bgra)));
    let part = w.part;
    let area = image::size_of_file(w.still).and_then(|size| place(w.fit, size, w.display, w.all));
    // As sharp as it is drawn, and with the mouse it is drawn a little larger.
    let longest = area.map_or(w.display.w.max(w.display.h), |a| a.w.max(a.h)) * (1.0 + 2.0 * REACH);
    let sharp = image::load_file(w.still, (longest as u32).min(LARGEST));
    let Some(sharp) = sharp else { return Pictures { seed, ..Default::default() } };
    let light = is_light(&sharp);
    let Some(area) = area else { return Pictures { seed, light, ..Default::default() } };
    // What of the picture lies in the part, in whole pixels of the picture.
    let (zx, zy) = (sharp.width as f32 / area.w, sharp.height as f32 / area.h);
    let pixels = |v: f32, most: u32| (v.max(0.0) as u32).min(most);
    let (left, top) = (pixels((part.x - area.x) * zx, sharp.width - 1), pixels((part.y - area.y) * zy, sharp.height - 1));
    let right = pixels((part.right() - area.x) * zx + 1.0, sharp.width).max(left + 1);
    let bottom = pixels((part.bottom() - area.y) * zy + 1.0, sharp.height).max(top + 1);
    let on = rect(area.x + left as f32 / zx, area.y + top as f32 / zy, (right - left) as f32 / zx, (bottom - top) as f32 / zy);
    let front = (c.depth && w.depth).then(|| depth::mask_of(w.still, &c.mask, c.tolerance)).flatten().map(|mask| {
        let cut = Pixels { image: depth::cut_out(&sharp, &mask, [left, top, right, bottom]), area: on };
        (cut, Pixels { image: depth::shadow(&mask), area })
    });
    // A small picture drawn large is soft.
    let back = if c.enabled && c.blur > 0.0 {
        let small = image::load_file(w.still, (480.0 * (1.0 - c.blur) + 24.0) as u32);
        small.map(|image| Pixels { image, area })
    } else {
        w.back.then(|| Pixels { image: crop(sharp, [left, top, right, bottom]), area: on })
    };
    Pictures { back, front, seed, light }
}

/// `part` is left, top, right and bottom.
fn crop(picture: Image, [left, top, right, bottom]: [u32; 4]) -> Image {
    let (width, height) = (right - left, bottom - top);
    if (width, height) == (picture.width, picture.height) {
        return picture;
    }
    let row = |y: u32| &picture.bgra[((y * picture.width + left) * 4) as usize..][..(width * 4) as usize];
    Image { width, height, bgra: (top..bottom).flat_map(row).copied().collect() }
}

/// Whether the upper half of a picture, where clocks mostly are, is light.
fn is_light(picture: &Image) -> bool {
    let pixels = picture.bgra.as_chunks::<4>().0;
    let upper = &pixels[..pixels.len() / 2];
    let step = (upper.len() / 5000).max(1);
    let sample = upper.iter().step_by(step);
    let sum: u32 = sample.clone().map(|p| (u32::from(p[0]) + 6 * u32::from(p[1]) + 3 * u32::from(p[2])) / 10).sum();
    sum / sample.count().max(1) as u32 > 140
}

struct Loaded {
    number: u64,
    index: usize,
    pictures: Pictures,
}

struct Screen {
    window: Window,
    video: Option<Film>,
    live: Live,
    /// The part of the display that the window takes, in pixels from its corner.
    part: Rect,
    size: (f32, f32),
    scale: f32,
    /// None until its pictures are there.
    layers: Option<Layers>,
    /// The picture itself is drawn here, and not by Windows.
    made: bool,
    moves: bool,
    covered: bool,
    /// Seconds of movement so far.
    time: f32,
    /// Where the mouse has pulled the picture, from -1 to 1.
    shift: Option<[Spring; 2]>,
}

/// A video on a display. It is opened when somebody sees the desktop. Until then, Windows shows its first picture there.
struct Film {
    path: PathBuf,
    /// Another thread opens the file, because a disk may have to wake up, and this one has windows on the desktop.
    opening: Option<Receiver<std::result::Result<Video, String>>>,
    video: Option<Video>,
    /// It is in the window.
    settled: bool,
    failed: bool,
    plays: bool,
}

impl Film {
    fn new(path: &Path) -> Self {
        Self { path: path.to_owned(), opening: None, video: None, settled: false, failed: false, plays: false }
    }

    /// The first picture stays.
    fn fail(&mut self, error: &str) {
        monet_recovery::log(&format!("live wallpaper: {}: {error}", self.path.display()));
        (self.video, self.failed) = (None, true);
    }

    fn open(&mut self, wake: Wake) {
        let (send, receive) = channel();
        let path = self.path.clone();
        self.opening = Some(receive);
        std::thread::spawn(move || {
            let _ = send.send(Video::open(&path, wake.clone()).map_err(|e| e.message()));
            wake();
        });
    }

    /// Puts it into the window as soon as its first picture is there.
    fn settle(&mut self, gfx: &Gfx, window: &mut Window, fit: Fit, display: Rect, all: Rect) {
        let Some(video) = self.video.as_ref().filter(|v| !self.settled && v.is_ready()) else { return };
        let mut show = || -> std::result::Result<(), String> {
            let size = video.size().ok_or("the video has no pictures")?;
            let whole = rect(0.0, 0.0, display.w, display.h);
            // Windows shows the first picture under it in the same place.
            let area = place(if fit == Fit::Tile { Fit::Fill } else { fit }, size, display, all).unwrap_or(whole);
            let seen = area.intersect(whole);
            let part = [
                (seen.x - area.x) / area.w,
                (seen.y - area.y) / area.h,
                (seen.right() - area.x) / area.w,
                (seen.bottom() - area.y) / area.h,
            ];
            let pixels = (seen.w.round().max(1.0) as u32, seen.h.round().max(1.0) as u32);
            video.present(part, pixels, |handle| window.set_behind(gfx, handle, (seen.x, seen.y))).map_err(|e| e.message())
        };
        match show() {
            Ok(()) => self.settled = true,
            Err(error) => self.fail(&error),
        }
    }

    fn play(&mut self, on: bool) {
        if let Some(video) = self.video.as_ref().filter(|_| self.settled && self.plays != on) {
            self.plays = on;
            if let Err(error) = video.play(on) {
                self.fail(&error.message());
            }
        }
    }
}

struct Desktop {
    screens: Vec<Screen>,
    /// They replace the others when all of them are ready.
    coming: Vec<Screen>,
    config: Config,
    gfx: Gfx,
    main: Window,
    send: Sender<Loaded>,
    receive: Receiver<Loaded>,
    /// Which request a picture belongs to.
    number: u64,
    msg_reload: u32,
    reload_at: Option<Instant>,
    trim_at: Option<Instant>,
    rests: bool,
    /// All displays were off at the last look.
    off: bool,
    /// Since when nobody can see any of the displays.
    hidden: Option<Instant>,
    /// A video was opened. Windows keeps its memory until the process ends.
    has_played: bool,
    displays: Option<Displays>,
    /// All displays together, in pixels of the screen.
    all: Rect,
    checked: Instant,
    drawn: Instant,
    /// The last pass of the loop.
    framed: Instant,
    /// A picture is on its way to where the mouse is.
    follows: bool,
    minute: u16,
    quit: bool,
}

pub fn run(shell: Option<u32>) {
    match Desktop::new(shell) {
        Ok(desktop) => monet_ui::run(desktop),
        Err(error) => monet_recovery::log(&format!("could not start the live wallpaper: {error}")),
    }
}

impl Desktop {
    fn new(shell: Option<u32>) -> Result<Self> {
        let gfx = Gfx::new(std::env::var_os("MONET_SOFTWARE").is_some())?;
        let main = Window::new(&gfx, Kind::Overlay, w!("MonetLive"), "Monet live wallpaper", RECT::default())?;
        if let Some(shell) = shell {
            end_with(shell, main.id());
        }
        // SAFETY: a constant name.
        let msg_reload = unsafe { RegisterWindowMessageW(w!("MonetLiveReload")) };
        let (send, receive) = channel();
        let main_id = main.id();
        let now = Instant::now();
        let mut desktop = Self {
            screens: vec![],
            coming: vec![],
            config: Config::default(),
            gfx,
            main,
            send,
            receive,
            number: 0,
            msg_reload,
            reload_at: None,
            trim_at: None,
            rests: false,
            off: false,
            hidden: None,
            has_played: false,
            displays: Displays::watch(waker(main_id)),
            all: Rect::default(),
            checked: now,
            drawn: now,
            framed: now,
            follows: false,
            minute: 0,
            quit: false,
        };
        desktop.reload();
        Ok(desktop)
    }

    /// Makes new windows. The old ones stay until the new ones are ready.
    fn reload(&mut self) {
        self.number += 1;
        self.coming.clear();
        self.config = Config::load();
        if !self.config.wallpaper.enabled {
            self.quit = true;
            return;
        }
        let show = Show::load();
        let Some(kind) = desktop_layer() else {
            monet_recovery::log("live wallpaper: this version of Windows has no layer under the icons");
            self.quit = true;
            return;
        };
        let edge = |f: fn(i32, i32) -> i32, i: usize| show.displays.iter().map(|d| d.stage.area[i]).reduce(f).unwrap_or(0) as f32;
        let (left, top) = (edge(i32::min, 0), edge(i32::min, 1));
        let all = rect(left, top, edge(i32::max, 2) - left, edge(i32::max, 3) - top);
        self.all = all;
        for (index, live) in show.displays.into_iter().enumerate() {
            match self.screen(kind, live) {
                Ok(screen) => {
                    let (send, wake, number) = (self.send.clone(), waker(self.main.id()), self.number);
                    let (live, mut config, part, size) = (screen.live.clone(), self.config.clone(), screen.part, screen.size);
                    let back = screen.shift.is_some() && !screen.made;
                    self.coming.push(screen);
                    std::thread::spawn(move || {
                        let a = live.stage.area;
                        if matches!(live.stage.source, Source::Video { .. }) {
                            // The soft picture would hide it.
                            config.wallpaper.clock.blur = 0.0;
                        }
                        let pictures = load(&Wanted {
                            still: &live.still,
                            fit: config.wallpaper.fit,
                            clock: &config.wallpaper.clock,
                            seed: seed(&live.stage.source),
                            display: rect(a[0] as f32, a[1] as f32, size.0, size.1),
                            all,
                            part,
                            back,
                            depth: matches!(live.stage.source, Source::Picture { .. }),
                        });
                        let _ = send.send(Loaded { number, index, pictures });
                        wake();
                    });
                }
                Err(error) => monet_recovery::log(&format!("live wallpaper: no window: {error}")),
            }
        }
        self.quit |= self.coming.is_empty();
    }

    fn screen(&self, kind: Kind, live: Live) -> Result<Screen> {
        let w = &self.config.wallpaper;
        let a = live.stage.area;
        let size = ((a[2] - a[0]) as f32, (a[3] - a[1]) as f32);
        let whole = rect(0.0, 0.0, size.0, size.1);
        let moves = moves(&self.config, &live.stage);
        let video = match &live.stage.source {
            Source::Video { path } if plays(&self.config, &live.stage) => Some(Film::new(path)),
            _ => None,
        };
        let is_video = matches!(live.stage.source, Source::Video { .. });
        // The clock is drawn into the picture where it has a front, so then the picture is drawn here as well.
        let front = match live.stage.source {
            Source::Scene { style, .. } => scene::has_front(style),
            Source::Sky { .. } => true,
            _ => false,
        };
        let shift = shifts(&self.config, &live.stage).then_some([Spring::at(0.0); 2]);
        let is_picture = matches!(live.stage.source, Source::Picture { .. });
        let made = moves || shift.is_some() && !is_picture || front && w.clock.enabled && w.clock.depth;
        // Only as large as it has to be: the rest is drawn by Windows already.
        let soft = w.clock.blur > 0.0 && !is_video;
        let part = if made || soft || video.is_some() || shift.is_some() {
            whole
        } else {
            clock::area(&self.gfx, whole, &w.clock, &self.config.clock)
        };
        let part = rect(part.x.floor(), part.y.floor(), part.w.ceil().max(1.0), part.h.ceil().max(1.0));
        let area = RECT {
            left: a[0] + part.x as i32,
            top: a[1] + part.y as i32,
            right: a[0] + part.right() as i32,
            bottom: a[1] + part.bottom() as i32,
        };
        let window = Window::new(&self.gfx, kind, w!("MonetDesktop"), "Monet desktop", area)?;
        let scale = window.scale();
        Ok(Screen { window, video, live, part, size, scale, layers: None, made, moves, covered: false, time: 0.0, shift })
    }

    fn receive(&mut self) {
        while let Ok(loaded) = self.receive.try_recv() {
            let Some(screen) = self.coming.get_mut(loaded.index).filter(|_| loaded.number == self.number) else { continue };
            let mut pictures = loaded.pictures;
            if screen.made {
                // It is drawn in the theme of the shell, so the clock has to go with that.
                pictures.light = !theme(&screen.live.stage.source, spec(&self.config, None)).dark;
            }
            screen.layers = Some(pictures.layers(&self.gfx, screen.size, &self.config));
        }
        if !self.coming.is_empty() && self.coming.iter().all(|s| s.layers.is_some()) {
            let mut new = std::mem::take(&mut self.coming);
            for screen in &mut new {
                // Movement goes on where it was.
                if let Some(old) = self.screens.iter_mut().find(|o| o.live.stage == screen.live.stage) {
                    screen.time = old.time;
                    if let (Some(new), Some(old)) = (&mut screen.shift, old.shift) {
                        *new = old;
                    }
                    if let (Some(new), Some(film)) = (&mut screen.video, old.video.take()) {
                        *new = Film { settled: false, ..film };
                        screen.settle(&self.gfx, self.config.wallpaper.fit, self.all);
                    }
                }
                draw(&self.gfx, &self.config, screen);
                screen.window.show(false);
            }
            self.screens = new;
            self.checked = Instant::now() - CHECK;
            self.trim_at = Some(Instant::now() + Duration::from_secs(4));
        }
    }
}

impl Screen {
    /// Moves the picture towards the mouse. Returns whether it has to be drawn again.
    fn follow(&mut self, since: f32) -> bool {
        let Some(shift) = &mut self.shift else { return false };
        if let Some(at) = rest::pointer_on_desktop() {
            let [left, top, right, bottom] = self.live.stage.area;
            if (left..right).contains(&at.0) && (top..bottom).contains(&at.1) {
                let part = |v: i32, low: i32, high: i32| (v - low) as f32 / (high - low) as f32 * 2.0 - 1.0;
                shift[0].retarget(part(at.0, left, right));
                shift[1].retarget(part(at.1, top, bottom));
            }
        }
        if shift.iter().all(Spring::is_settled) {
            return false;
        }
        shift.iter_mut().for_each(|s| s.step(FOLLOW, since));
        true
    }

    /// Opens and plays its video while it is seen. Returns whether there is one.
    fn show_film(&mut self, seen: bool, gfx: &Gfx, fit: Fit, all: Rect, wake: impl FnOnce() -> Wake) -> bool {
        let Some(film) = &mut self.video else { return false };
        match film.opening.as_ref().and_then(|o| o.try_recv().ok()) {
            Some(Ok(video)) => (film.opening, film.video) = (None, Some(video)),
            Some(Err(error)) => {
                film.opening = None;
                film.fail(&error);
            }
            None => {}
        }
        if let Some(error) = film.video.as_ref().and_then(Video::error) {
            film.fail(error);
        }
        if seen && !film.failed && film.video.is_none() && film.opening.is_none() {
            film.open(wake());
        }
        self.settle(gfx, fit, all);
        self.video.as_mut().is_some_and(|film| {
            film.play(seen);
            film.video.is_some()
        })
    }

    fn settle(&mut self, gfx: &Gfx, fit: Fit, all: Rect) {
        let a = self.live.stage.area;
        if let Some(film) = &mut self.video {
            film.settle(gfx, &mut self.window, fit, rect(a[0] as f32, a[1] as f32, self.size.0, self.size.1), all);
        }
    }
}

fn draw(gfx: &Gfx, config: &Config, screen: &mut Screen) {
    let c = &config.wallpaper.clock;
    let now = time::now();
    let still = Motion { speed: 1.0, reduced: true };
    let Screen { window, live, part, size, scale, layers, made, time, shift, .. } = screen;
    let Some(Layers { back, front, scheme }) = layers else { return };
    if !(*made || c.enabled || shift.is_some()) {
        // Only a video, which needs no picture as large as the display before it.
        return;
    }
    let scale = *scale;
    let whole = rect(-part.x / scale, -part.y / scale, size.0 / scale, size.1 / scale);
    // The picture is a little larger than the display. The clock is nearer than the sky and moves half as much.
    let (picture, on_clock) = shift.map_or((whole, whole), |shift| {
        let [x, y] = shift.map(|s| s.value * REACH);
        let (w, h) = (whole.w * REACH, whole.h * REACH);
        let picture = rect(whole.x - w - x * whole.w, whole.y - h - y * whole.h, whole.w + 2.0 * w, whole.h + 2.0 * h);
        (picture, whole.translate(-x * whole.w * 0.5, -y * whole.h * 0.5))
    });
    let result = window.draw(gfx, scheme, still, |ui| {
        let s = ui.s;
        if *made {
            let mut clock = |ui: &mut monet_ui::Ui| {
                if c.enabled {
                    clock::draw(ui, on_clock, s, c, &config.clock, &now, None);
                }
            };
            let clock = Some(scene::Clock { draw: &mut clock, behind: c.depth });
            return draw_moving(ui, picture, s, &live.stage.source, *time, clock);
        }
        if let Some(back) = back {
            back.draw(ui, picture);
        }
        if c.enabled {
            clock::draw(ui, on_clock, s, c, &config.clock, &now, front.as_ref().map(|f| (f, picture)));
        }
    });
    if let Err(error) = result {
        monet_recovery::log(&format!("live wallpaper: {error}"));
    }
}

/// Tells the main window that there is something to look at.
fn waker(window: isize) -> Wake {
    // SAFETY: posting to a window that is gone fails harmlessly.
    std::sync::Arc::new(move || _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_LOADED, WPARAM(0), LPARAM(0)) })
}

/// Closes a window when a process has ended.
fn end_with(process: u32, window: isize) {
    std::thread::spawn(move || {
        wait_for_end(process);
        // SAFETY: posting to a window that is gone fails harmlessly.
        let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    });
}

/// Calls back two seconds after a process has ended, so that one that cannot start is not tried without a pause.
fn watch(process: u32, ended: Wake) {
    std::thread::spawn(move || {
        wait_for_end(process);
        std::thread::sleep(Duration::from_secs(2));
        ended();
    });
}

fn wait_for_end(process: u32) {
    // SAFETY: the handle is closed after use.
    unsafe {
        if let Ok(process) = OpenProcess(PROCESS_SYNCHRONIZE, false, process) {
            WaitForSingleObject(process, INFINITE);
            let _ = CloseHandle(process);
        }
    }
}

impl App for Desktop {
    fn event(&mut self, window: isize, event: Event) {
        if window != self.main.id() {
            return;
        }
        match event {
            Event::Close => self.quit = true,
            Event::System { msg: WM_LOADED, .. } => self.receive(),
            // Several come while a slider is moved.
            Event::System { msg, .. } if msg == self.msg_reload => self.reload_at = Some(Instant::now() + Duration::from_millis(120)),
            _ => {}
        }
    }

    fn frame(&mut self) -> Next {
        let now = Instant::now();
        // The desktop goes when Explorer ends. The shell starts this again with the new one.
        if self.quit || self.screens.iter().any(|s| s.window.is_gone()) || self.gfx.is_lost() {
            return Next::Quit;
        }
        // Not while new ones are on their way, or they would never arrive.
        if self.coming.is_empty() && self.screens.iter().any(|s| s.window.scale() != s.scale) {
            self.reload_at.get_or_insert(now);
        }
        if self.reload_at.is_some_and(|t| t <= now) {
            self.reload_at = None;
            self.reload();
        }
        if self.trim_at.is_some_and(|t| t <= now) {
            self.trim_at = None;
            self.gfx.trim();
        }
        if self.follows && now - self.framed < SMOOTH {
            return Next::Animate;
        }
        let since = (now - std::mem::replace(&mut self.framed, now)).as_secs_f32().min(0.05);
        let t = time::now();
        let clock = self.config.wallpaper.clock.enabled;
        let new_minute = std::mem::replace(&mut self.minute, t.wMinute) != t.wMinute;
        let moves = self.screens.iter().any(|s| s.moves || s.video.is_some() || s.shift.is_some());
        let watches = moves || self.has_played;
        // While they are off, nothing has to be looked at until they are on again.
        let off = self.displays.as_ref().is_some_and(Displays::are_off);
        if watches && (off != self.off || !off && now - self.checked >= CHECK) {
            self.checked = now;
            self.off = off;
            self.rests = off || rest::is_wanted();
            for s in &mut self.screens {
                let [left, top, right, bottom] = s.live.stage.area;
                s.covered = rest::is_covered(RECT { left, top, right, bottom });
            }
            let hidden = off || !self.screens.is_empty() && self.screens.iter().all(|s| s.covered);
            self.hidden = hidden.then(|| self.hidden.unwrap_or(now));
        }
        let step = (now - self.drawn).as_secs_f32().min(0.1);
        let due = moves && !self.rests && now - self.drawn >= FRAME;
        if due {
            self.drawn = now;
        }
        self.follows = false;
        for s in &mut self.screens {
            let pulled = !self.rests && !s.covered && s.follow(since);
            self.follows |= pulled;
            let seen = !self.rests && !s.covered;
            self.has_played |= s.show_film(seen, &self.gfx, self.config.wallpaper.fit, self.all, || waker(self.main.id()));
            let steps = due && s.moves && !s.covered;
            if steps {
                s.time += step;
            }
            if steps || pulled || (new_minute && clock) {
                draw(&self.gfx, &self.config, s);
            }
        }
        if self.follows {
            return Next::Animate;
        }
        let runs = !self.rests && self.screens.iter().any(|s| s.moves && !s.covered);
        // Only the end of the process gives back what a video took. The shell then starts another one, which opens none until
        // the desktop is seen again.
        let let_go = self.hidden.filter(|_| self.has_played).map(|t| t + LET_GO);
        if let_go.is_some_and(|t| t <= now) {
            return Next::Quit;
        }
        let looks = !self.rests && self.screens.iter().any(|s| s.shift.is_some() && !s.covered);
        let look = looks.then(|| now + LOOK);
        let next = if runs { Some(self.drawn + FRAME) } else { (watches && !off).then(|| self.checked + CHECK) };
        let minute = clock.then(|| now + Duration::from_millis(60_020 - u64::from(t.wSecond) * 1000 - u64::from(t.wMilliseconds)));
        Next::Wait([next, minute, look, let_go, self.reload_at, self.trim_at].into_iter().flatten().min())
    }
}

/// Everything that the process draws from.
#[derive(PartialEq)]
struct Told {
    show: Show,
    wallpaper: Wallpaper,
    clock: Clock,
    appearance: Appearance,
    dark: bool,
}

/// Hands the state to the process, and starts it when it does not run.
pub struct Runner {
    told: Option<Told>,
    child: Option<std::process::Child>,
    started: Option<Instant>,
    /// It ended by itself, one time after the other.
    failures: u32,
    /// Called a while after it has ended.
    ended: Wake,
}

impl Runner {
    pub fn new(ended: Wake) -> Self {
        Self { told: None, child: None, started: None, failures: 0, ended }
    }

    pub fn update(&mut self, wanted: Option<Show>, config: &Config, dark: bool) {
        let Some(show) = wanted else { return self.stop() };
        let told =
            Told { show, wallpaper: config.wallpaper.clone(), clock: config.clock.clone(), appearance: config.appearance.clone(), dark };
        let runs = matches!(self.child.as_mut().map(|c| c.try_wait()), Some(Ok(None)));
        if runs && self.told.as_ref() == Some(&told) {
            return;
        }
        let show = &self.told.insert(told).show;
        let text = toml::to_string(show).unwrap_or_default();
        if let Err(error) = crate::config::write_atomic(FILE, &text) {
            return monet_recovery::log(&format!("live wallpaper: {error}"));
        }
        if runs {
            // SAFETY: constant names; posting fails harmlessly.
            unsafe {
                if let Ok(window) = FindWindowW(w!("MonetLive"), PCWSTR::null()) {
                    let _ = PostMessageW(Some(window), RegisterWindowMessageW(w!("MonetLiveReload")), WPARAM(0), LPARAM(0));
                }
            }
            return;
        }
        let quick = self.started.is_some_and(|t| t.elapsed() < Duration::from_secs(20));
        self.failures = if quick { self.failures + 1 } else { 0 };
        if self.failures > 3 {
            // Until something changes.
            self.child = None;
            return monet_recovery::log("live wallpaper: it ended too often and is left off");
        }
        self.started = Some(Instant::now());
        let pid = std::process::id().to_string();
        let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(["--live-wallpaper", &pid]).spawn());
        match started {
            Ok(child) => {
                watch(child.id(), self.ended.clone());
                self.child = Some(child);
            }
            Err(error) => monet_recovery::log(&format!("live wallpaper: {error}")),
        }
    }

    /// It has nothing to save, and its windows go with it. A message would not reach it while it starts.
    pub fn stop(&mut self) {
        (self.started, self.failures, self.told) = (None, 0, None);
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    /// Something that is not in the configuration has changed.
    pub fn forget(&mut self) {
        self.told = None;
    }

    /// Explorer is new, so what failed before may work now.
    pub fn retry(&mut self) {
        (self.started, self.failures) = (None, 0);
    }

    /// Whether the process ended although it is wanted.
    pub fn has_ended(&mut self) -> bool {
        self.child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_lie_where_windows_puts_them() {
        let display = rect(1000.0, 0.0, 200.0, 100.0);
        let at = |fit, w, h| place(fit, (w, h), display, rect(0.0, 0.0, 1200.0, 100.0)).map(|r| (r.x, r.y, r.w, r.h));
        assert_eq!(at(Fit::Fill, 100, 125), Some((0.0, -50.0, 200.0, 250.0)));
        assert_eq!(at(Fit::Fill, 100, 25), Some((-100.0, 0.0, 400.0, 100.0)));
        assert_eq!(at(Fit::Fit, 100, 100), Some((50.0, 0.0, 100.0, 100.0)));
        assert_eq!(at(Fit::Center, 20, 10), Some((90.0, 45.0, 20.0, 10.0)));
        assert_eq!(at(Fit::Span, 1200, 100), Some((-1000.0, 0.0, 1200.0, 100.0)), "the right part of a picture over both");
        let picture = Image { width: 3, height: 2, bgra: (0..24).collect() };
        assert_eq!(crop(picture, [1, 1, 3, 2]), Image { width: 2, height: 1, bgra: (16..24).collect() });
        assert_eq!((at(Fit::Tile, 10, 10), at(Fit::Stretch, 7, 9)), (None, Some((0.0, 0.0, 200.0, 100.0))));
    }
}
