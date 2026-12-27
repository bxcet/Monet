//! Monet Snip. `monet --snip` freezes the screen, lets the user choose a part and draw on it, and copies or saves it.
//!
//! Everything is drawn over one picture that was taken before the window opened. Nothing leaves this computer.

use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};

use monet_material::{Scheme, TextStyle, mark_color, motion, shape, text};
use monet_platform::{Image, apps, image, places, screen};
use monet_ui::{
    Align, App, Bitmap, Button, Emphasis, Event, Gfx, Icon, Info, Kind, Motion, Next, Point, Rect, Role, Sense, Ui, Window, clipboard, id,
    point, rect,
};
use serde::{Deserialize, Serialize};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        UI::{
            Input::KeyboardAndMouse::*,
            Shell::SetCurrentProcessExplicitAppUserModelID,
            WindowsAndMessaging::{FindWindowW, PostMessageW, WM_APP},
        },
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::{
    apart::{Menu, Notice, item, menu},
    app::spec,
    config::Config,
    programs, time,
};

const FILE: &str = "snip.toml";
const WM_NEWS: u32 = WM_APP + 1;
/// Pixels around the mouse in the magnifier.
const LENS: i32 = 17;
const COLORS: usize = 8;
/// Of the colours of [`mark_color`].
const NAMES: [&str; COLORS + 2] = ["Red", "Orange", "Yellow", "Green", "Turquoise", "Blue", "Purple", "Pink", "White", "Black"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Prefs {
    /// Number of the colour, see [`mark_color`].
    color: usize,
    width: f32,
    /// Writes a file for each picture that is copied, too.
    save: bool,
    /// Copies as soon as a part is chosen, without the tools.
    quick: bool,
    lens: bool,
    /// Seconds before the picture is taken.
    delay: u32,
    /// Empty: Screenshots in the pictures of the user.
    folder: PathBuf,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { color: 0, width: 4.0, save: true, quick: false, lens: true, delay: 0, folder: PathBuf::new() }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Tool {
    /// Moves and sizes the part.
    Select,
    Pen,
    Marker,
    Line,
    Arrow,
    Box,
    Ellipse,
    Text,
    Number,
    Hide,
}

const TOOLS: [(Tool, Icon, &str); 10] = [
    (Tool::Select, Icon::CROP, "Move and size (V)"),
    (Tool::Pen, Icon::INK_PEN, "Pen (P)"),
    (Tool::Marker, Icon::INK_HIGHLIGHTER, "Highlighter (H)"),
    (Tool::Line, Icon::HORIZONTAL_RULE, "Line (L)"),
    (Tool::Arrow, Icon::ARROW_OUTWARD, "Arrow (A)"),
    (Tool::Box, Icon::RECTANGLE, "Rectangle (R)"),
    (Tool::Ellipse, Icon::CIRCLE, "Ellipse (E)"),
    (Tool::Text, Icon::TEXT_FIELDS, "Text (T)"),
    (Tool::Number, Icon::COUNTER_1, "Numbers (N)"),
    (Tool::Hide, Icon::BLUR_ON, "Hide with a mosaic (B)"),
];

/// Something that was drawn. Places are pixels of the whole picture.
#[derive(Clone)]
struct Mark {
    tool: Tool,
    points: Vec<Point>,
    color: usize,
    /// In pixels.
    width: f32,
    text: String,
    patch: Option<Bitmap>,
}

/// Around two points, whichever is where.
fn between(a: Point, b: Point) -> Rect {
    rect(a.x.min(b.x), a.y.min(b.y), (a.x - b.x).abs(), (a.y - b.y).abs())
}

fn pixels(r: Rect) -> RECT {
    RECT { left: r.x.round() as i32, top: r.y.round() as i32, right: r.right().round() as i32, bottom: r.bottom().round() as i32 }
}

fn from_pixels(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}

#[derive(Clone, Copy, PartialEq)]
enum Grip {
    New(Point),
    Move(Point),
    /// Which edges follow the mouse: left, top, right, bottom.
    Edges(bool, bool, bool, bool),
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Copy,
    Save,
    Read,
    Whole,
    Cancel,
    Folder,
    Quick,
    SaveAlso,
    Lens,
    Again(u32),
    Record,
}

enum News {
    /// Closes when it went well.
    Done(Result<(), String>),
    Text(Result<String, String>),
}

struct State {
    prefs: Prefs,
    shot: Image,
    /// Uploaded on the first frame, and after the graphics device was lost.
    picture: Option<Bitmap>,
    /// Upper left corner of the picture on the desktop.
    origin: (i32, i32),
    windows: Vec<Rect>,
    displays: Vec<Rect>,
    /// In pixels of the picture, as everything here.
    part: Option<Rect>,
    grip: Option<Grip>,
    /// The mouse has moved away from where it was pressed.
    moved: bool,
    tool: Tool,
    marks: Vec<Mark>,
    undone: Vec<Mark>,
    drawing: bool,
    writing: bool,
    menu: Option<Menu<Act>>,
    notice: Notice,
    acts: Vec<Act>,
    busy: bool,
    close: bool,
}

struct Snip {
    window: Window,
    gfx: Gfx,
    scheme: Scheme,
    config: Config,
    area: RECT,
    state: State,
    send: Sender<News>,
    receive: Receiver<News>,
    /// The picture is taken again at this time.
    again: Option<Instant>,
}

pub fn run() {
    // SAFETY: plain calls with static strings.
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(programs::SNIP.id));
        // One at a time: the second would only take a picture of the first.
        if FindWindowW(w!("MonetSnip"), PCWSTR::null()).is_ok() {
            return;
        }
    }
    let prefs: Prefs =
        std::fs::read_to_string(monet_recovery::state_dir().join(FILE)).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default();
    let area = screen::area();
    let windows = screen::windows();
    let Some(shot) = screen::capture(area) else { return monet_recovery::log("snip: the screen cannot be read") };
    match Snip::new(prefs, area, shot, windows) {
        Ok(snip) => monet_ui::run(snip),
        Err(error) => monet_recovery::log(&format!("snip: {error}")),
    }
}

impl Snip {
    fn new(prefs: Prefs, area: RECT, shot: Image, windows: Vec<RECT>) -> windows::core::Result<Self> {
        let gfx = Gfx::new(false)?;
        let mut window = Window::new(&gfx, Kind::Popup, w!("MonetSnip"), "Monet Snip", area)?;
        programs::SNIP.dress(&mut window);
        let config = Config::load();
        let seed = config.appearance.wallpaper_color.then(|| crate::wallpaper::current_seed(&config.wallpaper)).flatten();
        let (send, receive) = channel();
        let mut snip = Self {
            window,
            gfx,
            scheme: Scheme::new(spec(&config, seed)),
            config,
            area,
            state: State {
                prefs,
                shot,
                picture: None,
                origin: (area.left, area.top),
                windows: vec![],
                displays: vec![],
                part: None,
                grip: None,
                moved: false,
                tool: Tool::Select,
                marks: vec![],
                undone: vec![],
                drawing: false,
                writing: false,
                menu: None,
                notice: Notice::default(),
                acts: vec![],
                busy: false,
                close: false,
            },
            send,
            receive,
            again: None,
        };
        snip.state.look_at(area, windows);
        snip.draw();
        snip.window.show(true);
        Ok(snip)
    }

    fn draw(&mut self) {
        let a = &self.config.appearance;
        let motion = Motion { speed: a.animation_speed, reduced: a.reduced_motion };
        let state = &mut self.state;
        let result = self.window.draw(&self.gfx, &self.scheme, motion, |ui| view(ui, state));
        if result.is_err()
            && self.gfx.is_lost()
            && let Ok(gfx) = Gfx::new(false)
        {
            self.gfx = gfx;
            self.state.picture = None;
            for m in &mut self.state.marks {
                m.patch = None;
            }
            let _ = self.window.attach(&self.gfx);
        }
        for act in std::mem::take(&mut self.state.acts) {
            self.act(act);
        }
    }

    fn save_prefs(&self) {
        if let Err(error) = crate::config::write_atomic(FILE, &toml::to_string(&self.state.prefs).unwrap_or_default()) {
            monet_recovery::log(&format!("{FILE}: {error}"));
        }
    }

    fn act(&mut self, act: Act) {
        self.window.dirty = true;
        let st = &mut self.state;
        match act {
            Act::Cancel => st.close = true,
            Act::Whole => {
                let at = self.window.mem.pointer().map(|p| scaled(p, self.window.scale()));
                let display = at.and_then(|p| st.displays.iter().find(|d| d.contains(p)).copied()).or(st.displays.first().copied());
                st.choose(display);
            }
            Act::Quick => {
                st.prefs.quick = !st.prefs.quick;
                self.save_prefs();
            }
            Act::SaveAlso => {
                st.prefs.save = !st.prefs.save;
                self.save_prefs();
            }
            Act::Lens => {
                st.prefs.lens = !st.prefs.lens;
                self.save_prefs();
            }
            Act::Folder => {
                let folder = folder(&st.prefs);
                let _ = std::fs::create_dir_all(&folder);
                st.close = true;
                crate::files::open_window(&folder);
            }
            Act::Again(seconds) => {
                st.prefs.delay = seconds;
                self.save_prefs();
                self.window.hide();
                // The window has to be gone from the screen, too.
                self.again = Some(Instant::now() + Duration::from_millis(u64::from(seconds) * 1000 + 200));
            }
            Act::Record => {
                // Windows records videos of the screen. Monet has nothing of its own for it.
                self.window.hide();
                st.close = true;
                let _ = apps::open("ms-screenclip:?type=recording");
            }
            Act::Copy | Act::Save => self.finish(act == Act::Copy),
            Act::Read => {
                let Some(part) = st.part.filter(|_| !st.busy) else { return };
                st.busy = true;
                let picture = screen::cut(&st.shot, pixels(part));
                self.background(move || News::Text(screen::read_text(&picture)));
            }
        }
    }

    fn background(&self, work: impl FnOnce() -> News + Send + 'static) {
        let (send, window) = (self.send.clone(), self.window.id());
        std::thread::spawn(move || {
            let _ = send.send(work());
            // SAFETY: posting to a window that is gone fails harmlessly.
            let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_NEWS, WPARAM(0), LPARAM(0)) };
        });
    }

    fn finish(&mut self, copy: bool) {
        let st = &mut self.state;
        let Some(part) = st.part.filter(|_| !st.busy) else { return };
        st.finish_text();
        let raw = screen::cut(&st.shot, pixels(part));
        if raw.width == 0 || raw.height == 0 {
            return;
        }
        let drawn = if st.marks.is_empty() {
            None
        } else {
            let (picture, marks) = (st.picture.clone(), &st.marks);
            let result = self.gfx.render(raw.width, raw.height, &self.scheme, |ui| {
                if let Some(picture) = &picture {
                    ui.image(picture, rect(-part.x.round(), -part.y.round(), st.shot.width as f32, st.shot.height as f32), 0.0, 1.0);
                }
                for m in marks {
                    draw_mark(ui, m, 1.0, point(-part.x.round(), -part.y.round()));
                }
            });
            match result {
                Ok(drawn) => Some(drawn),
                Err(error) => {
                    monet_recovery::log(&format!("snip: {error}"));
                    return st.notice.say("The graphics card could not draw the picture. Nothing was copied.");
                }
            }
        };
        st.busy = true;
        self.window.hide();
        let folder = (!copy || st.prefs.save).then(|| folder(&st.prefs));
        self.background(move || {
            let picture = match drawn {
                Some(drawn) => Image { width: raw.width, height: raw.height, bgra: keep_pixels(&raw.bgra, drawn.into_bgra()) },
                None => raw,
            };
            News::Done(deliver(&picture, copy, folder))
        });
    }

    fn news(&mut self) {
        while let Ok(news) = self.receive.try_recv() {
            let st = &mut self.state;
            st.busy = false;
            match news {
                News::Done(Ok(())) => st.close = true,
                News::Done(Err(why)) => {
                    st.notice.say(why);
                    self.window.show(true);
                }
                News::Text(Ok(text)) if text.trim().is_empty() => st.notice.say("There is no text in this part."),
                News::Text(Ok(text)) => {
                    clipboard::set_text(&text);
                    st.notice.say(format!("Copied {} lines of text.", text.lines().count()));
                }
                News::Text(Err(why)) => st.notice.say(format!("{why}.")),
            }
            self.window.dirty = true;
        }
    }

    /// Takes the picture again after the delay.
    fn retake(&mut self) {
        self.area = screen::area();
        let windows = screen::windows();
        let Some(shot) = screen::capture(self.area) else {
            self.state.close = true;
            return;
        };
        let st = &mut self.state;
        (st.shot, st.picture, st.part) = (shot, None, None);
        st.marks.clear();
        st.undone.clear();
        st.look_at(self.area, windows);
        self.window.set_area(self.area);
        self.draw();
        self.window.show(true);
    }
}

fn scaled(p: Point, scale: f32) -> Point {
    point(p.x * scale, p.y * scale)
}

fn folder(prefs: &Prefs) -> PathBuf {
    if !prefs.folder.as_os_str().is_empty() {
        return prefs.folder.clone();
    }
    let pictures = places::folders().into_iter().find(|p| p.kind == places::PlaceKind::Pictures).map(|p| p.path);
    pictures.unwrap_or_else(monet_recovery::state_dir).join("Screenshots")
}

/// Drawing goes through numbers with other steps, which moves some pixels by one. Where nothing was drawn they stay as they were.
fn keep_pixels(raw: &[u8], mut drawn: Vec<u8>) -> Vec<u8> {
    for (new, old) in drawn.as_chunks_mut::<4>().0.iter_mut().zip(raw.as_chunks::<4>().0) {
        if new.iter().zip(old).all(|(a, b)| a.abs_diff(*b) <= 1) {
            *new = *old;
        }
    }
    drawn
}

/// To the clipboard, to a file, or both.
fn deliver(picture: &Image, copy: bool, folder: Option<PathBuf>) -> Result<(), String> {
    let png = image::encode_png(picture).ok_or("The picture could not be written.")?;
    if copy && !clipboard::set_picture(picture.width, picture.height, &picture.bgra, &png) {
        return Err("Another program holds the clipboard. Try again.".into());
    }
    let Some(folder) = folder else { return Ok(()) };
    let t = time::now();
    let name = format!("Screenshot {:04}-{:02}-{:02} {:02}{:02}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&folder)?;
        for i in 1..100 {
            let name = if i == 1 { format!("{name}.png") } else { format!("{name} ({i}).png") };
            // Never writes over a file that is there.
            match std::fs::File::create_new(folder.join(name)) {
                Ok(mut file) => return std::io::Write::write_all(&mut file, &png),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    };
    write().map_err(|e| format!("The picture could not be saved: {e}"))
}

impl App for Snip {
    fn event(&mut self, _: isize, event: Event) {
        match event {
            Event::Close => self.state.close = true,
            Event::System { msg: WM_NEWS, .. } => self.news(),
            Event::System { .. } => {}
            Event::Resized => {
                // Windows makes the window larger or smaller itself when displays have different scales.
                if self.window.area() != self.area {
                    self.window.set_area(self.area);
                }
                self.window.input(event);
            }
            event => {
                if let Event::PointerDown(Button::Right, _) = event
                    && self.state.menu.is_none()
                {
                    // Back to choosing, and then out.
                    let st = &mut self.state;
                    if st.part.take().is_none() {
                        st.close = true;
                    }
                    st.marks.clear();
                    st.undone.clear();
                    st.tool = Tool::Select;
                    self.window.dirty = true;
                }
                self.window.input(event);
                if self.window.mem.has_action() {
                    self.draw();
                }
            }
        }
    }

    fn frame(&mut self) -> Next {
        if self.state.close {
            self.window.hide();
            self.save_prefs();
            return Next::Quit;
        }
        let now = Instant::now();
        if self.again.is_some_and(|t| t <= now) {
            self.again = None;
            self.retake();
        }
        if self.window.is_visible() && (self.window.dirty || self.window.mem.wake.is_some_and(|t| t <= now)) {
            self.draw();
        }
        if self.window.dirty && self.window.is_visible() {
            return Next::Animate;
        }
        Next::Wait(self.again.or(self.window.mem.wake))
    }
}

impl State {
    fn look_at(&mut self, area: RECT, windows: Vec<RECT>) {
        self.origin = (area.left, area.top);
        let all = rect(0.0, 0.0, (area.right - area.left) as f32, (area.bottom - area.top) as f32);
        let here = |r: RECT| from_pixels(r).translate(-area.left as f32, -area.top as f32).intersect(all);
        self.windows = windows.into_iter().map(here).filter(|r| !r.is_empty()).collect();
        self.displays = screen::displays().into_iter().map(here).collect();
    }

    fn choose(&mut self, part: Option<Rect>) {
        let all = rect(0.0, 0.0, self.shot.width as f32, self.shot.height as f32);
        self.part = part.map(|p| p.intersect(all)).filter(|p| p.w >= 1.0 && p.h >= 1.0);
        if self.part.is_some() && self.prefs.quick {
            self.acts.push(Act::Copy);
        }
    }

    fn finish_text(&mut self) {
        if std::mem::take(&mut self.writing) && self.marks.last().is_some_and(|m| m.text.trim().is_empty()) {
            self.marks.pop();
        }
    }

    fn undo(&mut self) {
        self.finish_text();
        self.undone.extend(self.marks.pop());
    }

    fn pixel(&self, p: Point) -> Option<[u8; 3]> {
        let (x, y) = (p.x as usize, p.y as usize);
        let inside = p.x >= 0.0 && p.y >= 0.0 && x < self.shot.width as usize && y < self.shot.height as usize;
        let at = (y * self.shot.width as usize + x) * 4;
        inside.then(|| [self.shot.bgra[at + 2], self.shot.bgra[at + 1], self.shot.bgra[at]])
    }
}

/// Draws a mark. A pixel of the picture has the size `scale`, and `shift` is where its corner is.
fn draw_mark(ui: &mut Ui, m: &Mark, scale: f32, shift: Point) {
    let at = |p: &Point| point(p.x * scale + shift.x, p.y * scale + shift.y);
    let (color, width) = (mark_color(m.color), m.width * scale);
    let (Some(first), Some(last)) = (m.points.first(), m.points.last()) else { return };
    let (a, b) = (at(first), at(last));
    let area = between(a, b);
    match m.tool {
        Tool::Select => {}
        Tool::Pen | Tool::Marker => {
            let marker = m.tool == Tool::Marker;
            let points: Vec<Point> = m.points.iter().map(at).collect();
            // In one piece, or the marker would be darker where two pieces meet.
            ui.polyline(&points, if marker { width * 5.0 } else { width }, if marker { color.alpha(0.4) } else { color });
        }
        Tool::Line => ui.polyline(&[a, b], width, color),
        Tool::Arrow => {
            let (dx, dy) = (b.x - a.x, b.y - a.y);
            let length = dx.hypot(dy).max(0.01);
            let (ux, uy) = (dx / length, dy / length);
            let head = (width * 4.5).min(length);
            let neck = point(b.x - ux * head, b.y - uy * head);
            ui.polyline(&[a, point(b.x - ux * head * 0.8, b.y - uy * head * 0.8)], width, color);
            let side = head * 0.55;
            ui.shape(&[b, point(neck.x - uy * side, neck.y + ux * side), point(neck.x + uy * side, neck.y - ux * side)], color);
        }
        Tool::Box => ui.stroke(area, width, width, color),
        Tool::Ellipse => {
            const STEPS: usize = 72;
            let c = area.center();
            let points: Vec<Point> = (0..=STEPS)
                .map(|i| {
                    let (sin, cos) = (i as f32 / STEPS as f32 * std::f32::consts::TAU).sin_cos();
                    point(c.x + cos * area.w / 2.0, c.y + sin * area.h / 2.0)
                })
                .collect();
            ui.polyline(&points, width, color);
        }
        Tool::Text => {
            let style = text_style(m.width * scale);
            let w = ui.gfx.measure(&m.text, style) + 8.0;
            ui.text(rect(a.x, a.y, w, style.line), &m.text, style, color, Align::Start);
        }
        Tool::Number => {
            let r = (m.width * 4.0).max(12.0) * scale;
            ui.circle(a, r, color);
            let style = TextStyle::new(r * 1.1, r * 1.4, 600.0, 0.0);
            let on = if m.color == COLORS { mark_color(COLORS + 1) } else { mark_color(COLORS) };
            ui.text(rect(a.x - r * 2.0, a.y - r * 0.7, r * 4.0, r * 1.4), &m.text, style, on, Align::Center);
        }
        Tool::Hide => {
            if let Some(patch) = &m.patch {
                ui.image(patch, area, 0.0, 1.0);
            }
        }
    }
}

fn text_style(width: f32) -> TextStyle {
    let size = width * 5.0;
    TextStyle::new(size, size * 1.3, 500.0, 0.0)
}

fn view(ui: &mut Ui, st: &mut State) {
    let s = ui.s;
    let px = ui.scale;
    if st.picture.is_none() {
        st.picture = ui.gfx.bitmap(st.shot.width, st.shot.height, &st.shot.bgra);
        for i in 0..st.marks.len() {
            if st.marks[i].tool == Tool::Hide {
                st.marks[i].patch = patch(ui, &st.shot, &st.marks[i]);
            }
        }
    }
    let all = rect(0.0, 0.0, st.shot.width as f32 / px, st.shot.height as f32 / px);
    if let Some(picture) = &st.picture {
        ui.image(picture, all, 0.0, 1.0);
    }
    let mouse = ui.pointer().map(|p| scaled(p, px));
    let near = mouse.and_then(|p| st.windows.iter().find(|w| w.contains(p)).copied());
    let small = |r: Rect| rect(r.x / px, r.y / px, r.w / px, r.h / px);

    stage(ui, st, mouse, near);
    let shown = st.part.map(small);
    let light = shown.or(near.map(small).filter(|_| st.grip.is_none()));
    // Dark around the part.
    let veil = s.scrim.alpha(0.45);
    match light {
        Some(l) => {
            ui.fill(rect(0.0, 0.0, all.w, l.y), 0.0, veil);
            ui.fill(rect(0.0, l.bottom(), all.w, all.h - l.bottom()), 0.0, veil);
            ui.fill(rect(0.0, l.y, l.x, l.h), 0.0, veil);
            ui.fill(rect(l.right(), l.y, all.w - l.right(), l.h), 0.0, veil);
        }
        None => ui.fill(all, 0.0, veil),
    }
    if let Some(part) = shown {
        ui.with_clip(part, |ui| {
            for m in &st.marks {
                draw_mark(ui, m, 1.0 / px, point(0.0, 0.0));
            }
        });
    }
    if let Some(l) = light {
        ui.stroke(l.inset(-1.0), 0.0, 2.0, s.primary);
    }
    if let Some(part) = shown.filter(|_| st.tool == Tool::Select) {
        for (x, y) in [(0.0, 0.0), (0.5, 0.0), (1.0, 0.0), (0.0, 0.5), (1.0, 0.5), (0.0, 1.0), (0.5, 1.0), (1.0, 1.0)] {
            let c = point(part.x + part.w * x, part.y + part.h * y);
            ui.circle(c, 6.0, s.primary);
            ui.circle(c, 3.5, s.on_primary);
        }
    }
    // The display with the mouse, or with the part, has the tools.
    let place = st.part.map(|p| p.center()).or(mouse).unwrap_or_default();
    let display = st.displays.iter().find(|d| d.contains(place)).or(st.displays.first()).copied().map_or(all, small);
    let sizing = st.grip.is_some() && st.moved;
    if (sizing || st.part.is_none())
        && let Some(p) = mouse
    {
        lens(ui, st, p, display);
    }
    if let (Some(part), false) = (shown, sizing) {
        if !st.prefs.quick {
            tools(ui, st, part, display);
        }
    } else if st.grip.is_none() {
        start_bar(ui, st, display);
    }
    st.notice.draw(ui);
    if let Some(act) = menu(ui, &mut st.menu) {
        st.acts.push(act);
        ui.redraw();
    }
    keys(ui, st);
    if st.menu.is_none() {
        ui.hints();
    }
}

fn patch(ui: &Ui, shot: &Image, m: &Mark) -> Option<Bitmap> {
    let (a, b) = (m.points.first()?, m.points.last()?);
    let square = (m.width * 3.0).round().max(8.0) as u32;
    let part = screen::mosaic(shot, pixels(between(*a, *b)), square);
    ui.gfx.bitmap(part.width, part.height, &part.bgra)
}

/// Choosing a part, moving it, and drawing on it.
fn stage(ui: &mut Ui, st: &mut State, mouse: Option<Point>, near: Option<Rect>) {
    let info = Info { role: Role::Canvas, label: "Picture of the screen", toggled: None, value: None };
    let resp = ui.interact(id("snip-stage"), ui.bounds, Sense::DRAG, info);
    let Some(p) = resp.drag.map(|p| scaled(p, ui.scale)).or(mouse.filter(|_| resp.released)) else { return };
    let began = ui.mem.press_began() || (st.grip.is_none() && !st.drawing && !resp.released);
    if st.tool == Tool::Select || st.part.is_none() {
        if began {
            st.moved = false;
            st.grip = Some(match st.part {
                Some(part) => grip(part, p, 12.0 * ui.scale).unwrap_or(Grip::New(p)),
                None => Grip::New(p),
            });
        }
        let before = st.part;
        match st.grip {
            Some(Grip::New(from)) => {
                st.moved |= (p.x - from.x).hypot(p.y - from.y) > 4.0 * ui.scale;
                if st.moved {
                    st.marks.clear();
                    st.undone.clear();
                    // The pixel under the mouse belongs to it.
                    let r = between(point(from.x.floor(), from.y.floor()), point(p.x.floor(), p.y.floor()));
                    st.part = Some(rect(r.x, r.y, r.w + 1.0, r.h + 1.0));
                }
            }
            Some(Grip::Move(from)) => {
                st.moved = true;
                if let Some(r) = st.part {
                    let (w, h) = (st.shot.width as f32, st.shot.height as f32);
                    let x = (r.x + p.x - from.x).clamp(0.0, (w - r.w).max(0.0));
                    let y = (r.y + p.y - from.y).clamp(0.0, (h - r.h).max(0.0));
                    st.part = Some(rect(x.round(), y.round(), r.w, r.h));
                    st.grip = Some(Grip::Move(point(from.x + x.round() - r.x, from.y + y.round() - r.y)));
                }
            }
            Some(Grip::Edges(l, t, r, b)) => {
                st.moved = true;
                if let Some(part) = st.part {
                    let (mut x0, mut y0, mut x1, mut y1) = (part.x, part.y, part.right(), part.bottom());
                    let (px, py) = (p.x.round(), p.y.round());
                    if l {
                        x0 = px.min(x1 - 1.0);
                    }
                    if r {
                        x1 = px.max(x0 + 1.0);
                    }
                    if t {
                        y0 = py.min(y1 - 1.0);
                    }
                    if b {
                        y1 = py.max(y0 + 1.0);
                    }
                    st.part = Some(rect(x0, y0, x1 - x0, y1 - y0));
                }
            }
            None => {}
        }
        if resp.released {
            let grip = st.grip.take();
            // A click takes the window below it.
            if let (Some(Grip::New(_)), false) = (grip, st.moved) {
                st.marks.clear();
                st.choose(if before.is_some() { None } else { near });
            } else if matches!(grip, Some(Grip::New(_))) {
                st.choose(st.part);
            }
        }
        if st.part != before || resp.released {
            ui.redraw();
        }
        return;
    }
    let (tool, width) = (st.tool, st.prefs.width * ui.scale);
    if began {
        st.finish_text();
        st.undone.clear();
        let text = match tool {
            Tool::Number => (st.marks.iter().filter(|m| m.tool == Tool::Number).count() + 1).to_string(),
            _ => String::new(),
        };
        st.marks.push(Mark { tool, points: vec![p], color: st.prefs.color, width, text, patch: None });
        st.writing = tool == Tool::Text;
        st.drawing = true;
        ui.mem.focus = 0;
        ui.redraw();
    }
    if !st.drawing {
        return;
    }
    let shot = &st.shot;
    if let Some(m) = st.marks.last_mut() {
        let last = m.points.last().copied().unwrap_or(p);
        if last != p {
            match tool {
                Tool::Pen | Tool::Marker => m.points.push(p),
                Tool::Text | Tool::Number => m.points = vec![p],
                _ => {
                    m.points.truncate(1);
                    let from = m.points[0];
                    let (dx, dy) = (p.x - from.x, p.y - from.y);
                    // Shift: squares, circles and straight lines.
                    let to = match monet_ui::modifiers().1 {
                        true if matches!(tool, Tool::Box | Tool::Ellipse) => {
                            let side = dx.abs().max(dy.abs());
                            point(from.x + side * dx.signum(), from.y + side * dy.signum())
                        }
                        true if dx.abs() > dy.abs() * 2.0 => point(p.x, from.y),
                        true if dy.abs() > dx.abs() * 2.0 => point(from.x, p.y),
                        true => point(from.x + dx, from.y + dx.abs() * dy.signum()),
                        false => p,
                    };
                    m.points.push(to);
                }
            }
            if tool == Tool::Hide {
                m.patch = patch(ui, shot, m);
            }
            ui.redraw();
        }
    }
    if resp.released {
        st.drawing = false;
        // Nothing was drawn by a click with most of the tools.
        if !matches!(tool, Tool::Text | Tool::Number | Tool::Pen | Tool::Marker) && st.marks.last().is_some_and(|m| m.points.len() < 2) {
            st.marks.pop();
        }
        ui.redraw();
    }
}

/// What a press at this place takes hold of.
fn grip(part: Rect, p: Point, near: f32) -> Option<Grip> {
    if !part.inset(-near).contains(p) {
        return None;
    }
    let close = |a: f32, b: f32| (a - b).abs() <= near;
    let (mut l, mut t, mut r, mut b) = (close(p.x, part.x), close(p.y, part.y), close(p.x, part.right()), close(p.y, part.bottom()));
    // In a very small part both are near.
    if l && r {
        l = (p.x - part.x).abs() < (p.x - part.right()).abs();
        r = !l;
    }
    if t && b {
        t = (p.y - part.y).abs() < (p.y - part.bottom()).abs();
        b = !t;
    }
    Some(if l || t || r || b { Grip::Edges(l, t, r, b) } else { Grip::Move(p) })
}

/// The pixels around the mouse, the size of the part, and the colour.
fn lens(ui: &mut Ui, st: &State, p: Point, display: Rect) {
    let s = ui.s;
    let Some([r, g, b]) = st.pixel(p) else { return };
    let size = if st.prefs.lens { 136.0 } else { 0.0 };
    let (w, h) = (152.0, size + 60.0);
    let at = point(p.x / ui.scale, p.y / ui.scale);
    let x = if at.x + 24.0 + w > display.right() { at.x - 24.0 - w } else { at.x + 24.0 };
    let y = if at.y + 24.0 + h > display.bottom() { at.y - 24.0 - h } else { at.y + 24.0 };
    let area = rect(x, y, w, h);
    ui.shadow(area, shape::L, 0.8);
    ui.fill(area, shape::L, s.surface_container);
    if st.prefs.lens {
        // Made here with sharp pixels. Graphics cards would blur them.
        const TIMES: usize = 8;
        let n = LENS as usize * TIMES;
        let mut bgra = vec![0u8; n * n * 4];
        for (i, out) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let dx = (i % n / TIMES) as i32 - LENS / 2;
            let dy = (i / n / TIMES) as i32 - LENS / 2;
            let c = st.pixel(point((p.x as i32 + dx) as f32, (p.y as i32 + dy) as f32)).unwrap_or([0; 3]);
            *out = [c[2], c[1], c[0], 255];
        }
        let view = rect(x + 8.0, y + 8.0, size, size);
        if let Some(bitmap) = ui.gfx.bitmap(n as u32, n as u32, &bgra) {
            ui.image(&bitmap, view, shape::M, 1.0);
        }
        let one = size / LENS as f32;
        ui.stroke(view.centered(one + 2.0, one + 2.0), 0.0, 1.5, s.primary);
    }
    let mut foot = rect(x + 12.0, y + size + 12.0, w - 24.0, 40.0);
    let first = foot.cut_top(20.0);
    let size = match st.part {
        Some(part) if st.moved => format!("{:.0} \u{d7} {:.0}", part.w, part.h),
        _ => format!("{}, {}", p.x as i32 + st.origin.0, p.y as i32 + st.origin.1),
    };
    ui.text(first, &size, text::LABEL_LARGE, s.on_surface, Align::Start);
    ui.text(foot, &format!("#{r:02X}{g:02X}{b:02X}  (C copies)"), text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
}

fn floating(ui: &mut Ui, r: Rect) {
    ui.shadow(r, r.h / 2.0, 0.9);
    ui.fill(r, (r.h / 2.0).min(shape::XL), ui.s.surface_container);
    // A click on it must not go through to the picture.
    let info = Info { role: Role::Toolbar, label: "Tools", toggled: None, value: None };
    ui.interact(id(("snip-bar", r.w as i32)), r, Sense::CLICK, info);
}

/// Before anything is chosen.
fn start_bar(ui: &mut Ui, st: &mut State, display: Rect) {
    let s = ui.s;
    let hint = "Drag over a part, or click a window";
    let hint_w = ui.gfx.measure(hint, text::BODY_MEDIUM) + 24.0;
    let whole = ui.button_width("Whole screen", true);
    let r = rect(display.center().x - (hint_w + whole + 124.0) / 2.0, display.y + 24.0, hint_w + whole + 124.0, 56.0);
    floating(ui, r);
    let mut inner = r.inset_xy(12.0, 8.0);
    ui.text(inner.cut_left(hint_w), hint, text::BODY_MEDIUM, s.on_surface, Align::Center);
    let resp = ui.button(id("snip-whole"), inner.cut_left(whole), "Whole screen", Some(Icon::FULLSCREEN), Emphasis::Tonal);
    ui.hint(&resp, "Takes the display with the mouse");
    if resp.clicked {
        st.acts.push(Act::Whole);
    }
    inner.cut_left(8.0);
    let more = inner.cut_left(40.0);
    if ui.icon_button(id("snip-more"), more, Icon::MORE_HORIZ, "More", Emphasis::Plain, None).clicked {
        open_menu(st, point(more.x, more.bottom() + 12.0));
    }
    inner.cut_left(4.0);
    if ui.icon_button(id("snip-x"), inner.cut_left(40.0), Icon::CLOSE, "Cancel (Esc)", Emphasis::Plain, None).clicked {
        st.acts.push(Act::Cancel);
    }
}

fn open_menu(st: &mut State, at: Point) {
    let check = |on| if on { Icon::CHECK } else { Icon::CIRCLE };
    let p = &st.prefs;
    st.menu = Some(Menu {
        at,
        groups: vec![
            [3, 5, 10].map(|t| item(Icon::TIMER, format!("Take it in {t} seconds"), Act::Again(t))).into(),
            vec![
                item(check(p.quick), "Copy as soon as a part is chosen", Act::Quick),
                item(check(p.save), "Save what is copied, too", Act::SaveAlso),
                item(check(p.lens), "Magnifier", Act::Lens),
            ],
            vec![
                item(Icon::FOLDER_OPEN, "Open the folder", Act::Folder),
                item(Icon::PLAY_CIRCLE, "Record a video with Windows", Act::Record),
            ],
        ],
    });
}

fn tools(ui: &mut Ui, st: &mut State, part: Rect, display: Rect) {
    let s = ui.s;
    let copy_w = ui.button_width("Copy", true);
    let w = TOOLS.len() as f32 * 40.0 + 5.0 * 40.0 + copy_w + 16.0 + 4.0 * 13.0;
    let style = st.tool != Tool::Select;
    let h = if style { 104.0 } else { 56.0 };
    // Below the part, above it, or inside at the lower edge.
    let y = if part.bottom() + h + 24.0 < display.bottom() {
        part.bottom() + 12.0
    } else if part.y - h - 24.0 > display.y {
        part.y - h - 12.0
    } else {
        display.bottom() - h - 32.0
    };
    let x = (part.center().x - w / 2.0).min(display.right() - w - 12.0).max(display.x + 12.0);
    let r = rect(x, y, w, h);
    ui.shadow(r, shape::XL, 0.9);
    ui.fill(r, shape::XL, s.surface_container);
    let info = Info { role: Role::Toolbar, label: "Tools", toggled: None, value: None };
    ui.interact(id("snip-tools"), r, Sense::CLICK, info);
    let mut inner = r.inset_xy(8.0, 8.0);
    let mut row = inner.cut_top(40.0);
    let gap = |ui: &mut Ui, row: &mut Rect| {
        let line = row.cut_left(13.0);
        ui.fill(line.centered(1.0, 24.0), 0.0, s.outline_variant);
    };
    for (tool, icon, label) in TOOLS {
        let on = st.tool == tool;
        if ui.icon_button(id(("snip-tool", tool)), row.cut_left(40.0).centered(38.0, 38.0), icon, label, Emphasis::Plain, Some(on)).clicked
        {
            st.finish_text();
            st.tool = tool;
            ui.redraw();
        }
    }
    gap(ui, &mut row);
    for (icon, label, undo) in [(Icon::UNDO, "Undo (Ctrl Z)", true), (Icon::REDO, "Redo (Ctrl Y)", false)] {
        let can = !if undo { &st.marks } else { &st.undone }.is_empty();
        let at = row.cut_left(40.0).centered(38.0, 38.0);
        let clicked =
            ui.with_alpha(if can { 1.0 } else { 0.38 }, |ui| ui.icon_button(id(label), at, icon, label, Emphasis::Plain, None).clicked);
        if clicked && undo {
            st.undo();
        } else if clicked {
            st.marks.extend(st.undone.pop());
        }
    }
    gap(ui, &mut row);
    for (icon, label, act) in [(Icon::DOCUMENT_SCANNER, "Copy the text in it", Act::Read), (Icon::SAVE, "Save (Ctrl S)", Act::Save)] {
        if ui.icon_button(id(label), row.cut_left(40.0).centered(38.0, 38.0), icon, label, Emphasis::Plain, None).clicked {
            st.acts.push(act);
        }
    }
    let more = row.cut_left(40.0);
    if ui.icon_button(id("snip-more"), more.centered(38.0, 38.0), Icon::MORE_HORIZ, "More", Emphasis::Plain, None).clicked {
        open_menu(st, point(more.x, more.bottom() + 12.0));
    }
    gap(ui, &mut row);
    let resp = ui.button(id("snip-copy"), row.cut_left(copy_w), "Copy", Some(Icon::CONTENT_COPY), Emphasis::Filled);
    ui.hint(&resp, "Copy the picture (Ctrl C)");
    if resp.clicked {
        st.acts.push(Act::Copy);
    }
    if style {
        let mut row = inner.cut_bottom(40.0);
        row.cut_left(8.0);
        for (i, label) in NAMES.into_iter().enumerate() {
            let at = row.cut_left(34.0);
            let on = st.prefs.color == i;
            let resp = ui.interact(id(("snip-color", i)), at, Sense::CLICK, Info::toggle(Role::RadioButton, label, on));
            ui.hint(&resp, label);
            let size = ui.spring(
                resp.id,
                0,
                if on {
                    13.0
                } else if resp.hovered {
                    11.0
                } else {
                    10.0
                },
                motion::FAST_SPATIAL,
            );
            ui.circle(at.center(), size + 1.0, s.outline);
            ui.circle(at.center(), size, mark_color(i));
            if on {
                ui.icon(at, Icon::CHECK, 16.0, 1.0, if i == COLORS { mark_color(COLORS + 1) } else { mark_color(COLORS) });
            }
            if resp.clicked {
                st.prefs.color = i;
                if let Some(m) = st.marks.last_mut().filter(|_| st.writing) {
                    m.color = i;
                }
                ui.redraw();
            }
        }
        row.cut_left(16.0);
        row.cut_right(56.0);
        let track = row.centered(row.w, 16.0);
        if let Some(t) = ui.slider(id("snip-width"), track, (st.prefs.width - 1.0) / 19.0, "Width", None) {
            st.prefs.width = (1.0 + t * 19.0).round();
            let width = st.prefs.width * ui.scale;
            if let Some(m) = st.marks.last_mut().filter(|_| st.writing) {
                m.width = width;
            }
            ui.redraw();
        }
        ui.text(
            rect(row.right() + 8.0, row.y, 40.0, row.h),
            &format!("{:.0}", st.prefs.width),
            text::LABEL_LARGE,
            s.on_surface,
            Align::End,
        );
    }
}

fn keys(ui: &mut Ui, st: &mut State) {
    let typed = ui.take_text();
    if st.writing
        && let Some(m) = st.marks.last_mut()
    {
        if !typed.is_empty() {
            m.text.push_str(&typed);
            ui.redraw();
        }
        // Where the next letter goes.
        let style = text_style(m.width / ui.scale);
        let at = point(m.points[0].x / ui.scale, m.points[0].y / ui.scale);
        let end = at.x + ui.gfx.measure(&m.text, style);
        ui.fill(rect(end + 1.0, at.y + style.line * 0.1, 2.0, style.line * 0.8), 1.0, mark_color(m.color));
    }
    for k in std::mem::take(&mut ui.mem.keys) {
        let act = match (k.code, k.ctrl) {
            (VK_ESCAPE, _) if st.writing => {
                st.finish_text();
                None
            }
            (VK_RETURN, false) if st.writing => {
                st.finish_text();
                None
            }
            (VK_BACK, _) if st.writing => {
                st.marks.last_mut().map(|m| m.text.pop());
                None
            }
            (VK_ESCAPE, _) => Some(Act::Cancel),
            (VK_RETURN, _) | (VK_C, true) if st.part.is_some() => Some(Act::Copy),
            (VK_S, true) if st.part.is_some() => Some(Act::Save),
            (VK_A, true) => Some(Act::Whole),
            (VK_Z, true) => {
                st.undo();
                None
            }
            (VK_Y, true) => {
                st.marks.extend(st.undone.pop());
                None
            }
            (VK_C, false) if st.part.is_none() => {
                if let Some([r, g, b]) = ui.pointer().and_then(|p| st.pixel(scaled(p, ui.scale))) {
                    clipboard::set_text(&format!("#{r:02X}{g:02X}{b:02X}"));
                    st.notice.say(format!("Copied #{r:02X}{g:02X}{b:02X}."));
                }
                None
            }
            (VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN, wide) if !st.writing && st.part.is_some() => {
                // One pixel at a time. Shift moves the lower right corner instead.
                let step = if wide { 10.0 } else { 1.0 };
                let (dx, dy) = match k.code {
                    VK_LEFT => (-step, 0.0),
                    VK_RIGHT => (step, 0.0),
                    VK_UP => (0.0, -step),
                    _ => (0.0, step),
                };
                if let Some(p) = &mut st.part {
                    if k.shift {
                        (p.w, p.h) = ((p.w + dx).max(1.0), (p.h + dy).max(1.0));
                    } else {
                        (p.x, p.y) = (p.x + dx, p.y + dy);
                    }
                    let (w, h) = (st.shot.width as f32, st.shot.height as f32);
                    (p.w, p.h) = (p.w.min(w), p.h.min(h));
                    (p.x, p.y) = (p.x.clamp(0.0, w - p.w), p.y.clamp(0.0, h - p.h));
                }
                None
            }
            (code, false) if !st.writing && st.part.is_some() => {
                let tool = match code {
                    VK_V => Some(Tool::Select),
                    VK_P => Some(Tool::Pen),
                    VK_H => Some(Tool::Marker),
                    VK_L => Some(Tool::Line),
                    VK_A => Some(Tool::Arrow),
                    VK_R => Some(Tool::Box),
                    VK_E => Some(Tool::Ellipse),
                    VK_T => Some(Tool::Text),
                    VK_N => Some(Tool::Number),
                    VK_B => Some(Tool::Hide),
                    _ => None,
                };
                if let Some(tool) = tool {
                    st.tool = tool;
                }
                None
            }
            _ => continue,
        };
        st.acts.extend(act);
        ui.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_win_over_moving_and_far_away_is_a_new_part() {
        let part = rect(100.0, 100.0, 200.0, 100.0);
        assert!(grip(part, point(103.0, 150.0), 10.0) == Some(Grip::Edges(true, false, false, false)));
        assert!(grip(part, point(302.0, 198.0), 10.0) == Some(Grip::Edges(false, false, true, true)));
        assert!(grip(part, point(200.0, 150.0), 10.0) == Some(Grip::Move(point(200.0, 150.0))));
        assert!(grip(part, point(400.0, 150.0), 10.0).is_none());
        // Never both sides at once.
        assert!(grip(rect(0.0, 0.0, 4.0, 4.0), point(1.0, 3.0), 10.0) == Some(Grip::Edges(true, false, false, true)));
    }

    #[test]
    fn pixels_without_a_mark_are_exact() {
        let raw = [10, 20, 30, 255, 10, 20, 30, 255];
        assert_eq!(keep_pixels(&raw, vec![11, 20, 29, 255, 11, 25, 30, 255]), [10, 20, 30, 255, 11, 25, 30, 255]);
    }

    #[test]
    fn a_picture_never_replaces_a_file() {
        let folder = std::env::temp_dir().join(format!("monet snip {}", std::process::id()));
        let picture = Image { width: 2, height: 1, bgra: vec![1, 2, 3, 255, 4, 5, 6, 255] };
        for _ in 0..3 {
            deliver(&picture, false, Some(folder.clone())).unwrap();
        }
        let files: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().map(|f| f.path()).collect();
        assert_eq!(files.len(), 3);
        assert_eq!(image::load_file(&files[0], 10).unwrap(), picture);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
