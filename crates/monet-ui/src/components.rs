//! Material 3 components. Sizes and colour roles come from `docs/material-tokens.md`.

use std::time::Duration;

use accesskit::Role;
use monet_material::{Color, motion, shape, state, text};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_LEFT, VK_RIGHT, VK_UP};

use crate::{
    geom::{Corners, Rect, point, rect},
    gfx::Align,
    icons::Icon,
    ui::{Id, Info, Response, Sense, Ui},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emphasis {
    Filled,
    Tonal,
    Outlined,
    /// No container until it is touched.
    Plain,
}

impl Ui<'_> {
    fn emphasis_colors(&self, emphasis: Emphasis) -> (Color, Color) {
        let s = self.s;
        match emphasis {
            Emphasis::Filled => (s.primary, s.on_primary),
            Emphasis::Tonal => (s.secondary_container, s.on_secondary_container),
            Emphasis::Outlined => (Color::TRANSPARENT, s.on_surface_variant),
            Emphasis::Plain => (Color::TRANSPARENT, s.primary),
        }
    }

    /// Corner radius that tightens while the element is pressed.
    pub fn press_morph(&mut self, resp: &Response, rest: f32, pressed: f32) -> f32 {
        let rest = rest.min(resp.rect.w.min(resp.rect.h) / 2.0);
        self.spring(resp.id, 249, if resp.pressed { pressed } else { rest }, motion::FAST_SPATIAL)
    }

    /// Width that `button` needs.
    pub fn button_width(&self, label: &str, icon: bool) -> f32 {
        self.gfx.measure(label, text::LABEL_LARGE) + 32.0 + if icon { 28.0 } else { 0.0 }
    }

    pub fn button(&mut self, id: Id, r: Rect, label: &str, icon: Option<Icon>, emphasis: Emphasis) -> Response {
        let resp = self.interact(id, r, Sense::CLICK, Info::button(label));
        let radius = self.press_morph(&resp, shape::FULL, shape::S);
        let (container, content) = self.emphasis_colors(emphasis);
        self.fill(r, radius, container);
        if emphasis == Emphasis::Outlined {
            self.stroke(r, radius, 1.0, self.s.outline_variant);
        }
        self.state_layer(&resp, r, radius, content);
        let mut inner = r;
        if let Some(icon) = icon {
            let total = self.gfx.measure(label, text::LABEL_LARGE) + 28.0;
            inner = r.centered(total.min(r.w), r.h);
            let at = inner.cut_left(28.0);
            self.icon(rect(at.x, at.y, 20.0, at.h), icon, 20.0, 1.0, content);
        }
        let align = if icon.is_some() { Align::Start } else { Align::Center };
        self.text(inner, label, text::LABEL_LARGE, content, align);
        resp
    }

    /// A round icon button. `selected` makes it a toggle, which changes shape, colour and icon fill.
    pub fn icon_button(&mut self, id: Id, r: Rect, icon: Icon, label: &str, emphasis: Emphasis, selected: Option<bool>) -> Response {
        let info = match selected {
            Some(on) => Info::toggle(Role::Button, label, on),
            None => Info::button(label),
        };
        let resp = self.interact(id, r, Sense::CLICK, info);
        let on = self.spring(id, 0, f32::from(u8::from(selected == Some(true))), motion::DEFAULT_EFFECTS);
        let rest = if selected == Some(true) { shape::M } else { shape::FULL };
        let radius = self.press_morph(&resp, rest, shape::S);
        let s = self.s;
        let (off, active) = match emphasis {
            Emphasis::Filled if selected.is_some() => ((s.surface_container_highest, s.on_surface_variant), (s.primary, s.on_primary)),
            Emphasis::Tonal => ((s.secondary_container, s.on_secondary_container), (s.secondary, s.on_secondary)),
            Emphasis::Plain => ((Color::TRANSPARENT, s.on_surface_variant), (s.secondary_container, s.on_secondary_container)),
            _ => (self.emphasis_colors(emphasis), self.emphasis_colors(emphasis)),
        };
        self.fill(r, radius, off.0.lerp(active.0, on));
        let content = off.1.lerp(active.1, on);
        self.state_layer(&resp, r, radius, content);
        let size = if r.h > 80.0 {
            32.0
        } else if r.h < 36.0 {
            20.0
        } else {
            24.0
        };
        let fill = if selected.is_some() { on } else { f32::from(u8::from(emphasis != Emphasis::Plain)) };
        self.icon(r, icon, size, fill, content);
        self.hint(&resp, label);
        resp
    }

    /// Words for something that shows none. They appear when the mouse rests there, see [`Ui::hints`].
    pub fn hint(&mut self, resp: &Response, words: &str) {
        if resp.hovered && self.mem.hint.0 != resp.id {
            self.mem.hint = (resp.id, words.to_owned());
        } else if resp.hovered && self.mem.hint.1 != words {
            self.mem.hint.1 = words.to_owned();
        }
    }

    /// Shows the words for what the mouse rests on. Call it last, and once in a window that wants them.
    pub fn hints(&mut self) {
        let key = crate::id("hints");
        let rested = self.mem.rested_on(Duration::from_millis(500)).filter(|r| r.0 == self.mem.hint.0);
        let Some((_, at)) = rested else { return self.snap(key, 0, 0.0) };
        let words = self.mem.hint.1.clone();
        let t = self.spring_from(key, 0, 0.0, 1.0, motion::DEFAULT_EFFECTS);
        let b = self.bounds.inset(4.0);
        let w = (self.gfx.measure(&words, text::BODY_SMALL) + 18.0).min(320.0).min(b.w);
        let x = (at.center().x - w / 2.0).min(b.right() - w).max(b.x);
        let y = if at.y - 34.0 >= b.y { at.y - 34.0 } else { (at.bottom() + 6.0).min(b.bottom() - 28.0) };
        let r = rect(x, y, w, 28.0);
        self.with_alpha(t, |ui| {
            ui.fill(r, shape::S, ui.s.inverse_surface);
            ui.text(r.inset_xy(9.0, 0.0), &words, text::BODY_SMALL, ui.s.inverse_on_surface, Align::Center);
        });
    }

    /// Draws a 52 x 32 switch centred in `r`. Returns true when it was flipped.
    pub fn switch(&mut self, id: Id, r: Rect, label: &str, on: &mut bool) -> bool {
        let track = r.centered(52.0, 32.0);
        let resp = self.interact(id, track, Sense::CLICK, Info::toggle(Role::Switch, label, *on));
        if resp.clicked {
            *on = !*on;
        }
        self.switch_visual(&resp, track, *on);
        resp.clicked
    }

    /// The look of a switch, for rows that are clickable as a whole.
    pub fn switch_visual(&mut self, resp: &Response, track: Rect, on: bool) {
        let s = self.s;
        let t = self.spring(resp.id, 0, f32::from(u8::from(on)), motion::FAST_SPATIAL);
        let tint = t.clamp(0.0, 1.0);
        self.fill(track, shape::FULL, s.surface_container_highest.lerp(s.primary, tint));
        self.stroke(track, shape::FULL, 2.0, s.outline.lerp(s.primary, tint));
        let size = if resp.pressed {
            28.0
        } else if on {
            24.0
        } else {
            16.0
        };
        let size = self.spring(resp.id, 1, size, motion::FAST_SPATIAL);
        let center = point(track.x + 16.0 + 20.0 * t, track.center().y);
        let handle = s.outline.lerp(s.on_primary, tint);
        if resp.hovered || resp.focus_visible {
            let layer = s.on_surface.lerp(s.primary, tint);
            self.circle(center, 20.0, layer.alpha(state::HOVER));
        }
        self.circle(center, size / 2.0, handle);
        if tint > 0.0 {
            self.with_alpha(tint, |ui| {
                ui.icon(rect(center.x - 8.0, center.y - 8.0, 16.0, 16.0), Icon::CHECK, 16.0, 1.0, s.on_primary_container);
            });
        }
    }

    /// The expressive slider: a thick track that stops short of a thin handle.
    /// `r.h` is the track height; the handle extends past it. Returns the new value while it changes.
    pub fn slider(&mut self, id: Id, r: Rect, value: f32, label: &str, icon: Option<Icon>) -> Option<f32> {
        let value = value.clamp(0.0, 1.0);
        let grip = rect(r.x, r.y - 4.0, r.w, r.h + 8.0);
        let info = Info { role: Role::Slider, label, toggled: None, value: Some(value) };
        let resp = self.interact(id, grip, Sense::DRAG | Sense::WHEEL, info);
        const PAD: f32 = 2.0;
        let span = (r.w - 2.0 * PAD).max(1.0);
        let mut new = value;
        if let Some(p) = resp.drag {
            new = ((p.x - r.x - PAD) / span).clamp(0.0, 1.0);
        }
        new = (new + resp.wheel * 0.02).clamp(0.0, 1.0);
        if resp.focus_visible {
            for (key, step) in [(VK_RIGHT, 0.02), (VK_UP, 0.02), (VK_LEFT, -0.02), (VK_DOWN, -0.02)] {
                if self.take_key(key) {
                    new = (new + step).clamp(0.0, 1.0);
                }
            }
        }
        // The handle follows the pointer directly and glides for outside changes.
        let shown = if resp.drag.is_some() {
            self.snap(id, 0, new);
            new
        } else {
            self.spring(id, 0, new, motion::DEFAULT_EFFECTS)
        };
        let s = self.s;
        let held = resp.drag.is_some();
        let width = self.spring(id, 1, if held { 2.0 } else { 4.0 }, motion::FAST_SPATIAL);
        let x = r.x + PAD + span * shown;
        let outer = if r.h >= 40.0 { shape::M } else { shape::S };
        let gap = 6.0 + width / 2.0;
        let active = rect(r.x, r.y, (x - gap - r.x).max(0.0), r.h);
        let rest = rect(x + gap, r.y, (r.right() - x - gap).max(0.0), r.h);
        self.fill(active, Corners([outer, 2.0, 2.0, outer]), s.primary);
        self.fill(rest, Corners([2.0, outer, outer, 2.0]), s.secondary_container);
        if rest.w > 12.0 {
            self.circle(point(r.right() - 6.0, r.center().y), 2.0, s.on_secondary_container);
        }
        let handle = rect(x - width / 2.0, r.y - 4.0, width, r.h + 8.0);
        self.fill(handle, width, s.primary);
        if resp.focus_visible {
            self.stroke(handle.inset(-4.0), 6.0, 2.0, s.secondary);
        }
        if let Some(icon) = icon.filter(|_| r.h >= 40.0) {
            // The icon sits in whichever part of the track has room for it.
            let (at, color) = if active.w >= 40.0 { (active.x, s.on_primary) } else { (rest.x, s.on_secondary_container) };
            self.icon(rect(at + 8.0, r.y, 24.0, r.h), icon, 24.0, 1.0, color);
        }
        (new != value).then_some(new)
    }

    /// Connected button group for choosing one of a few options. Returns a newly chosen index.
    pub fn choice(&mut self, id: Id, r: Rect, options: &[&str], selected: usize) -> Option<usize> {
        let count = options.len();
        let width = (r.w - 2.0 * (count - 1) as f32) / count as f32;
        let mut picked = None;
        for (i, label) in options.iter().enumerate() {
            let cell = rect(r.x + i as f32 * (width + 2.0), r.y, width, r.h);
            let cell_id = crate::id((id, i));
            let on = i == selected;
            let resp = self.interact(cell_id, cell, Sense::CLICK, Info::toggle(Role::RadioButton, label, on));
            let t = self.spring(cell_id, 0, f32::from(u8::from(on)), motion::FAST_SPATIAL);
            let inner = self.spring(cell_id, 1, if resp.pressed { 4.0 } else { 8.0 }, motion::FAST_SPATIAL);
            let full = r.h / 2.0;
            let corners = Corners::connected(i, count, full, inner, false).lerp(full.into(), t.clamp(0.0, 1.0));
            let s = self.s;
            let tint = t.clamp(0.0, 1.0);
            self.fill(cell, corners, s.secondary_container.lerp(s.primary, tint));
            let content = s.on_secondary_container.lerp(s.on_primary, tint);
            self.state_layer(&resp, cell, corners, content);
            self.text(cell.inset_xy(6.0, 0.0), label, text::LABEL_LARGE, content, Align::Center);
            if resp.clicked && !on {
                picked = Some(i);
            }
        }
        picked
    }

    /// The Material search bar: a pill with an icon and a text field. Returns whether the text changed.
    pub fn search_bar(&mut self, field: Id, r: Rect, value: &mut String, hint: &str) -> bool {
        let s = self.s;
        self.fill(r, shape::FULL, s.surface_container_highest);
        let mut inner = r.inset_xy(16.0, 0.0);
        let icon = inner.cut_left(24.0);
        self.icon(icon, Icon::SEARCH, 24.0, 0.0, s.on_surface_variant);
        inner.cut_left(12.0);
        let mut changed = false;
        if !value.is_empty() {
            let clear = inner.cut_right(24.0);
            if self
                .icon_button(crate::id((field, "clear")), clear.centered(32.0, 32.0), Icon::CLOSE, "Clear", Emphasis::Plain, None)
                .clicked
            {
                value.clear();
                changed = true;
            }
            inner.cut_right(8.0);
        }
        self.edit(field, inner, value, hint, text::BODY_LARGE) || changed
    }

    /// Row background in a grouped list, as in Android Settings.
    pub fn group_shape(index: usize, count: usize) -> Corners {
        Corners::connected(index, count, shape::L_INCREASED, shape::XS, true)
    }

    /// Icon and text of a menu or list row in `r`, using the current theme.
    pub fn row_content(&mut self, r: Rect, icon: Option<Icon>, title: &str, subtitle: Option<&str>, color: Color, secondary: Color) {
        let mut inner = r.inset_xy(16.0, 0.0);
        if let Some(icon) = icon {
            let at = inner.cut_left(24.0);
            self.icon(at, icon, 24.0, 1.0, secondary);
            inner.cut_left(16.0);
        }
        match subtitle {
            None => {
                self.text(inner, title, text::BODY_LARGE, color, Align::Start);
            }
            Some(sub) => {
                let block = inner.centered(inner.w, 44.0);
                self.text(rect(block.x, block.y, block.w, 24.0), title, text::BODY_LARGE, color, Align::Start);
                self.text(rect(block.x, block.y + 24.0, block.w, 20.0), sub, text::BODY_MEDIUM, secondary, Align::Start);
            }
        }
    }
}
