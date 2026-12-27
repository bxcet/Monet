//! Live previews of an app's windows, above its taskbar button.

use std::time::{Duration, Instant};

use monet_material::{motion, shape, text};
use monet_platform::{
    icons::IconSource,
    thumbnail::{Thumbnail, fit},
    windows_list::OpenWindow,
};
use monet_ui::{Align, Icon, Id, Info, Rect, Sense, Ui, Window, id, rect};
use windows::Win32::Foundation::RECT;

use crate::{
    app::double_click_time,
    cx::{Action, Cx},
};

const PAD: f32 = 8.0;
const CARD: f32 = 232.0;
const HEAD: f32 = 36.0;
const PICTURE: f32 = 132.0;
/// How long the pointer may be outside, so that it can cross the gap to the taskbar.
const GRACE: Duration = Duration::from_millis(250);
/// The same after it shrank, because it may have done so away from the pointer.
const GRACE_SHRUNK: Duration = Duration::from_millis(1500);

/// The preview window and what it shows.
pub struct Preview {
    /// Window of the taskbar it belongs to, and the button there.
    pub bar: isize,
    pub key: Id,
    app: String,
    /// Before the window, which has to be there when they are given back.
    pictures: Pictures,
    pub window: Window,
    /// When it goes away, unless the pointer comes back.
    pub leaves: Option<Instant>,
    stays: Option<Instant>,
}

pub fn size(windows: usize) -> (f32, f32) {
    (windows as f32 * (CARD + PAD) + PAD, 2.0 * PAD + HEAD + PICTURE + PAD)
}

impl Preview {
    pub fn new(bar: isize, key: Id, app: String, window: Window) -> Self {
        Self { bar, key, window, app, pictures: Pictures::default(), leaves: None, stays: None }
    }

    pub fn app(&self) -> &str {
        &self.app
    }

    /// Shows another app in the same window.
    pub fn switch(&mut self, key: Id, app: String) {
        (self.key, self.app, self.leaves) = (key, app, None);
        self.pictures = Pictures::default();
        // Someone on the way to a card of the other app must not press one of this app.
        self.window.mem.ignore_presses(GRACE);
    }

    /// Called on every frame. Returns whether it is time to go.
    pub fn expired(&mut self, on_button: bool, now: Instant) -> bool {
        let bounds = self.window.bounds();
        if on_button || self.window.mem.pointer().is_some_and(|p| bounds.contains(p)) {
            self.leaves = None;
            return false;
        }
        let at = (now + GRACE).max(self.stays.unwrap_or(now));
        now >= *self.leaves.get_or_insert(at)
    }

    /// Windows were opened or closed.
    pub fn resize(&mut self, area: RECT) {
        self.window.set_area(area);
        self.stays = Some(Instant::now() + GRACE_SHRUNK);
    }

    pub fn follow(&mut self, windows: &[OpenWindow]) {
        if self.pictures.follow(self.window.id(), windows) {
            // Another card may be under the pointer now.
            self.window.mem.ignore_presses(Duration::from_millis(double_click_time()));
        }
    }

    /// Puts the pictures where [`draw`] left room for them.
    pub fn place(&mut self, alpha: f32) {
        self.pictures.place(self.window.scale(), alpha, picture_area);
    }
}

/// Live pictures of windows, in the same order.
#[derive(Default)]
pub struct Pictures(Vec<(isize, Option<Thumbnail>)>);

impl Pictures {
    /// Has a picture for each window that is not minimised. The compositor keeps none of those. Returns whether these are
    /// other windows than before.
    pub fn follow(&mut self, destination: isize, windows: &[OpenWindow]) -> bool {
        let others = !self.0.is_empty() && !self.0.iter().map(|c| c.0).eq(windows.iter().map(|w| w.hwnd));
        let mut old = std::mem::take(&mut self.0);
        for w in windows {
            let known = old.iter().position(|c| c.0 == w.hwnd && c.1.is_some() != w.minimized).map(|i| old.swap_remove(i));
            let picture = || if w.minimized { None } else { Thumbnail::new(destination, w.hwnd) };
            self.0.push(known.unwrap_or_else(|| (w.hwnd, picture())));
        }
        others
    }

    /// Size of the pictured window in physical pixels.
    pub fn size(&self, i: usize) -> Option<(i32, i32)> {
        self.0.get(i)?.1.as_ref()?.source_size()
    }

    /// `area` gives the room for each picture in dp.
    pub fn place(&mut self, scale: f32, alpha: f32, area: impl Fn(usize) -> Rect) {
        let px = |v: f32| (v * scale).round() as i32;
        for (i, (_, picture)) in self.0.iter_mut().enumerate() {
            let r = area(i);
            let room = RECT { left: px(r.x), top: px(r.y), right: px(r.right()), bottom: px(r.bottom()) };
            if let Some(picture) = picture
                && let Some(size) = picture.source_size()
            {
                picture.place(fit(size, room), (alpha.clamp(0.0, 1.0) * 255.0) as u8);
            }
        }
    }
}

fn card_area(i: usize) -> Rect {
    rect(PAD + i as f32 * (CARD + PAD), PAD, CARD, HEAD + PICTURE + PAD)
}

fn picture_area(i: usize) -> Rect {
    let c = card_area(i);
    rect(c.x + PAD, c.y + HEAD, c.w - 2.0 * PAD, PICTURE)
}

/// Returns the opacity of the whole window.
pub fn draw(ui: &mut Ui, cx: &mut Cx, icon: &IconSource, windows: &[OpenWindow]) -> f32 {
    let s = ui.s;
    let alpha = ui.spring_from(id("preview"), 0, 0.0, 1.0, motion::DEFAULT_EFFECTS);
    ui.with_alpha(alpha, |ui| {
        ui.fill(ui.bounds, shape::L_INCREASED, s.surface_container);
        ui.stroke(ui.bounds.inset(0.5), shape::L_INCREASED, 1.0, s.outline_variant);
        for (i, w) in windows.iter().enumerate() {
            let card = card_area(i);
            let resp = ui.interact(id(("preview", w.hwnd)), card, Sense::CLICK, Info::button(&w.title));
            let radius = ui.press_morph(&resp, shape::M, shape::S);
            let active = cx.windows.foreground == Some(w.hwnd);
            if active {
                ui.fill(card, radius, s.secondary_container);
            }
            let color = if active { s.on_secondary_container } else { s.on_surface };
            ui.state_layer(&resp, card, radius, color);
            let mut head = rect(card.x + PAD, card.y, card.w - PAD - 4.0, HEAD);
            cx.draw_icon(ui, icon, head.cut_left(18.0).centered(18.0, 18.0));
            head.cut_left(8.0);
            let close = head.cut_right(28.0).centered(28.0, 28.0);
            ui.text(head, &w.title, text::LABEL_LARGE, color, Align::Start);
            if w.minimized {
                cx.draw_icon(ui, icon, picture_area(i).centered(56.0, 56.0));
            }
            let x = ui.interact(id(("preview-close", w.hwnd)), close, Sense::CLICK, Info::button(&format!("Close {}", w.title)));
            ui.state_layer(&x, close, 14.0, color);
            ui.icon(close, Icon::CLOSE, 18.0, 0.0, color);
            if x.clicked || resp.middle_clicked {
                cx.act(Action::CloseWindow(w.hwnd));
            } else if resp.clicked {
                cx.act(Action::Activate(w.hwnd));
                cx.act(Action::ClosePreview);
            }
        }
    });
    alpha
}
