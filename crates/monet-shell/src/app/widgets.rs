//! The windows of the widgets on the desktop. Each has its own, only as large as itself, so that everything beside it stays with
//! Explorer.

use std::time::{Duration, Instant};

use monet_material::{Spring, motion};
use monet_platform::{ground, rest};
use monet_ui::{Button, Event, Icon, Kind, Point, Window, point, rect};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::{
            DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::VK_ESCAPE,
            WindowsAndMessaging::{
                EDD_GET_DEVICE_INTERFACE_NAME, GetForegroundWindow, MONITORINFOF_PRIMARY, PostMessageW, RegisterWindowMessageW, WM_CLOSE,
            },
        },
    },
    core::{BOOL, PCWSTR, w},
};

use super::Shell;
use crate::{
    cards::{self, CardState, Handle},
    config::{Card, CardKind},
    cx::{Action, Panel, item},
    settings::Page,
};

/// How often a widget that has something new to show, but lies under other windows, looks whether it can be seen.
const LOOK: Duration = Duration::from_secs(2);

/// A display, with the part of it that no taskbar takes.
#[derive(Clone, Debug)]
struct Display {
    /// The name that Windows gives the monitor. Empty for the main one.
    id: String,
    work: RECT,
    scale: f32,
}

impl Display {
    /// Size in dp.
    fn room(&self) -> (f32, f32) {
        ((self.work.right - self.work.left) as f32 / self.scale, (self.work.bottom - self.work.top) as f32 / self.scale)
    }
}

pub struct CardWindow {
    id: u32,
    window: Window,
    state: CardState,
    display: Display,
    /// Where it is on its way to its cell, in pixels of the screen.
    glide: Option<[Spring; 2]>,
    /// Where the mouse holds it, in dp of the window.
    held: Option<Point>,
    /// It has something new to show, and nobody would see it.
    stale: bool,
}

/// All displays, the main one first.
fn displays() -> Vec<Display> {
    extern "system" fn add(monitor: HMONITOR, _: HDC, _: *mut RECT, list: LPARAM) -> BOOL {
        // SAFETY: `list` is the vector below, which outlives the enumeration. The names are terminated by zero.
        unsafe {
            let list = &mut *(list.0 as *mut Vec<Display>);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()).as_bool() {
                let (mut x, mut y) = (96, 96);
                let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
                let mut id = String::new();
                if info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY == 0 {
                    let mut device = DISPLAY_DEVICEW { cb: size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
                    let known = EnumDisplayDevicesW(PCWSTR(info.szDevice.as_ptr()), 0, &mut device, EDD_GET_DEVICE_INTERFACE_NAME);
                    let name = if known.as_bool() { &device.DeviceID[..] } else { &info.szDevice[..] };
                    id = String::from_utf16_lossy(&name[..name.iter().position(|c| *c == 0).unwrap_or(name.len())]);
                }
                list.push(Display { id, work: info.monitorInfo.rcWork, scale: x as f32 / 96.0 });
            }
        }
        BOOL(1)
    }
    let mut list: Vec<Display> = vec![];
    // SAFETY: see `add`.
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(add), LPARAM(&raw mut list as isize));
    }
    list.sort_by_key(|d| !d.id.is_empty());
    list
}

pub(super) fn display_count() -> usize {
    displays().len()
}

/// The part of a display that no taskbar takes. That of the main one when this is not connected.
pub(crate) fn work_of(id: &str) -> Option<RECT> {
    let all = displays();
    all.iter().find(|d| d.id == id).or(all.first()).map(|d| d.work)
}

/// The names that Windows gives the displays. That of the main one is empty.
pub(crate) fn display_ids() -> Vec<String> {
    displays().into_iter().map(|d| d.id).collect()
}

/// Where a card belongs, in pixels of the screen.
fn area(card: &Card, d: &Display) -> RECT {
    let (w, h) = cards::extent((card.w, card.h));
    let px = |v: f32| (v * d.scale).round() as i32;
    let (left, top) = (d.work.left + px(card.x), d.work.top + px(card.y));
    RECT { left, top, right: left + px(w), bottom: top + px(h) }
}

impl CardWindow {
    pub fn id(&self) -> isize {
        self.window.id()
    }

    /// Which of the configuration it shows.
    pub fn card(&self) -> u32 {
        self.id
    }

    pub fn window(&self) -> &Window {
        &self.window
    }

    pub fn window_mut(&mut self) -> &mut Window {
        &mut self.window
    }

    pub fn is_moving(&self) -> bool {
        self.glide.is_some()
    }
}

impl Shell {
    /// Brings the windows in line with the configuration and the displays.
    pub(super) fn update_cards(&mut self) {
        let wanted = &self.cx.config.desktop.cards;
        self.cards.retain(|c| wanted.iter().any(|w| w.id == c.id));
        if wanted.is_empty() {
            self.cx.arranging = false;
        }
        let displays = if wanted.is_empty() { vec![] } else { displays() };
        let mut new = vec![];
        for card in wanted {
            let known = self.cards.iter().position(|c| c.id == card.id);
            // A display that is not connected keeps its widgets for later.
            let Some(display) = displays.iter().find(|d| d.id == card.display).cloned() else {
                if let Some(i) = known {
                    self.cards.remove(i);
                }
                continue;
            };
            let at = area(card, &display);
            if let Some(c) = known.map(|i| &mut self.cards[i]) {
                c.display = display;
                if c.held.is_none() && c.glide.is_none() && c.window.area() != at {
                    c.window.set_area(at);
                }
                continue;
            }
            match Window::new(&self.gfx, Kind::Ground, w!("MonetCard"), cards::describe(card.kind).1, at) {
                Ok(window) => new.push(CardWindow {
                    id: card.id,
                    window,
                    state: CardState::default(),
                    display,
                    glide: None,
                    held: None,
                    stale: false,
                }),
                Err(error) => monet_recovery::log(&format!("no window for a widget: {error}")),
            }
        }
        let first = self.cards.len();
        self.cards.append(&mut new);
        for i in first..self.cards.len() {
            self.draw_card(i);
            let window = &self.cards[i].window;
            window.show(false);
            window.set_raised(self.cards_raised, ground::put_behind(window.hwnd(), self.cards_raised));
        }
        self.ground = (!self.cards.is_empty()).then(|| self.ground.take().unwrap_or_else(|| self.watch_ground()));
    }

    /// Starts, stops or informs the process with the icons, and hides or shows those of Explorer.
    pub(super) fn update_icons(&mut self) {
        // Without the watchdog nobody could bring back those of Explorer after a crash.
        let wanted = self.cx.config.desktop.icons.enabled && !self.cx.safe_mode && self.has_watchdog;
        if !wanted {
            self.stop_icons();
            if monet_recovery::icons::has_saved_state() {
                monet_recovery::icons::set_hidden(false);
            }
            return;
        }
        if !self.icons.runs() {
            self.icons.start();
        } else if let Some(window) = self.icons.id().and_then(ground::icons_of) {
            // SAFETY: a constant name; posting fails harmlessly.
            let _ = unsafe { PostMessageW(Some(window), RegisterWindowMessageW(w!("MonetIconsReload")), WPARAM(0), LPARAM(0)) };
        }
        // Not when it ended too often. Again each time, because an Explorer that was started again shows its own.
        monet_recovery::icons::set_hidden(self.icons.runs());
    }

    /// It ends in its own time, because it may be copying.
    pub(super) fn stop_icons(&mut self) {
        let Some(mut child) = self.icons.release() else { return };
        match ground::icons_of(child.id()) {
            // SAFETY: posting fails harmlessly.
            Some(window) => _ = unsafe { PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0)) },
            // It has no window yet, so it has done nothing either.
            None => _ = child.kill(),
        }
    }

    /// Windows has changed the order of the windows.
    pub(super) fn ground_changed(&mut self) {
        let Some(first) = self.cards.first() else { return };
        let raised = if self.cards_raised { ground::is_desktop_in_front() } else { ground::is_under_desktop(first.window.hwnd()) };
        if raised != self.cards_raised {
            self.cards_raised = raised;
            self.cards.iter().for_each(|c| c.window.set_raised(raised, ground::put_behind(c.window.hwnd(), raised)));
        }
        self.look_at_stale_cards();
    }

    fn look_at_stale_cards(&mut self) {
        for c in self.cards.iter_mut().filter(|c| c.stale) {
            if !rest::is_covered(c.window.area()) {
                c.stale = false;
                c.window.dirty = true;
            }
        }
        self.card_check = self.cards.iter().any(|c| c.stale).then(|| Instant::now() + LOOK);
    }

    pub(super) fn draw_card(&mut self, i: usize) {
        let since = Instant::now();
        let (motion, scheme) = (self.motion(), self.cx.scheme.clone());
        let arranging = self.cx.arranging;
        let c = &mut self.cards[i];
        if c.window.is_visible() && rest::is_covered(c.window.area()) {
            // The clock would otherwise be drawn all day under the work.
            (c.stale, c.window.dirty, c.window.mem.wake) = (true, false, None);
            self.card_check.get_or_insert(since + LOOK);
            return;
        }
        let Some(mut card) = self.cx.config.desktop.cards.iter().find(|w| w.id == c.id).cloned() else { return };
        let before = card.clone();
        let (cx, state) = (&mut self.cx, &mut c.state);
        let mut handle = None;
        let result = c.window.draw(&self.gfx, &scheme, motion, |ui| {
            let r = ui.bounds;
            ui.without_input(arranging, |ui| cards::draw(ui, cx, &mut card, state, r));
            if arranging {
                handle = cards::arrange(ui, card.kind, r);
            }
        });
        if card != before
            && let Some(place) = self.cx.config.desktop.cards.iter_mut().find(|w| w.id == card.id)
        {
            *place = card;
            // Only tasks change here. Not saved with each letter.
            self.tasks_at = Some(since + Duration::from_secs(1));
        }
        self.traced("widget", since);
        self.check(result);
        if let Some(handle) = handle {
            self.arrange_card(i, handle);
        }
    }

    fn arrange_card(&mut self, i: usize, handle: Handle) {
        let c = &mut self.cards[i];
        let (id, scale) = (c.id, c.display.scale);
        let at = c.window.area();
        match handle {
            Handle::Remove => self.cx.act(Action::RemoveCard(id)),
            Handle::Move(p) => {
                let from = *c.held.get_or_insert(p);
                let (dx, dy) = (((p.x - from.x) * scale).round() as i32, ((p.y - from.y) * scale).round() as i32);
                if (dx, dy) != (0, 0) {
                    c.glide = None;
                    c.window.set_area(RECT { left: at.left + dx, top: at.top + dy, right: at.right + dx, bottom: at.bottom + dy });
                }
            }
            Handle::Resize(p) => {
                c.held.get_or_insert(p);
                let Some(card) = self.cx.config.desktop.cards.iter_mut().find(|w| w.id == id) else { return };
                let size = cards::clamp(card.kind, cards::cells(p.x + 8.0, p.y + 8.0));
                if size != (card.w, card.h) {
                    (card.w, card.h) = size;
                    let (w, h) = cards::extent(size);
                    let px = |v: f32| (v * scale).round() as i32;
                    c.window.set_area(RECT { right: at.left + px(w), bottom: at.top + px(h), ..at });
                }
            }
            Handle::LetGo => self.settle_card(i),
        }
    }

    /// Puts a card that was let go into the nearest free cells, on the display where most of it is.
    fn settle_card(&mut self, i: usize) {
        let c = &mut self.cards[i];
        c.held = None;
        let (id, at) = (c.id, c.window.area());
        let middle = ((at.left + at.right) / 2, (at.top + at.bottom) / 2);
        let on = |d: &&Display| {
            let r = d.work;
            (r.left..r.right).contains(&middle.0) && (r.top..r.bottom).contains(&middle.1)
        };
        let display = displays().iter().find(on).cloned().unwrap_or_else(|| c.display.clone());
        c.display = display.clone();
        let wanted = &mut self.cx.config.desktop.cards;
        let Some(size) = wanted.iter().find(|w| w.id == id).map(|w| cards::extent((w.w, w.h))) else { return };
        let taken: Vec<_> = wanted
            .iter()
            .filter(|w| w.id != id && w.display == display.id)
            .map(|w| {
                let (width, height) = cards::extent((w.w, w.h));
                rect(w.x, w.y, width, height)
            })
            .collect();
        let from = point((at.left - display.work.left) as f32 / display.scale, (at.top - display.work.top) as f32 / display.scale);
        let to = cards::find_place(&taken, size, from, display.room());
        if let Some(card) = wanted.iter_mut().find(|w| w.id == id) {
            (card.x, card.y, card.display) = (to.x, to.y, display.id.clone());
            let goal = area(card, &display);
            let mut glide = [Spring::at(at.left as f32), Spring::at(at.top as f32)];
            glide[0].retarget(goal.left as f32);
            glide[1].retarget(goal.top as f32);
            self.cards[i].glide = (!self.cx.config.appearance.reduced_motion).then_some(glide);
        }
        self.cx.act(Action::ConfigChanged);
    }

    /// Moves the cards that are on their way.
    pub(super) fn step_cards(&mut self, dt: f32) {
        let speed = self.cx.config.appearance.animation_speed;
        for c in &mut self.cards {
            let Some(glide) = &mut c.glide else { continue };
            glide.iter_mut().for_each(|s| s.step(motion::DEFAULT_SPATIAL, dt * speed));
            let at = c.window.area();
            let (left, top) = (glide[0].value.round() as i32, glide[1].value.round() as i32);
            if glide.iter().all(Spring::is_settled) {
                c.glide = None;
            }
            c.window.set_area(RECT { left, top, right: left + at.right - at.left, bottom: top + at.bottom - at.top });
        }
    }

    pub(super) fn card_event(&mut self, i: usize, event: Event) {
        match event {
            Event::System { .. } | Event::Close => {}
            Event::Activated(false) if self.cx.arranging => {
                // SAFETY: plain query.
                let now = unsafe { GetForegroundWindow() };
                self.cards[i].window.input(event);
                if !now.is_invalid() && !ground::is_ground(now) && !self.is_own(now) {
                    self.set_arranging(false);
                }
            }
            Event::Key(key) if self.cx.arranging && key.code == VK_ESCAPE => self.set_arranging(false),
            Event::PointerDown(Button::Right, _) => {}
            Event::PointerUp(Button::Right, at) => {
                let id = self.cards[i].id;
                let (label, icon) = if self.cx.arranging { ("Done", Icon::CHECK) } else { ("Arrange widgets", Icon::DRAG_INDICATOR) };
                let menu = vec![
                    vec![
                        item(icon, label, Action::ArrangeCards(!self.cx.arranging)),
                        item(Icon::ADD, "Add widgets", Action::Settings(Page::Desktop)),
                    ],
                    vec![item(Icon::DELETE, "Remove this widget", Action::RemoveCard(id))],
                ];
                self.cx.act(Action::Toggle(Panel::Menu(menu), rect(at.x, at.y, 0.0, 0.0)));
            }
            event => {
                let window = &mut self.cards[i].window;
                window.input(event);
                if window.mem.has_action() {
                    self.draw_card(i);
                }
            }
        }
    }

    /// The settings or a menu of the widgets, which belong to arranging them.
    fn is_own(&self, window: HWND) -> bool {
        let id = window.0 as isize;
        self.settings.as_ref().is_some_and(|s| s.0.id() == id) || self.panel.as_ref().is_some_and(|p| p.window.id() == id)
    }

    pub(super) fn set_arranging(&mut self, on: bool) {
        self.cx.arranging = on && !self.cards.is_empty();
        if !on {
            // Let go by losing the mouse, for example to a dialog of Windows.
            for i in 0..self.cards.len() {
                if self.cards[i].held.is_some() {
                    self.settle_card(i);
                }
            }
        }
        self.redraw_all();
        if self.cx.arranging {
            self.show_notice(
                Icon::WIDGETS,
                "Arrange widgets".into(),
                "Drag them, or the corner for the size. Esc or a click beside them ends it".into(),
            );
        }
    }

    pub(super) fn add_card(&mut self, kind: CardKind) {
        let displays = displays();
        let Some(display) = displays.first() else { return };
        let desktop = &mut self.cx.config.desktop;
        let (w, h) = cards::sizes(kind)[2];
        let taken: Vec<_> = desktop
            .cards
            .iter()
            .filter(|c| c.display == display.id)
            .map(|c| {
                let (width, height) = cards::extent((c.w, c.h));
                rect(c.x, c.y, width, height)
            })
            .collect();
        let size = cards::extent((w, h));
        let room = display.room();
        // From the upper right corner on, because icons begin at the left.
        let at = cards::find_place(&taken, size, point(room.0 - size.0 - cards::EDGE, cards::EDGE), room);
        let id = desktop.cards.iter().map(|c| c.id).max().unwrap_or(0) + 1;
        let tasks = if kind == CardKind::Tasks {
            let parked = std::mem::take(&mut desktop.parked).into_iter().flat_map(|p| p.tasks);
            std::mem::take(&mut desktop.kept_tasks).into_iter().chain(parked).collect()
        } else {
            vec![]
        };
        desktop.cards.push(Card { id, kind, display: display.id.clone(), x: at.x, y: at.y, w, h, tasks });
        self.config_changed();
    }

    pub(super) fn remove_card(&mut self, id: u32) {
        let desktop = &mut self.cx.config.desktop;
        if let Some(i) = desktop.cards.iter().position(|c| c.id == id) {
            // The list comes back with the next widget for tasks.
            let mut card = desktop.cards.remove(i);
            desktop.kept_tasks.append(&mut card.tasks);
            self.config_changed();
        }
    }

    /// Where a widget is on the screen, its display without taskbars, and the scale of that. For what opens from it.
    pub(super) fn card_anchor(&self, source: isize) -> Option<(RECT, RECT, f32)> {
        self.cards.iter().find(|c| c.window.id() == source).map(|c| (c.window.area(), c.display.work, c.display.scale))
    }
}
