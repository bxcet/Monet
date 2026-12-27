//! What the programs with a window of their own have in common: the window, its colours, its loop, its title bar and menus.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use monet_material::{Scheme, motion, shape, text};
use monet_platform::Wake;
use monet_ui::{Align, App, Emphasis, Event, Gfx, Icon, Info, Kind, Motion, Next, Point, Rect, Role, Sense, Ui, Window, id, rect};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
        UI::{
            HiDpi::GetDpiForSystem,
            Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_UP},
            Shell::SetCurrentProcessExplicitAppUserModelID,
            WindowsAndMessaging::*,
        },
    },
    core::{HSTRING, PCWSTR},
};

use crate::{app::spec, config::Config, programs::Program};

const WM_WAKE: u32 = WM_APP + 1;

/// The content of such a window.
pub trait View: 'static {
    fn draw(&mut self, ui: &mut Ui, win: &mut Win);
    /// Something that called [`Wake`] has news. Also after the graphics device was lost, with `lost`: pictures have to be uploaded again.
    fn news(&mut self, gfx: &Gfx, lost: bool);
    /// The window can be seen, or not any more. `front` is whether it has the keyboard.
    fn shown(&mut self, _visible: bool, _front: bool) {}
    /// Another start of the program passes a number on.
    fn told(&mut self, _what: usize) {}
    fn end(&mut self) {}
}

/// What a view can ask of its window.
#[derive(Default)]
pub struct Win {
    pub close: bool,
    pub minimise: bool,
    pub maximise: bool,
}

struct Apart<V> {
    window: Window,
    gfx: Gfx,
    scheme: Scheme,
    config: Config,
    view: V,
    pending: Arc<AtomicBool>,
    win: Win,
    front: bool,
    shown: (bool, bool),
    trim_at: Option<Instant>,
    told: u32,
}

fn told_message() -> u32 {
    // SAFETY: a constant name.
    unsafe { RegisterWindowMessageW(windows::core::w!("MonetApart")) }
}

/// Runs the program, or brings the one that runs to the front and passes `tell` on.
pub fn run<V: View>(program: &Program, class: PCWSTR, size: (f32, f32), tell: usize, make: impl FnOnce(Wake, isize) -> V) {
    // SAFETY: plain calls with static strings.
    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(program.id));
        if let Ok(window) = FindWindowW(class, PCWSTR::null()) {
            if IsIconic(window).as_bool() {
                let _ = ShowWindow(window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(window);
            let _ = PostMessageW(Some(window), told_message(), WPARAM(tell), LPARAM(0));
            return;
        }
    }
    match Apart::new(program, class, size, make) {
        Ok(mut apart) => {
            apart.view.told(tell);
            monet_ui::run(apart);
        }
        Err(error) => monet_recovery::log(&format!("{}: {error}", program.name)),
    }
}

/// In the middle of the display with the mouse, and no larger than there is room.
fn place((w, h): (f32, f32)) -> RECT {
    // SAFETY: plain queries with live pointers.
    unsafe {
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromPoint(at, MONITOR_DEFAULTTONEAREST), &mut info);
        let (r, scale) = (info.rcWork, GetDpiForSystem() as f32 / 96.0);
        let w = ((w * scale) as i32).min(r.right - r.left - 40);
        let h = ((h * scale) as i32).min(r.bottom - r.top - 40);
        let (x, y) = ((r.left + r.right - w) / 2, (r.top + r.bottom - h) / 2);
        RECT { left: x, top: y, right: x + w, bottom: y + h }
    }
}

impl<V: View> Apart<V> {
    fn new(program: &Program, class: PCWSTR, size: (f32, f32), make: impl FnOnce(Wake, isize) -> V) -> windows::core::Result<Self> {
        let gfx = Gfx::new(false)?;
        let mut window = Window::new(&gfx, Kind::App, class, program.name, place(size))?;
        program.dress(&mut window);
        let pending = Arc::new(AtomicBool::new(false));
        let (flag, hwnd) = (pending.clone(), window.id());
        let wake: Wake = Arc::new(move || {
            if !flag.swap(true, Ordering::AcqRel) {
                // SAFETY: posting to a window that is gone fails harmlessly.
                let _ = unsafe { PostMessageW(Some(HWND(hwnd as _)), WM_WAKE, WPARAM(0), LPARAM(0)) };
            }
        });
        let config = Config::load();
        let scheme = Scheme::new(spec(&config, None));
        let mut apart = Self {
            view: make(wake, window.id()),
            window,
            gfx,
            scheme,
            config,
            pending,
            win: Win::default(),
            front: true,
            shown: (true, true),
            trim_at: None,
            told: told_message(),
        };
        apart.retheme();
        apart.draw();
        apart.window.show(true);
        Ok(apart)
    }

    /// The colours of the wallpaper come from the picture, which takes a moment to read.
    fn retheme(&mut self) {
        let seed = self.config.appearance.wallpaper_color.then(|| crate::wallpaper::current_seed(&self.config.wallpaper)).flatten();
        self.scheme = Scheme::new(spec(&self.config, seed));
        self.window.set_frame_color(self.scheme.outline_variant.to_rgb(), self.scheme.dark);
        self.window.dirty = true;
    }

    fn draw(&mut self) {
        let a = &self.config.appearance;
        let motion = Motion { speed: a.animation_speed, reduced: a.reduced_motion };
        let (view, win) = (&mut self.view, &mut self.win);
        let result = self.window.draw(&self.gfx, &self.scheme, motion, |ui| {
            view.draw(ui, win);
            ui.hints();
        });
        if result.is_err()
            && self.gfx.is_lost()
            && let Ok(gfx) = Gfx::new(false)
        {
            self.gfx = gfx;
            self.view.news(&self.gfx, true);
            let _ = self.window.attach(&self.gfx);
        }
        // SAFETY: plain calls on a window of this thread.
        unsafe {
            let window = self.window.hwnd();
            if std::mem::take(&mut self.win.minimise) {
                let _ = ShowWindow(window, SW_MINIMIZE);
            }
            if std::mem::take(&mut self.win.maximise) {
                let _ = ShowWindow(window, if IsZoomed(window).as_bool() { SW_RESTORE } else { SW_MAXIMIZE });
            }
        }
    }
}

impl<V: View> App for Apart<V> {
    fn event(&mut self, _: isize, event: Event) {
        match event {
            Event::Close => self.win.close = true,
            Event::System { msg: WM_ENDSESSION, wparam, .. } if wparam != 0 => self.view.end(),
            Event::System { msg: WM_WAKE, .. } => {
                self.pending.store(false, Ordering::Release);
                self.view.news(&self.gfx, false);
                self.window.dirty = true;
            }
            Event::System { msg: WM_SETTINGCHANGE, .. } => {
                self.config = Config::load();
                self.retheme();
            }
            Event::System { msg, wparam, .. } if msg == self.told => {
                self.view.told(wparam);
                self.window.dirty = true;
            }
            Event::System { .. } => {}
            event => {
                if let Event::Activated(on) = event {
                    self.front = on;
                    // The colours may have been changed in the shell meanwhile.
                    let config = if on { Config::load() } else { self.config.clone() };
                    if config != self.config {
                        self.config = config;
                        self.retheme();
                    }
                }
                self.window.input(event);
                if self.window.mem.has_action() {
                    self.draw();
                }
            }
        }
    }

    fn frame(&mut self) -> Next {
        if self.win.close {
            self.window.hide();
            self.view.end();
            return Next::Quit;
        }
        let now = Instant::now();
        let visible = self.window.is_visible();
        if self.shown != (visible, self.front) {
            self.shown = (visible, self.front);
            self.view.shown(visible, self.front);
        }
        if visible && (self.window.dirty || self.window.mem.wake.is_some_and(|t| t <= now)) {
            self.draw();
            self.trim_at = Some(now + Duration::from_secs(5));
        }
        if self.trim_at.is_some_and(|t| t <= now) {
            self.trim_at = None;
            self.gfx.trim();
        }
        if visible && self.window.dirty {
            return Next::Animate;
        }
        Next::Wait([self.trim_at, self.window.mem.wake.filter(|_| visible)].into_iter().flatten().min())
    }
}

/// The three buttons at the right of a bar at the top, which also moves the window.
pub fn title_bar(ui: &mut Ui, win: &mut Win, bar: &mut Rect) {
    ui.caption(rect(bar.x, ui.bounds.y, bar.w, bar.bottom() - ui.bounds.y));
    bar.cut_right(8.0);
    for (icon, label, on) in [
        (Icon::CLOSE, "Close", &mut win.close),
        (Icon::CROP_SQUARE, "Maximise", &mut win.maximise),
        (Icon::REMOVE, "Minimise", &mut win.minimise),
    ] {
        let at = bar.cut_right(40.0).centered(36.0, 36.0);
        *on |= ui.icon_button(id(("window", label)), at, icon, label, Emphasis::Plain, None).clicked;
    }
    bar.cut_right(8.0);
}

/// A destination at the left side.
pub fn rail_item(ui: &mut Ui, r: Rect, icon: Icon, label: &str, on: bool) -> bool {
    let s = ui.s;
    let resp = ui.interact(id(("rail", label)), r, Sense::CLICK, Info::toggle(Role::Tab, label, on));
    let t = ui.spring(resp.id, 0, f32::from(u8::from(on)), motion::FAST_EFFECTS);
    ui.fill(r, r.h / 2.0, s.secondary_container.alpha(t));
    ui.state_layer(&resp, r, r.h / 2.0, s.on_surface);
    let color = if on { s.on_secondary_container } else { s.on_surface_variant };
    let mut inner = r.inset_xy(16.0, 0.0);
    ui.icon(inner.cut_left(24.0), icon, 22.0, t, color);
    inner.cut_left(12.0);
    ui.text(inner, label, if on { text::LABEL_LARGE.emphasized() } else { text::LABEL_LARGE }, color, Align::Start);
    resp.clicked
}

pub struct Item<A> {
    pub icon: Icon,
    pub label: String,
    pub act: A,
}

pub fn item<A>(icon: Icon, label: impl Into<String>, act: A) -> Item<A> {
    Item { icon, label: label.into(), act }
}

pub struct Menu<A> {
    pub at: Point,
    pub groups: Vec<Vec<Item<A>>>,
}

/// Draws an open menu over everything, and closes it when something was chosen or it was left. Call it last.
pub fn menu<A>(ui: &mut Ui, open: &mut Option<Menu<A>>) -> Option<A> {
    let Some(mut menu) = open.take() else {
        ui.snap(id("apart-menu"), 0, 0.0);
        return None;
    };
    let s = ui.s;
    menu.groups.retain(|g| !g.is_empty());
    let rows: usize = menu.groups.iter().map(Vec::len).sum();
    let lines = menu.groups.len().saturating_sub(1) as f32 * 9.0 + 16.0;
    let line = ((ui.bounds.h - 16.0 - lines) / rows.max(1) as f32).clamp(24.0, 40.0);
    let widest = menu.groups.iter().flatten().map(|i| ui.gfx.measure(&i.label, text::LABEL_LARGE)).fold(0.0, f32::max);
    let (w, h) = ((widest + 76.0).clamp(200.0, 380.0), rows as f32 * line + lines);
    let shade = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    let outside = ui.interact(id("apart-menu-shade"), ui.bounds, Sense::CLICK, shade);
    let b = ui.bounds.inset(8.0);
    let r = rect(menu.at.x.min(b.right() - w).max(b.x), menu.at.y.min(b.bottom() - h).max(b.y), w, h);
    let t = ui.spring_from(id("apart-menu"), 0, 0.0, 1.0, motion::FAST_EFFECTS);
    let mut chosen = None;
    ui.with_alpha(t, |ui| {
        ui.shadow(r, shape::L, 0.9);
        ui.fill(r, shape::L, s.surface_container_high);
        let mut area = r.inset(8.0);
        for (g, group) in menu.groups.iter().enumerate() {
            if g > 0 {
                let line = area.cut_top(9.0);
                ui.fill(line.centered(line.w - 16.0, 1.0), 0.0, s.outline_variant);
            }
            for (i, m) in group.iter().enumerate() {
                let row = area.cut_top(line);
                let info = Info { role: Role::MenuItem, label: &m.label, toggled: None, value: None };
                let resp = ui.interact(id(("apart-menu", g, i)), row, Sense::CLICK, info);
                ui.state_layer(&resp, row, shape::M, s.on_surface);
                let mut inner = row.inset_xy(12.0, 0.0);
                ui.icon(inner.cut_left(20.0), m.icon, 20.0, f32::from(u8::from(m.icon != Icon::CIRCLE)), s.on_surface_variant);
                inner.cut_left(12.0);
                ui.text(inner, &m.label, text::LABEL_LARGE, s.on_surface, Align::Start);
                if resp.clicked {
                    chosen = Some((g, i));
                }
            }
        }
    });
    for (key, back) in [(VK_DOWN, false), (VK_UP, true)] {
        if ui.take_key(key) {
            ui.focus_next(back);
        }
    }
    if let Some((g, i)) = chosen {
        ui.mem.focus = 0;
        ui.redraw();
        return Some(menu.groups.swap_remove(g).swap_remove(i).act);
    }
    if outside.clicked || outside.right_clicked || ui.take_key(VK_ESCAPE) {
        ui.mem.focus = 0;
        ui.redraw();
    } else {
        *open = Some(menu);
    }
    None
}

/// A short message at the lower edge that goes away by itself.
#[derive(Default)]
pub struct Notice {
    text: String,
    until: Option<Instant>,
}

impl Notice {
    pub fn say(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.until = Some(Instant::now() + Duration::from_secs(6));
    }

    pub fn draw(&mut self, ui: &mut Ui) {
        let left = self.until.map(|t| t.saturating_duration_since(Instant::now())).filter(|t| !t.is_zero());
        let t = ui.spring(id("notice"), 0, f32::from(u8::from(left.is_some())), motion::FAST_EFFECTS);
        if let Some(left) = left {
            ui.wake_after(left);
        }
        if t < 0.01 {
            return;
        }
        let s = ui.s;
        let w = (ui.gfx.measure(&self.text, text::BODY_MEDIUM) + 48.0).min(ui.bounds.w - 48.0);
        let h = ui.paragraph_height(w - 40.0, &self.text, text::BODY_MEDIUM, 3) + 28.0;
        let r = rect(ui.bounds.center().x - w / 2.0, ui.bounds.bottom() - 24.0 - h, w, h);
        ui.with_alpha(t, |ui| {
            ui.shadow(r, shape::M, 0.8);
            ui.fill(r, shape::M, s.inverse_surface);
            ui.paragraph(r.inset_xy(20.0, 14.0), &self.text, text::BODY_MEDIUM, s.inverse_on_surface, Align::Center, 3);
        });
    }
}
