//! The app switcher: all open windows as live pictures, the one used last first.
//!
//! With Alt + Tab it follows the keys that the hook in `keys.rs` takes, and never has the focus. Opened with a command it
//! stays open, has the focus and can be searched.

use std::time::Instant;

use monet_material::{motion, shape, text};
use monet_platform::{
    icons::IconSource,
    windows_list::{OpenWindow, WindowList},
};
use monet_ui::{Align, Icon, Info, Rect, Role, Sense, Ui, Window, id, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP};

use crate::{
    cx::{Action, Cx},
    keys,
    preview::Pictures,
};

const PAD: f32 = 20.0;
const GAP: f32 = 12.0;
const INSET: f32 = 8.0;
const HEAD: f32 = 36.0;
const SEARCH: f32 = 60.0;
const NARROWEST: f32 = 140.0;
const SMALLEST: f32 = 50.0;

pub struct Switcher {
    /// Before the window, which has to be there when they are given back.
    pictures: Pictures,
    pub window: Window,
    /// Those that match the search.
    shown: Vec<OpenWindow>,
    /// All windows as they were used when the switcher opened. Nothing moves while somebody chooses.
    order: Vec<isize>,
    selected: isize,
    places: Vec<Rect>,
    /// Until then it is invisible, so that a short press only switches.
    pub shows_at: Option<Instant>,
    /// Stays open without Alt.
    pub stays: bool,
    query: String,
}

/// All windows, the one used last first.
fn in_order(list: &WindowList) -> Vec<OpenWindow> {
    let mut windows = list.windows.clone();
    let rank = |w: &OpenWindow| list.recent.iter().position(|r| *r == w.hwnd).unwrap_or(usize::MAX);
    windows.sort_by_key(rank);
    windows
}

/// Where the choice begins: on the window before the one in front.
fn first(windows: &[OpenWindow], foreground: Option<isize>, back: bool) -> Option<isize> {
    let in_front = windows.first().is_some_and(|w| foreground == Some(w.hwnd));
    let i = if back { windows.len().checked_sub(1)? } else { usize::from(in_front && windows.len() > 1) };
    Some(windows.get(i)?.hwnd)
}

/// Rows of cards with the same height, each row in the middle. Returns the places and the size of all.
fn arrange(widths: &[f32], height: f32, room: f32) -> (Vec<Rect>, (f32, f32)) {
    let mut rows: Vec<(f32, Vec<f32>)> = vec![];
    for w in widths.iter().map(|w| w.min(room)) {
        match rows.last_mut() {
            Some((used, row)) if *used + GAP + w <= room => {
                *used += GAP + w;
                row.push(w);
            }
            _ => rows.push((w, vec![w])),
        }
    }
    let width = rows.iter().map(|r| r.0).fold(0.0, f32::max);
    let mut places = Vec::with_capacity(widths.len());
    for (i, (used, row)) in rows.iter().enumerate() {
        let mut x = (width - used) / 2.0;
        for w in row {
            places.push(rect(x, i as f32 * (height + GAP), *w, height));
            x += w + GAP;
        }
    }
    (places, (width, rows.len() as f32 * (height + GAP) - GAP))
}

/// The card above or below that lies closest.
fn neighbour(places: &[Rect], from: usize, down: bool) -> usize {
    let at = places[from];
    let step = |r: &Rect| if down { r.y - at.y } else { at.y - r.y };
    let Some(row) = places.iter().map(step).filter(|d| *d > 1.0).min_by(f32::total_cmp) else { return from };
    let far = |r: &Rect| (r.center().x - at.center().x).abs();
    let near = places.iter().enumerate().filter(|(_, r)| (step(r) - row).abs() < 1.0).min_by(|a, b| far(a.1).total_cmp(&far(b.1)));
    near.map_or(from, |n| n.0)
}

impl Switcher {
    /// `None` when there is nothing to switch to.
    pub fn new(window: Window, list: &WindowList, back: bool, stays: bool, shows_at: Instant) -> Option<Self> {
        let shown = in_order(list);
        let selected = first(&shown, list.foreground, back)?;
        Some(Self {
            pictures: Pictures::default(),
            window,
            order: shown.iter().map(|w| w.hwnd).collect(),
            shown,
            selected,
            places: vec![],
            shows_at: Some(shows_at),
            stays,
            query: String::new(),
        })
    }

    pub fn selected(&self) -> isize {
        self.selected
    }

    fn index(&self) -> usize {
        self.shown.iter().position(|w| w.hwnd == self.selected).unwrap_or(0)
    }

    pub fn go(&mut self, command: usize) {
        let (i, n) = (self.index(), self.shown.len());
        if n == 0 {
            return;
        }
        let to = match command {
            keys::NEXT | keys::RIGHT => (i + 1) % n,
            keys::PREVIOUS | keys::LEFT => (i + n - 1) % n,
            keys::UP | keys::DOWN if self.places.len() == n => neighbour(&self.places, i, command == keys::DOWN),
            _ => i,
        };
        self.selected = self.shown[to].hwnd;
        self.window.dirty = true;
    }

    /// Takes over the open windows and the search.
    pub fn refresh(&mut self, cx: &Cx) {
        let query = self.query.trim().to_lowercase();
        let before = (self.index(), self.selected);
        let mut all = in_order(&cx.windows);
        all.retain(|w| {
            let app = cx.groups.iter().find(|g| g.windows.iter().any(|o| o.hwnd == w.hwnd)).map(|g| g.name.to_lowercase());
            query.is_empty() || w.title.to_lowercase().contains(&query) || app.is_some_and(|a| a.contains(&query))
        });
        all.sort_by_key(|w| self.order.iter().position(|o| *o == w.hwnd).unwrap_or(usize::MAX));
        self.shown = all;
        // The chosen one is gone: the one that took its place.
        if !self.shown.iter().any(|w| w.hwnd == before.1)
            // After a search the best place to begin is the first one.
            && let Some(w) = self.shown.get(if query.is_empty() { before.0.min(self.shown.len().saturating_sub(1)) } else { 0 })
        {
            self.selected = w.hwnd;
        }
        if self.pictures.follow(self.window.id(), &self.shown) {
            self.window.mem.ignore_presses(std::time::Duration::from_millis(crate::app::double_click_time()));
        }
    }

    /// Size of the window in dp. Pictures get smaller until all fit.
    pub fn layout(&mut self, picture: f32, room: (f32, f32)) -> (f32, f32) {
        let top = if self.stays { SEARCH } else { 0.0 };
        let mut height = picture;
        loop {
            let width = |i: usize| {
                let (w, h) = self.pictures.size(i).unwrap_or((16, 10));
                let shape = (w as f32 / h.max(1) as f32).clamp(0.6, 2.4);
                (height * shape).max(NARROWEST) + 2.0 * INSET
            };
            let widths: Vec<f32> = (0..self.shown.len()).map(width).collect();
            let (places, size) = arrange(&widths, height + HEAD + INSET, room.0 - 2.0 * PAD);
            let all = size.1.max(0.0) + 2.0 * PAD + top;
            if all <= room.1 || height <= SMALLEST {
                self.places = places.iter().map(|r| r.translate(PAD, PAD + top)).collect();
                let least = if self.stays { 480.0 } else { 0.0 };
                let shift = ((least - size.0 - 2.0 * PAD) / 2.0).max(0.0);
                self.places.iter_mut().for_each(|r| r.x += shift);
                // More than fit even as small as this: the row of the chosen one has to be there.
                let hidden = self.places.get(self.index()).map_or(0.0, |r| (r.bottom() + PAD - room.1).max(0.0));
                self.places.iter_mut().for_each(|r| r.y -= hidden);
                let empty = if self.shown.is_empty() { 80.0 } else { 0.0 };
                return ((size.0 + 2.0 * PAD).max(least), all.min(room.1) + empty);
            }
            height *= 0.9;
        }
    }

    pub fn place_pictures(&mut self, alpha: f32) {
        let places = &self.places;
        self.pictures.place(self.window.scale(), alpha, |i| places.get(i).map_or(rect(0.0, 0.0, 0.0, 0.0), picture_area));
    }
}

fn picture_area(card: &Rect) -> Rect {
    rect(card.x + INSET, card.y + HEAD, card.w - 2.0 * INSET, card.h - HEAD - INSET)
}

/// Returns the opacity of the whole window.
pub fn draw(ui: &mut Ui, cx: &mut Cx, sw: Parts) -> f32 {
    let Parts { shown, selected, places, stays, query } = sw;
    let s = ui.s;
    let alpha = ui.spring_from(id("switcher"), 0, 0.0, 1.0, motion::DEFAULT_EFFECTS);
    ui.with_alpha(alpha, |ui| {
        let all = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
        let wheel = ui.interact(id("switcher-back"), ui.bounds, Sense::WHEEL, all).wheel;
        if wheel != 0.0 {
            cx.act(Action::Switch(if wheel < 0.0 { keys::NEXT } else { keys::PREVIOUS }));
        }
        ui.fill(ui.bounds, shape::XL, s.surface_container);
        ui.stroke(ui.bounds.inset(0.5), shape::XL, 1.0, s.outline_variant);
        if stays {
            if ui.mem.keys.iter().any(|k| k.code == VK_TAB && k.shift) && ui.take_key(VK_TAB) {
                cx.act(Action::Switch(keys::PREVIOUS));
            }
            // Before the field, which would take the keys that move the caret.
            let codes = [(VK_LEFT, keys::LEFT), (VK_RIGHT, keys::RIGHT), (VK_UP, keys::UP), (VK_DOWN, keys::DOWN), (VK_TAB, keys::NEXT)];
            for (key, code) in codes {
                if ui.take_key(key) {
                    cx.act(Action::Switch(code));
                }
            }
            if ui.take_key(VK_RETURN) && !shown.is_empty() {
                cx.act(Action::Switch(keys::DONE));
            }
            if ui.take_key(VK_ESCAPE) {
                cx.act(Action::Switch(keys::CANCEL));
            }
            ui.mem.focus = id("switcher-search");
            let field = rect(PAD, PAD - 4.0, ui.bounds.w - 2.0 * PAD, 48.0);
            if ui.search_bar(id("switcher-search"), field, query, "Search open windows") {
                ui.redraw();
            }
            if shown.is_empty() {
                let r = rect(0.0, SEARCH + PAD, ui.bounds.w, 80.0);
                ui.text(r, "No open window found", text::BODY_MEDIUM, s.on_surface_variant, Align::Center);
            }
        }
        // The choice glides from card to card.
        if let Some(r) = shown.iter().position(|w| w.hwnd == selected).and_then(|i| places.get(i)) {
            let key = id("switcher-choice");
            let mut glide = |channel, to| ui.spring(key, channel, to, motion::FAST_SPATIAL);
            let r = rect(glide(0, r.x), glide(1, r.y), glide(2, r.w), glide(3, r.h));
            ui.fill(r, shape::L, s.secondary_container);
            ui.stroke(r.inset(1.5), shape::L, 3.0, s.primary);
        }
        for (w, card) in shown.iter().zip(places) {
            let chosen = w.hwnd == selected;
            let resp = ui.interact(id(("switch", w.hwnd)), *card, Sense::CLICK, Info::toggle(Role::ListItem, &w.title, chosen));
            ui.state_layer(&resp, *card, shape::L, s.on_surface);
            let color = if chosen { s.on_secondary_container } else { s.on_surface };
            let group = cx.groups.iter().find(|g| g.windows.iter().any(|o| o.hwnd == w.hwnd));
            let icon = group.map_or(IconSource::Window(w.hwnd), |g| g.icon.clone());
            let mut head = rect(card.x + 12.0, card.y, card.w - 16.0, HEAD);
            cx.draw_icon(ui, &icon, head.cut_left(20.0).centered(20.0, 20.0));
            head.cut_left(8.0);
            let close = head.cut_right(28.0).centered(28.0, 28.0);
            ui.text(head, &w.title, text::LABEL_LARGE, color, Align::Start);
            let area = picture_area(card);
            if w.minimized {
                ui.fill(area, shape::S, s.surface_container_highest);
                let size = (area.h * 0.5).min(64.0);
                cx.draw_icon(ui, &icon, area.centered(size, size));
            }
            let x = ui.interact(id(("switch-close", w.hwnd)), close, Sense::CLICK, Info::button(&format!("Close {}", w.title)));
            if chosen || resp.hovered || x.hovered {
                ui.state_layer(&x, close, 14.0, color);
                ui.icon(close, Icon::CLOSE, 18.0, 0.0, color);
            }
            if x.clicked || resp.middle_clicked {
                cx.act(Action::CloseWindow(w.hwnd));
            } else if resp.clicked {
                cx.act(Action::SwitchTo(w.hwnd));
            }
        }
    });
    alpha
}

/// What drawing needs, apart from the window that is drawn.
pub struct Parts<'a> {
    pub shown: &'a [OpenWindow],
    pub selected: isize,
    pub places: &'a [Rect],
    pub stays: bool,
    pub query: &'a mut String,
}

impl Switcher {
    pub fn split(&mut self) -> (&mut Window, Parts<'_>) {
        let parts = Parts { shown: &self.shown, selected: self.selected, places: &self.places, stays: self.stays, query: &mut self.query };
        (&mut self.window, parts)
    }

    pub fn is_empty(&self) -> bool {
        self.shown.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(hwnd: isize) -> OpenWindow {
        let nothing = std::path::PathBuf::new();
        OpenWindow {
            hwnd,
            title: "w".into(),
            app_id: String::new(),
            exe: nothing,
            minimized: false,
            attention: false,
            monitor: 0,
            is_low: false,
        }
    }

    #[test]
    fn it_begins_with_the_window_before_this_one() {
        let list = WindowList { windows: [1, 2, 3].map(window).into(), recent: vec![3, 1], foreground: Some(3), fullscreen_monitor: None };
        let order = in_order(&list);
        assert_eq!(order.iter().map(|w| w.hwnd).collect::<Vec<_>>(), [3, 1, 2]);
        assert_eq!(first(&order, Some(3), false), Some(1));
        assert_eq!(first(&order, Some(3), true), Some(2));
        // The desktop is in front, so the window used last is the one to go to.
        assert_eq!(first(&order, None, false), Some(3));
        assert_eq!(first(&order[..1], Some(3), false), Some(3));
        assert_eq!((first(&[], None, false), first(&[], None, true)), (None, None));
    }

    #[test]
    fn cards_wrap_and_up_and_down_find_the_closest() {
        let (places, size) = arrange(&[100.0, 100.0, 100.0, 50.0], 80.0, 330.0);
        assert_eq!(size, (324.0, 2.0 * 80.0 + GAP));
        assert_eq!((places[2].x, places[3].x, places[3].y), (224.0, 137.0, 92.0));
        assert_eq!((neighbour(&places, 0, true), neighbour(&places, 3, false)), (3, 1));
        assert_eq!((neighbour(&places, 3, true), neighbour(&places, 1, false)), (3, 1));
        // Wider than the screen.
        assert_eq!(arrange(&[900.0], 80.0, 330.0).1.0, 330.0);
        assert_eq!(arrange(&[], 80.0, 330.0).0.len(), 0);
    }
}
