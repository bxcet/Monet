//! Immediate-mode core: a view lays out, draws and reads input in one pass.
//!
//! `Memory` keeps what must survive between frames: hit regions, focus, springs, scroll offsets.

use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
    time::{Duration, Instant},
};

use accesskit::{Action, Node, NodeId, Role, Toggled, TreeId, TreeInfo, TreeUpdate};
use monet_material::{Color, Scheme, Spring, SpringSpec, TextStyle, motion, state};
use windows::{
    Win32::{
        Graphics::Direct2D::{Common::*, *},
        UI::Input::KeyboardAndMouse::*,
    },
    core::Interface,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::{
    geom::{Corners, Point, Rect, point, rect},
    gfx::{Align, Gfx, d2d_color},
    icons::Icon,
    window::{Button, Event},
};

pub type Id = u64;

/// A full Start menu uses about 400.
const MAX_SPRINGS: usize = 2000;

/// A stable identifier from any hashable value, for example `id(("tile", index))`.
pub fn id(source: impl Hash) -> Id {
    let mut h = DefaultHasher::new();
    source.hash(&mut h);
    h.finish().max(1)
}

/// Animation settings of the user.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    /// 1 is normal, 2 is twice as fast.
    pub speed: f32,
    /// Replaces movement with an immediate change.
    pub reduced: bool,
}

/// What a region reacts to. Combine with `|`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sense(u8);

impl Sense {
    pub const HOVER: Self = Self(0);
    pub const CLICK: Self = Self(1);
    pub const WHEEL: Self = Self(2);
    /// Reports the pointer while the button is held, and has no keyboard click.
    pub const DRAG: Self = Self(4);
    pub const TEXT: Self = Self(8);

    fn has(self, o: Self) -> bool {
        self.0 & o.0 != 0
    }
}

impl std::ops::BitOr for Sense {
    type Output = Self;
    fn bitor(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
}

/// What assistive technology sees.
#[derive(Clone, Debug)]
pub struct Info<'a> {
    pub role: Role,
    pub label: &'a str,
    pub toggled: Option<bool>,
    pub value: Option<f32>,
}

impl<'a> Info<'a> {
    pub fn button(label: &'a str) -> Self {
        Self { role: Role::Button, label, toggled: None, value: None }
    }

    pub fn toggle(role: Role, label: &'a str, on: bool) -> Self {
        Self { role, label, toggled: Some(on), value: None }
    }
}

struct Hit {
    id: Id,
    /// The visible part. Empty for a region that is scrolled out of view and only reachable by keyboard.
    rect: Rect,
    top: f32,
    bottom: f32,
    sense: Sense,
    role: Role,
    label: String,
    toggled: Option<bool>,
    value: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub code: VIRTUAL_KEY,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Copy)]
struct Ripple {
    at: Point,
    start: Instant,
    released: Option<Instant>,
}

#[derive(Default)]
struct Edit {
    caret: usize,
    anchor: usize,
    scroll: f32,
    blink: Option<Instant>,
}

/// Interaction result of one region.
#[derive(Clone, Copy, Debug)]
pub struct Response {
    pub id: Id,
    pub rect: Rect,
    pub hovered: bool,
    pub pressed: bool,
    pub clicked: bool,
    pub right_clicked: bool,
    pub middle_clicked: bool,
    pub focus_visible: bool,
    /// Pointer position while a `DRAG` region is held.
    pub drag: Option<Point>,
    /// A held `DRAG` region was let go in this frame.
    pub released: bool,
    pub wheel: f32,
}

/// A springs-and-hits store for one window.
#[derive(Default)]
pub struct Memory {
    hits: Vec<Hit>,
    next: Vec<Hit>,
    labels: Vec<(Rect, String)>,
    pointer: Option<Point>,
    hot: Id,
    active: Option<(Id, Button)>,
    pub focus: Id,
    focus_visible: bool,
    /// The focus just moved, so the scroll region around it has to show it.
    reveal: bool,
    clicked: Option<(Id, Button)>,
    released: Id,
    /// Mouse presses before this moment are ignored.
    calm_until: Option<Instant>,
    /// A button went down since the last frame.
    press_began: bool,
    wheel: Option<(Id, f32)>,
    pub keys: Vec<Key>,
    text: String,
    /// Each with the frame that used it last.
    springs: HashMap<(Id, u8), (Spring, u64)>,
    frame: u64,
    ripples: HashMap<Id, Ripple>,
    edits: HashMap<Id, Edit>,
    flags: HashSet<Id>,
    hot_since: Option<Instant>,
    /// What a region without words is for, see [`Ui::hint`].
    pub(crate) hint: (Id, String),
    /// Drag area of an app window.
    pub caption: Rect,
    pub animating: bool,
    /// When the next frame is due although nothing moves, for example for a blinking caret.
    pub wake: Option<Instant>,
    pub accessible: bool,
    again: bool,
}

impl Memory {
    fn hit_at(&self, p: Point, sense: Option<Sense>) -> Id {
        self.hits.iter().rev().find(|h| h.rect.contains(p) && sense.is_none_or(|s| h.sense.has(s))).map_or(0, |h| h.id)
    }

    fn update_hot(&mut self) -> bool {
        let under = self.pointer.map_or(0, |p| self.hit_at(p, None));
        // While a button is held, only the pressed region can be hot.
        let hot = if self.active.is_some_and(|(id, _)| id != under) { 0 } else { under };
        if hot != self.hot {
            self.hot = hot;
            self.hot_since = Some(Instant::now());
            return true;
        }
        false
    }

    /// Returns whether a new frame is needed.
    pub(crate) fn input(&mut self, event: Event) -> bool {
        match event {
            Event::PointerMove(p) => {
                self.pointer = Some(p);
                self.update_hot() || self.active.is_some()
            }
            Event::PointerLeave => {
                // A held button captures the pointer, so a drag goes on outside the window.
                if self.active.is_some() {
                    return false;
                }
                self.pointer = None;
                self.update_hot()
            }
            Event::PointerDown(_, p) if self.calm_until.is_some_and(|t| Instant::now() < t) => {
                self.pointer = Some(p);
                self.update_hot()
            }
            Event::PointerDown(button, p) => {
                self.pointer = Some(p);
                // A second button ends the press of the first one without a release.
                self.release_ripples();
                self.active = None;
                self.update_hot();
                self.active = Some((self.hot, button));
                self.press_began = true;
                self.focus_visible = false;
                let sense = self.hits.iter().rev().find(|h| h.id == self.hot).map(|h| h.sense);
                if button == Button::Left {
                    self.focus = if sense.is_some_and(|s| s.has(Sense::TEXT)) { self.hot } else { 0 };
                    if sense.is_some_and(|s| s.has(Sense::CLICK)) {
                        self.ripples.insert(self.hot, Ripple { at: p, start: Instant::now(), released: None });
                    }
                }
                true
            }
            Event::PointerUp(button, p) => {
                self.pointer = Some(p);
                self.update_hot();
                if let Some((id, held)) = self.active.take() {
                    if id != 0 && held == button {
                        self.released = id;
                        if id == self.hot {
                            self.clicked = Some((id, button));
                        }
                    }
                    if let Some(r) = self.ripples.get_mut(&id) {
                        r.released = Some(Instant::now());
                    }
                }
                self.update_hot();
                true
            }
            Event::Wheel(p, delta) => {
                let id = self.hit_at(p, Some(Sense::WHEEL));
                let sum = self.wheel.filter(|w| w.0 == id).map_or(0.0, |w| w.1);
                self.wheel = (id != 0).then_some((id, sum + delta));
                id != 0
            }
            Event::PointerCancel => {
                self.release_ripples();
                self.active.take().is_some()
            }
            Event::Key(key) => {
                let focused = self.hits.iter().find(|h| h.id == self.focus).map(|h| h.sense);
                match key.code {
                    VK_TAB if !key.ctrl => self.move_focus(key.shift),
                    VK_RETURN | VK_SPACE if focused.is_some_and(|s| s.has(Sense::CLICK) && !s.has(Sense::TEXT)) => {
                        self.clicked = Some((self.focus, Button::Left));
                    }
                    _ => self.keys.push(key),
                }
                true
            }
            Event::Text(c) => {
                self.text.push(c);
                true
            }
            Event::Accessibility(request) => {
                let id = request.target_node.0;
                match request.action {
                    Action::Click => self.clicked = Some((id, Button::Left)),
                    Action::Focus => (self.focus, self.focus_visible) = (id, true),
                    _ => return false,
                }
                true
            }
            Event::Resized | Event::Activated(_) => true,
            Event::Close | Event::System { .. } | Event::Drag(_) | Event::Drop(..) => false,
        }
    }

    /// Whether the queued input must be seen by a frame before more input is taken.
    pub fn has_action(&self) -> bool {
        self.clicked.is_some() || self.released != 0 || !self.keys.is_empty() || !self.text.is_empty()
    }

    fn release_ripples(&mut self) {
        for r in self.ripples.values_mut() {
            r.released.get_or_insert_with(Instant::now);
        }
    }

    fn move_focus(&mut self, back: bool) {
        let stops: Vec<Id> = self
            .hits
            .iter()
            .filter(|h| h.sense.has(Sense::CLICK | Sense::TEXT | Sense::DRAG) && h.role != Role::GenericContainer)
            .map(|h| h.id)
            .collect();
        if stops.is_empty() {
            return;
        }
        let step = if back { stops.len() - 1 } else { 1 };
        self.focus = match stops.iter().position(|i| *i == self.focus) {
            Some(i) => stops[(i + step) % stops.len()],
            None if back => stops[stops.len() - 1],
            None => stops[0],
        };
        self.focus_visible = true;
        self.reveal = true;
    }

    /// The region that was hovered long enough for a tooltip.
    pub fn rested_on(&mut self, delay: Duration) -> Option<(Id, Rect)> {
        let since = self.hot_since?;
        if self.hot == 0 || self.active.is_some() {
            return None;
        }
        if since.elapsed() < delay {
            let due = since + delay;
            self.wake = Some(self.wake.map_or(due, |w| w.min(due)));
            return None;
        }
        self.hits.iter().rev().find(|h| h.id == self.hot).map(|h| (h.id, h.rect))
    }

    /// Ignores mouse presses for a while. For a layout that changes under a resting pointer: the second half of a
    /// double click must not press what just appeared there. Keyboard and assistive technology are not affected.
    pub fn ignore_presses(&mut self, time: Duration) {
        self.calm_until = Some(Instant::now() + time);
    }

    /// Where the mouse was last seen. After a press that ended outside, that is outside the window.
    pub fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    /// A mouse button went down since the last frame.
    pub fn press_began(&self) -> bool {
        self.press_began
    }

    /// Something that a view has to remember about one region, such as that a field had the focus.
    pub fn set_flag(&mut self, id: Id, on: bool) {
        if on {
            self.flags.insert(id);
        } else {
            self.flags.remove(&id);
        }
    }

    pub fn get_flag(&self, id: Id) -> bool {
        self.flags.contains(&id)
    }

    /// The region under the mouse.
    pub fn hot(&self) -> Id {
        self.hot
    }

    pub(crate) fn hit_rects(&self) -> impl Iterator<Item = Rect> + '_ {
        self.hits.iter().map(|h| h.rect)
    }

    /// Swaps in the new regions and clears one-shot input. Returns whether to draw again.
    pub(crate) fn finish_frame(&mut self) -> bool {
        // An action usually changes state after parts of the frame were drawn.
        self.again |= self.has_action() || self.wheel.is_some();
        self.hits = std::mem::take(&mut self.next);
        // Windows and files come and go, and their ids with them.
        self.frame += 1;
        if self.springs.len() > MAX_SPRINGS {
            let recent = self.frame.saturating_sub(2);
            self.springs.retain(|_, (_, used)| *used >= recent);
        }
        self.clicked = None;
        self.released = 0;
        self.press_began = false;
        self.reveal = false;
        self.wheel = None;
        self.keys.clear();
        self.text.clear();
        // While a panel grows open, its clip hides regions that are about to appear.
        if self.focus != 0 && !self.animating && !self.hits.iter().any(|h| h.id == self.focus) {
            self.focus = 0;
        }
        // The layout may have moved under a resting pointer.
        self.again |= self.update_hot();
        std::mem::take(&mut self.again) || self.animating
    }

    pub(crate) fn accessibility_tree(&self, scale: f32) -> TreeUpdate {
        const ROOT: NodeId = NodeId(0);
        let bounds = |r: Rect| accesskit::Rect {
            x0: f64::from(r.x * scale),
            y0: f64::from(r.y * scale),
            x1: f64::from(r.right() * scale),
            y1: f64::from(r.bottom() * scale),
        };
        let mut nodes = Vec::with_capacity(self.hits.len() + self.labels.len() + 1);
        for h in self.hits.iter().filter(|h| h.role != Role::GenericContainer && !h.rect.is_empty()) {
            let mut n = Node::new(h.role);
            n.set_bounds(bounds(h.rect));
            n.set_label(h.label.as_str());
            if h.sense.has(Sense::CLICK) {
                n.add_action(Action::Click);
            }
            n.add_action(Action::Focus);
            if let Some(on) = h.toggled {
                n.set_toggled(if on { Toggled::True } else { Toggled::False });
            }
            if let Some(v) = h.value {
                n.set_numeric_value(f64::from(v));
                n.set_min_numeric_value(0.0);
                n.set_max_numeric_value(1.0);
            }
            nodes.push((NodeId(h.id), n));
        }
        for (i, (r, text)) in self.labels.iter().enumerate() {
            let mut n = Node::new(Role::Label);
            n.set_bounds(bounds(*r));
            n.set_value(text.as_str());
            nodes.push((NodeId(id(("label", i, text))), n));
        }
        // A list may show one item twice, and ids must be unique.
        let mut seen = std::collections::HashSet::new();
        nodes.retain(|(id, _)| seen.insert(*id));
        let mut root = Node::new(Role::Window);
        root.set_children(nodes.iter().map(|(id, _)| *id).collect::<Vec<_>>());
        let focus = if seen.contains(&NodeId(self.focus)) { NodeId(self.focus) } else { ROOT };
        nodes.push((ROOT, root));
        TreeUpdate { nodes, tree: Some(TreeInfo::new(ROOT)), tree_id: TreeId::ROOT, focus }
    }
}

pub struct Ui<'a> {
    pub gfx: &'a Gfx,
    pub s: &'a Scheme,
    pub mem: &'a mut Memory,
    /// The whole window in dp.
    pub bounds: Rect,
    pub scale: f32,
    pub motion: Motion,
    dc: ID2D1DeviceContext,
    now: Instant,
    dt: f32,
    alpha: f32,
    clip: Rect,
    base: Matrix3x2,
    input_off: bool,
    in_scroll: bool,
}

fn d2d_rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x, top: r.y, right: r.right(), bottom: r.bottom() }
}

impl<'a> Ui<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin(
        gfx: &'a Gfx,
        dc: ID2D1DeviceContext,
        s: &'a Scheme,
        mem: &'a mut Memory,
        bounds: Rect,
        scale: f32,
        offset: (i32, i32),
        dt: f32,
        now: Instant,
        motion: Motion,
    ) -> Self {
        mem.animating = false;
        mem.wake = None;
        mem.next.clear();
        mem.labels.clear();
        mem.caption = Rect::default();
        let base = Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: offset.0 as f32, M32: offset.1 as f32 };
        // SAFETY: the context is between BeginDraw and EndDraw for the lifetime of this struct.
        unsafe {
            dc.SetTransform(&base);
            dc.Clear(Some(&D2D1_COLOR_F::default()));
            // The surfaces are translucent, where ClearType cannot work.
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        }
        Self {
            gfx,
            s,
            mem,
            bounds,
            scale,
            motion,
            dc,
            now,
            dt: dt * motion.speed,
            alpha: 1.0,
            clip: bounds,
            base,
            input_off: false,
            in_scroll: false,
        }
    }

    pub(crate) fn end(self) {}

    // ---- animation -------------------------------------------------------------------------

    /// Moves a value towards `target`. The first call starts at the target.
    pub fn spring(&mut self, id: Id, channel: u8, target: f32, spec: SpringSpec) -> f32 {
        self.spring_from(id, channel, target, target, spec)
    }

    /// Like `spring`, but the first call starts at `from`.
    pub fn spring_from(&mut self, id: Id, channel: u8, from: f32, target: f32, spec: SpringSpec) -> f32 {
        let s = self.mem.springs.entry((id, channel)).or_insert_with(|| (Spring::at(from), 0));
        let (s, used) = s;
        *used = self.mem.frame;
        if self.motion.reduced {
            s.snap(target);
        }
        s.retarget(target);
        s.step(spec, self.dt);
        self.mem.animating |= !s.is_settled();
        s.value
    }

    pub fn is_moving(&self, id: Id, channel: u8) -> bool {
        self.mem.springs.get(&(id, channel)).is_some_and(|s| !s.0.is_settled())
    }

    /// Sets a spring to rest at `value`.
    pub fn snap(&mut self, id: Id, channel: u8, value: f32) {
        self.mem.springs.insert((id, channel), (Spring::at(value), self.mem.frame));
    }

    /// Asks for a frame after `delay`.
    pub fn wake_after(&mut self, delay: Duration) {
        let due = self.now + delay;
        self.mem.wake = Some(self.mem.wake.map_or(due, |w| w.min(due)));
    }

    /// See [`Memory::ignore_presses`].
    pub fn ignore_presses(&mut self, time: Duration) {
        self.mem.ignore_presses(time);
    }

    pub fn redraw(&mut self) {
        self.mem.again = true;
    }

    // ---- input -----------------------------------------------------------------------------

    pub fn interact(&mut self, id: Id, area: Rect, sense: Sense, info: Info) -> Response {
        let m = &mut *self.mem;
        let visible = area.intersect(self.clip);
        if (!visible.is_empty() || self.in_scroll) && !self.input_off {
            m.next.push(Hit {
                id,
                rect: visible,
                top: area.y,
                bottom: area.bottom(),
                sense,
                role: info.role,
                label: if m.accessible { info.label.to_owned() } else { String::new() },
                toggled: info.toggled,
                value: info.value,
            });
        }
        let click = |b: Button| m.clicked == Some((id, b));
        let held = m.active == Some((id, Button::Left));
        Response {
            id,
            rect: area,
            hovered: m.hot == id,
            pressed: held && m.hot == id,
            clicked: click(Button::Left),
            right_clicked: click(Button::Right),
            middle_clicked: click(Button::Middle),
            focus_visible: m.focus == id && m.focus_visible,
            drag: if held && sense.has(Sense::DRAG) { m.pointer } else { None },
            released: m.released == id,
            wheel: m.wheel.filter(|w| w.0 == id).map_or(0.0, |w| w.1),
        }
    }

    /// The part of a region that can be seen.
    pub fn visible(&self, r: Rect) -> Rect {
        r.intersect(self.clip)
    }

    /// Takes a pressed key out of the queue.
    pub fn take_key(&mut self, code: VIRTUAL_KEY) -> bool {
        let before = self.mem.keys.len();
        self.mem.keys.retain(|k| k.code != code);
        self.mem.keys.len() != before
    }

    /// A text field has the focus.
    pub fn is_typing(&self) -> bool {
        self.mem.hits.iter().any(|h| h.id == self.mem.focus && h.sense.has(Sense::TEXT))
    }

    /// Characters that were typed while no field had the focus.
    pub fn take_text(&mut self) -> String {
        std::mem::take(&mut self.mem.text)
    }

    /// Selects a part of a text field, in bytes.
    pub fn select_text(&mut self, field: Id, from: usize, to: usize) {
        let e = self.mem.edits.entry(field).or_default();
        (e.anchor, e.caret) = (from, to);
    }

    /// The content of a scroll region moves fast.
    pub fn is_scrolling(&self, id: Id) -> bool {
        self.mem.springs.get(&(id, 251)).is_some_and(|s| (s.0.target - s.0.value).abs() > 400.0)
    }

    pub fn is_focused(&self, id: Id) -> bool {
        self.mem.focus == id
    }

    /// Moves the keyboard focus like Tab does.
    pub fn focus_next(&mut self, back: bool) {
        self.mem.move_focus(back);
        self.redraw();
    }

    /// Whether a mouse button is held, or was let go in this frame.
    pub fn is_holding(&self) -> bool {
        self.mem.active.is_some() || self.mem.released != 0
    }

    pub fn pointer(&self) -> Option<Point> {
        self.mem.pointer
    }

    /// Marks the area that moves an app window. Interactive regions on top of it stay clickable.
    pub fn caption(&mut self, area: Rect) {
        self.mem.caption = area;
    }

    /// Draws text that is only decoration, such as an edge around letters. Assistive technology does not see it.
    pub fn without_labels(&mut self, draw: impl FnOnce(&mut Self)) {
        let before = std::mem::replace(&mut self.mem.accessible, false);
        draw(self);
        self.mem.accessible = before;
    }

    /// Draws without registering any region and without showing the content any typed keys, for a
    /// panel that is closing or that lies under a menu.
    pub fn without_input(&mut self, off: bool, draw: impl FnOnce(&mut Self)) {
        if !off {
            return draw(self);
        }
        let before = std::mem::replace(&mut self.input_off, true);
        let kept = (std::mem::take(&mut self.mem.keys), std::mem::take(&mut self.mem.text));
        draw(self);
        (self.mem.keys, self.mem.text) = kept;
        self.input_off = before;
    }

    // ---- drawing ---------------------------------------------------------------------------

    fn brush(&self, c: Color) -> &ID2D1SolidColorBrush {
        // SAFETY: Direct2D copies the colour.
        unsafe { self.gfx.brush.SetColor(&d2d_color(c, self.alpha)) };
        &self.gfx.brush
    }

    /// The base interface, for methods that the derived one replaces with other signatures.
    fn target(&self) -> &ID2D1RenderTarget {
        &self.dc
    }

    fn hidden(&self, r: Rect) -> bool {
        r.intersect(self.clip).is_empty()
    }

    pub fn fill(&self, r: Rect, corners: impl Into<Corners>, color: Color) {
        if self.hidden(r) || color.a <= 0.0 {
            return;
        }
        let Corners(c) = corners.into().clamped(r.w, r.h);
        let brush = self.brush(color);
        // SAFETY: drawing inside BeginDraw/EndDraw; all pointers are to live locals.
        unsafe {
            if c == [c[0]; 4] {
                let rr = D2D1_ROUNDED_RECT { rect: d2d_rect(r), radiusX: c[0], radiusY: c[0] };
                self.dc.FillRoundedRectangle(&rr, brush);
            } else if let Some(g) = self.path(r, c) {
                self.dc.FillGeometry(&g, brush, None);
            }
        }
    }

    /// Strokes inside the rectangle.
    pub fn stroke(&self, r: Rect, corners: impl Into<Corners>, width: f32, color: Color) {
        let r = r.inset(width / 2.0);
        if self.hidden(r) {
            return;
        }
        let Corners(c) = corners.into().clamped(r.w, r.h);
        let brush = self.brush(color);
        // SAFETY: as in `fill`.
        unsafe {
            if c == [c[0]; 4] {
                let rr = D2D1_ROUNDED_RECT { rect: d2d_rect(r), radiusX: c[0], radiusY: c[0] };
                self.dc.DrawRoundedRectangle(&rr, brush, width, None);
            } else if let Some(g) = self.path(r, c) {
                self.dc.DrawGeometry(&g, brush, width, None);
            }
        }
    }

    fn path(&self, r: Rect, [tl, tr, br, bl]: [f32; 4]) -> Option<ID2D1Geometry> {
        // SAFETY: standard geometry construction.
        unsafe {
            let g = self.gfx.d2d_factory.CreatePathGeometry().ok()?;
            let sink = g.Open().ok()?;
            let v = |x: f32, y: f32| Vector2 { X: x, Y: y };
            let arc = |x: f32, y: f32, radius: f32| D2D1_ARC_SEGMENT {
                point: v(x, y),
                size: D2D_SIZE_F { width: radius, height: radius },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            };
            sink.BeginFigure(v(r.x + tl, r.y), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(v(r.right() - tr, r.y));
            sink.AddArc(&arc(r.right(), r.y + tr, tr));
            sink.AddLine(v(r.right(), r.bottom() - br));
            sink.AddArc(&arc(r.right() - br, r.bottom(), br));
            sink.AddLine(v(r.x + bl, r.bottom()));
            sink.AddArc(&arc(r.x, r.bottom() - bl, bl));
            sink.AddLine(v(r.x, r.y + tl));
            sink.AddArc(&arc(r.x + tl, r.y, tl));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close().ok()?;
            g.cast().ok()
        }
    }

    pub fn circle(&self, center: Point, radius: f32, color: Color) {
        self.fill(rect(center.x - radius, center.y - radius, radius * 2.0, radius * 2.0), radius, color);
    }

    /// A progress line whose played part is a travelling sine wave.
    pub fn wave(&self, r: Rect, amplitude: f32, wavelength: f32, phase: f32, width: f32, color: Color) {
        if r.w <= 0.0 {
            return;
        }
        // SAFETY: standard geometry construction and drawing, as in `path` and `fill`.
        unsafe {
            let Ok(g) = self.gfx.d2d_factory.CreatePathGeometry() else { return };
            let Ok(sink) = g.Open() else { return };
            let mid = r.center().y;
            let at = |x: f32| {
                // The wave flattens at both ends so that it meets the handle on the axis.
                let edge = (x / 12.0).min((r.w - x) / 12.0).clamp(0.0, 1.0);
                let y = (x / wavelength * std::f32::consts::TAU + phase).sin() * amplitude * edge;
                Vector2 { X: r.x + x, Y: mid + y }
            };
            sink.BeginFigure(at(0.0), D2D1_FIGURE_BEGIN_HOLLOW);
            let mut x = 0.0;
            while x < r.w {
                x = (x + 2.0).min(r.w);
                sink.AddLine(at(x));
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                self.dc.DrawGeometry(&g, self.brush(color), width, None);
            }
        }
        let cap = width / 2.0;
        self.circle(point(r.x, r.center().y), cap, color);
    }

    /// An open arc. Angles are in turns, clockwise from the top.
    pub fn arc(&self, center: Point, radius: f32, from: f32, to: f32, width: f32, color: Color) {
        let sweep = to - from;
        if sweep <= 0.001 {
            return;
        }
        let at = |turn: f32| {
            let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
            point(center.x + sin * radius, center.y - cos * radius)
        };
        // SAFETY: standard geometry construction and drawing.
        unsafe {
            let Ok(g) = self.gfx.d2d_factory.CreatePathGeometry() else { return };
            let Ok(sink) = g.Open() else { return };
            let v = |p: Point| Vector2 { X: p.x, Y: p.y };
            sink.BeginFigure(v(at(from)), D2D1_FIGURE_BEGIN_HOLLOW);
            // Two halves, because one arc segment cannot describe a full circle.
            for end in [from + sweep / 2.0, to] {
                sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: v(at(end)),
                    size: D2D_SIZE_F { width: radius, height: radius },
                    rotationAngle: 0.0,
                    sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                    arcSize: D2D1_ARC_SIZE_SMALL,
                });
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                self.dc.DrawGeometry(&g, self.brush(color), width, None);
            }
        }
        self.circle(at(from), width / 2.0, color);
        self.circle(at(to), width / 2.0, color);
    }

    /// A line through these points, with round corners and ends. It is drawn in one piece, so that it can be transparent.
    pub fn polyline(&self, points: &[Point], width: f32, color: Color) {
        let [first, rest @ ..] = points else { return };
        // SAFETY: standard geometry construction and drawing.
        unsafe {
            let Ok(g) = self.gfx.d2d_factory.CreatePathGeometry() else { return };
            let Ok(sink) = g.Open() else { return };
            let v = |p: &Point| Vector2 { X: p.x, Y: p.y };
            sink.BeginFigure(v(first), D2D1_FIGURE_BEGIN_HOLLOW);
            // A line without a length is drawn as a dot.
            sink.AddLines(&if rest.is_empty() { vec![v(first)] } else { rest.iter().map(v).collect::<Vec<_>>() });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            let round = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                ..Default::default()
            };
            let factory: &ID2D1Factory = &self.gfx.d2d_factory;
            if sink.Close().is_ok()
                && let Ok(style) = factory.CreateStrokeStyle(&round, None)
            {
                self.dc.DrawGeometry(&g, self.brush(color), width, &style);
            }
        }
    }

    /// A closed shape through these points.
    pub fn shape(&self, points: &[Point], color: Color) {
        let [first, rest @ ..] = points else { return };
        // SAFETY: standard geometry construction and drawing.
        unsafe {
            let Ok(g) = self.gfx.d2d_factory.CreatePathGeometry() else { return };
            let Ok(sink) = g.Open() else { return };
            let v = |p: &Point| Vector2 { X: p.x, Y: p.y };
            sink.BeginFigure(v(first), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(&rest.iter().map(v).collect::<Vec<_>>());
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                self.dc.FillGeometry(&g, self.brush(color), None);
            }
        }
    }

    fn stops(&self, stops: &[(f32, Color)]) -> Option<ID2D1GradientStopCollection> {
        let stop = |s: &(f32, Color)| D2D1_GRADIENT_STOP { position: s.0, color: d2d_color(s.1, self.alpha) };
        let stops: Vec<_> = stops.iter().map(stop).collect();
        // SAFETY: Direct2D copies the stops.
        unsafe { self.target().CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }.ok()
    }

    /// Fills a rectangle with a transition. `turns` is its direction, clockwise from downwards.
    pub fn gradient(&self, r: Rect, from: Color, to: Color, turns: f32) {
        let Some(stops) = self.stops(&[(0.0, from), (1.0, to)]) else { return };
        let (sin, cos) = (turns * std::f32::consts::TAU).sin_cos();
        // The corners get the pure colours, whatever the direction is.
        let reach = (r.w * sin.abs() + r.h * cos.abs()) / 2.0;
        let c = r.center();
        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: Vector2 { X: c.x + sin * reach, Y: c.y - cos * reach },
            endPoint: Vector2 { X: c.x - sin * reach, Y: c.y + cos * reach },
        };
        // SAFETY: drawing inside BeginDraw/EndDraw.
        unsafe {
            if let Ok(brush) = self.target().CreateLinearGradientBrush(&line, None, &stops) {
                self.dc.FillRectangle(&d2d_rect(r), &brush);
            }
        }
    }

    /// A soft light: the colour in the middle, nothing at the edge.
    pub fn glow(&self, center: Point, radius: f32, color: Color) {
        // Flat in the middle and at the edge, or the edge would show.
        let fade = [(0.0, 1.0), (0.2, 0.9), (0.4, 0.65), (0.6, 0.35), (0.8, 0.1), (1.0, 0.0)];
        let Some(stops) = self.stops(&fade.map(|(at, strength)| (at, color.alpha(strength)))) else { return };
        let at = Vector2 { X: center.x, Y: center.y };
        let round = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
            center: at,
            gradientOriginOffset: Vector2::default(),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: drawing inside BeginDraw/EndDraw.
        unsafe {
            if let Ok(brush) = self.target().CreateRadialGradientBrush(&round, None, &stops) {
                self.dc.FillEllipse(&D2D1_ELLIPSE { point: at, radiusX: radius, radiusY: radius }, &brush);
            }
        }
    }

    /// Soft shadow under a surface that floats over other content.
    pub fn shadow(&self, r: Rect, radius: f32, strength: f32) {
        // shortcut: stacked translucent shapes instead of a blur, enough for one shadow per panel;
        // use a cached blurred bitmap if many surfaces need shadows.
        const STEPS: i32 = 14;
        for i in 0..STEPS {
            let spread = 20.0 * (1.0 - i as f32 / STEPS as f32).powi(2);
            let shape = rect(r.x - spread, r.y - spread + 4.0, r.w + 2.0 * spread, r.h + 2.0 * spread);
            self.fill(shape, radius + spread, self.s.shadow.alpha(0.013 * strength));
        }
    }

    /// One line, centred vertically in `r`, cut with an ellipsis if too long. Returns its width.
    pub fn text(&mut self, r: Rect, text: &str, style: TextStyle, color: Color, align: Align) -> f32 {
        self.paragraph(rect(r.x, r.y + (r.h - style.line) / 2.0, r.w, style.line), text, style, color, align, 1)
    }

    /// Wrapped text from the top of `r`, up to `lines` lines. Returns the width of the text.
    pub fn paragraph(&mut self, r: Rect, text: &str, style: TextStyle, color: Color, align: Align, lines: u32) -> f32 {
        if text.is_empty() || self.hidden(r) {
            return 0.0;
        }
        let Some(layout) = self.gfx.text_layout(text, style, r.w, align, lines) else { return 0.0 };
        if self.mem.accessible && !self.input_off {
            self.mem.labels.push((r.intersect(self.clip), text.to_owned()));
        }
        // SAFETY: drawing inside BeginDraw/EndDraw.
        unsafe {
            let options = D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_CLIP;
            let origin = Vector2 { X: r.x, Y: r.y };
            self.target().DrawTextLayout(origin, &layout.raw, self.brush(color), options);
        }
        layout.width.min(r.w)
    }

    /// Height that `paragraph` needs.
    pub fn paragraph_height(&self, width: f32, text: &str, style: TextStyle, lines: u32) -> f32 {
        self.gfx.text_layout(text, style, width, Align::Start, lines).map_or(0.0, |l| l.height.min(style.line * lines as f32))
    }

    /// An icon centred in `r`. `fill` goes from outlined (0) to filled (1).
    pub fn icon(&self, r: Rect, icon: Icon, size: f32, fill: f32, color: Color) {
        let at = r.centered(size, size);
        if self.hidden(at) {
            return;
        }
        let Some(layout) = self.gfx.icon_layout(icon, size, fill, 400.0) else { return };
        // SAFETY: drawing inside BeginDraw/EndDraw.
        unsafe {
            let origin = Vector2 { X: at.x, Y: at.y };
            self.target().DrawTextLayout(origin, &layout.raw, self.brush(color), D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
    }

    /// Fills `r` with the image, cropped to keep its proportions.
    pub fn image(&self, bitmap: &ID2D1Bitmap1, r: Rect, corners: impl Into<Corners>, opacity: f32) {
        if self.hidden(r) {
            return;
        }
        let Some(brush) = self.picture_brush(bitmap, r, opacity) else { return };
        let Corners(c) = corners.into().clamped(r.w, r.h);
        let rr = D2D1_ROUNDED_RECT { rect: d2d_rect(r), radiusX: c[0], radiusY: c[0] };
        // SAFETY: drawing inside BeginDraw/EndDraw.
        unsafe { self.dc.FillRoundedRectangle(&rr, &brush) };
    }

    /// One line as [`Self::text`] draws it, but cut out of a picture and the place where it lies.
    pub fn text_of_picture(&self, r: Rect, text: &str, style: TextStyle, align: Align, picture: (&ID2D1Bitmap1, Rect), opacity: f32) {
        let Some(brush) = self.picture_brush(picture.0, picture.1, opacity) else { return };
        let Some(layout) = self.gfx.text_layout(text, style, r.w, align, 1) else { return };
        let origin = Vector2 { X: r.x, Y: r.y + (r.h - style.line) / 2.0 };
        // SAFETY: drawing inside BeginDraw/EndDraw.
        unsafe { self.target().DrawTextLayout(origin, &layout.raw, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP) };
    }

    /// Paints with a picture that fills `r`.
    fn picture_brush(&self, bitmap: &ID2D1Bitmap1, r: Rect, opacity: f32) -> Option<ID2D1BitmapBrush1> {
        // SAFETY: the bitmap belongs to the same device.
        unsafe {
            let size = bitmap.GetSize();
            let zoom = (r.w / size.width).max(r.h / size.height);
            let matrix = Matrix3x2 {
                M11: zoom,
                M12: 0.0,
                M21: 0.0,
                M22: zoom,
                M31: r.x + (r.w - size.width * zoom) / 2.0,
                M32: r.y + (r.h - size.height * zoom) / 2.0,
            };
            let extend = D2D1_BITMAP_BRUSH_PROPERTIES1 {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC,
            };
            let props = D2D1_BRUSH_PROPERTIES { opacity: opacity * self.alpha, transform: matrix };
            self.dc.CreateBitmapBrush(bitmap, Some(&extend), Some(&props)).ok()
        }
    }

    // ---- scopes ----------------------------------------------------------------------------

    /// Multiplies the opacity of everything drawn inside.
    pub fn with_alpha<T>(&mut self, alpha: f32, draw: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.alpha;
        self.alpha = before * alpha.clamp(0.0, 1.0);
        let result = draw(self);
        self.alpha = before;
        result
    }

    /// Scales everything drawn inside around `origin`. Hit regions do not change.
    pub fn with_scale<T>(&mut self, scale: f32, origin: Point, draw: impl FnOnce(&mut Self) -> T) -> T {
        let b = self.base;
        let moved = Matrix3x2 {
            M11: b.M11 * scale,
            M22: b.M22 * scale,
            M31: b.M31 + b.M11 * origin.x * (1.0 - scale),
            M32: b.M32 + b.M22 * origin.y * (1.0 - scale),
            ..b
        };
        // SAFETY: drawing state of the current context.
        unsafe { self.dc.SetTransform(&moved) };
        self.base = moved;
        // What can be seen, in the numbers that are drawn with now. Smaller content reaches further.
        let clip = self.clip;
        if scale > 0.0 {
            let to = |v: f32, from: f32| from + (v - from) / scale;
            self.clip = rect(to(clip.x, origin.x), to(clip.y, origin.y), clip.w / scale, clip.h / scale);
        }
        let result = draw(self);
        self.clip = clip;
        self.base = b;
        // SAFETY: as above.
        unsafe { self.dc.SetTransform(&b) };
        result
    }

    /// Turns everything drawn inside around `origin`, clockwise. Hit regions do not change.
    pub fn with_turn<T>(&mut self, turns: f32, origin: Point, draw: impl FnOnce(&mut Self) -> T) -> T {
        let b = self.base;
        let (sin, cos) = (turns * std::f32::consts::TAU).sin_cos();
        let (x, y) = (origin.x - origin.x * cos + origin.y * sin, origin.y - origin.x * sin - origin.y * cos);
        let turned = Matrix3x2 {
            M11: cos * b.M11,
            M12: sin * b.M22,
            M21: -sin * b.M11,
            M22: cos * b.M22,
            M31: x * b.M11 + b.M31,
            M32: y * b.M22 + b.M32,
        };
        // SAFETY: drawing state of the current context.
        unsafe { self.dc.SetTransform(&turned) };
        self.base = turned;
        let result = draw(self);
        self.base = b;
        // SAFETY: as above.
        unsafe { self.dc.SetTransform(&b) };
        result
    }

    /// Clips drawing and input to a rectangle.
    pub fn with_clip<T>(&mut self, r: Rect, draw: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.clip;
        self.clip = before.intersect(r);
        // SAFETY: every push is popped below.
        unsafe { self.dc.PushAxisAlignedClip(&d2d_rect(r), D2D1_ANTIALIAS_MODE_ALIASED) };
        let result = draw(self);
        // SAFETY: see above.
        unsafe { self.dc.PopAxisAlignedClip() };
        self.clip = before;
        result
    }

    /// Clips drawing and input to a rounded shape. Costs an offscreen layer, so use it sparingly.
    pub fn with_shape<T>(&mut self, r: Rect, corners: impl Into<Corners>, draw: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.clip;
        self.clip = before.intersect(r);
        let shape = self.path(r, corners.into().clamped(r.w, r.h).0);
        // SAFETY: every push is popped below. The geometry reference in the parameters is released
        // by hand, because the generated struct does not drop it.
        unsafe {
            let mut params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: d2d_rect(r),
                geometricMask: std::mem::ManuallyDrop::new(shape),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: 0.0, M32: 0.0 },
                opacity: 1.0,
                opacityBrush: std::mem::ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.dc.PushLayer(&params, None);
            let result = draw(self);
            self.target().PopLayer();
            std::mem::ManuallyDrop::drop(&mut params.geometricMask);
            self.clip = before;
            result
        }
    }

    // ---- shared behaviour ------------------------------------------------------------------

    /// Hover, press, ripple and focus feedback in the content colour.
    pub fn state_layer(&mut self, resp: &Response, r: Rect, corners: impl Into<Corners>, color: Color) {
        let corners = corners.into();
        let hover = self.spring(resp.id, 250, f32::from(u8::from(resp.hovered)), motion::DEFAULT_EFFECTS);
        if hover > 0.0 {
            self.fill(r, corners, color.alpha(state::HOVER * hover));
        }
        if let Some(ripple) = self.mem.ripples.get(&resp.id).copied() {
            let reach = r.w.hypot(r.h);
            let t = (self.now - ripple.start).as_secs_f32() * self.motion.speed / 0.45;
            // Emphasised deceleration, close enough to the token curve for a growing circle.
            let grown = 1.0 - (1.0 - t.min(1.0)).powi(3);
            let fade = ripple.released.map_or(0.0, |at| {
                let since = at.max(ripple.start + Duration::from_millis(200));
                self.now.saturating_duration_since(since).as_secs_f32() * self.motion.speed / 0.25
            });
            if fade >= 1.0 {
                self.mem.ripples.remove(&resp.id);
            } else {
                self.mem.animating = true;
                let tint = color.alpha(state::PRESS * (1.0 - fade));
                if self.motion.reduced {
                    self.fill(r, corners, tint);
                } else {
                    self.with_shape(r, corners, |ui| ui.circle(ripple.at, reach * (0.15 + 0.85 * grown), tint));
                }
            }
        }
        if resp.focus_visible {
            let Corners(c) = corners.clamped(r.w, r.h);
            self.stroke(r.inset(-4.0), Corners(c.map(|r| r + 4.0)), 2.5, self.s.secondary);
        }
    }

    /// A vertically scrolling region. `content` draws with the given offset already applied to `y`.
    pub fn scroll(&mut self, id: Id, view: Rect, height: f32, content: impl FnOnce(&mut Self, Rect)) {
        const TARGET: u8 = 251;
        let max = (height - view.h).max(0.0);
        let resp = self.interact(id, view, Sense::WHEEL, Info { role: Role::GenericContainer, label: "", toggled: None, value: None });
        let mut target = self.mem.springs.get(&(id, TARGET)).map_or(0.0, |s| s.0.target);
        let page = f32::from(u8::from(self.take_key(VK_NEXT))) - f32::from(u8::from(self.take_key(VK_PRIOR)));
        target = (target - resp.wheel * 96.0 + page * view.h * 0.85).clamp(0.0, max);
        let offset = self.spring(id, TARGET, target, motion::SLOW_EFFECTS).clamp(0.0, max);
        let first = self.mem.next.len();
        let outer = std::mem::replace(&mut self.in_scroll, true);
        self.with_clip(view, |ui| content(ui, rect(view.x, view.y - offset, view.w, height)));
        self.in_scroll = outer;
        if self.mem.reveal
            && let Some(h) = self.mem.next[first..].iter().find(|h| h.id == self.mem.focus)
        {
            let (top, bottom) = (h.top - view.y + offset - 24.0, h.bottom - view.y + offset + 24.0);
            self.mem.reveal = false;
            self.scroll_into_view(id, view.h, top, bottom);
            self.redraw();
        }
        if max > 0.0 {
            let bar_id = id.wrapping_add(1);
            let track = rect(view.right() - 10.0, view.y + 4.0, 10.0, view.h - 8.0);
            let length = (track.h * view.h / height).max(32.0);
            let thumb = rect(track.x, track.y + (track.h - length) * offset / max, track.w, length);
            let drag =
                self.interact(bar_id, track, Sense::DRAG, Info { role: Role::GenericContainer, label: "", toggled: None, value: None });
            if let Some(p) = drag.drag {
                let to = ((p.y - track.y - length / 2.0) / (track.h - length).max(1.0)).clamp(0.0, 1.0) * max;
                self.scroll_to(id, to);
                self.redraw();
            }
            let wide = self.spring(bar_id, 0, if drag.hovered || drag.drag.is_some() { 6.0 } else { 3.0 }, motion::FAST_SPATIAL);
            let shape = rect(thumb.right() - wide - 2.0, thumb.y, wide, thumb.h);
            self.fill(shape, wide, self.s.on_surface_variant.alpha(0.4));
        }
    }

    /// Scrolls so that `offset` is at the top, as far as the content allows.
    pub fn scroll_to(&mut self, id: Id, offset: f32) {
        self.mem.springs.entry((id, 251)).or_insert_with(|| (Spring::at(0.0), 0)).0.retarget(offset.max(0.0));
    }

    /// Where a scrolling region is, or is going to.
    pub fn scroll_target(&self, id: Id) -> f32 {
        self.mem.springs.get(&(id, 251)).map_or(0.0, |s| s.0.target)
    }

    /// Scrolls just far enough to show the content between `top` and `bottom`.
    pub fn scroll_into_view(&mut self, id: Id, view_height: f32, top: f32, bottom: f32) {
        let now = self.mem.springs.get(&(id, 251)).map_or(0.0, |s| s.0.target);
        if top < now {
            self.scroll_to(id, top);
        } else if bottom > now + view_height {
            self.scroll_to(id, bottom - view_height);
        }
    }

    /// A single-line editor without decoration. Returns whether the text changed.
    pub fn edit(&mut self, field: Id, r: Rect, value: &mut String, hint: &str, style: TextStyle) -> bool {
        self.edit_as(field, r, value, hint, style, false)
    }

    /// `secret` shows dots and keeps the text away from the clipboard and from assistive technology.
    pub fn edit_as(&mut self, field: Id, r: Rect, value: &mut String, hint: &str, style: TextStyle, secret: bool) -> bool {
        let resp = self.interact(
            field,
            r,
            Sense::TEXT | Sense::DRAG,
            Info { role: if secret { Role::PasswordInput } else { Role::TextInput }, label: hint, toggled: None, value: None },
        );
        let focused = self.mem.focus == field;
        let mut e = self.mem.edits.remove(&field).unwrap_or_default();
        let snap = |i: usize, v: &str| {
            let mut i = i.min(v.len());
            while !v.is_char_boundary(i) {
                i -= 1;
            }
            i
        };
        (e.caret, e.anchor) = (snap(e.caret, value), snap(e.anchor, value));
        let mut changed = false;
        if focused {
            let keys = std::mem::take(&mut self.mem.keys);
            let typed = std::mem::take(&mut self.mem.text);
            let acted = !keys.is_empty() || !typed.is_empty();
            for k in keys {
                if !(secret && k.ctrl && matches!(k.code, VK_C | VK_X)) {
                    changed |= edit_key(&mut e, value, k, &mut self.mem.keys);
                }
            }
            if !typed.is_empty() {
                replace_selection(&mut e, value, &typed);
                changed = true;
            }
            if acted || e.blink.is_none() {
                e.blink = Some(self.now);
            }
            self.mem.again |= acted;
        } else {
            e.blink = None;
        }
        const DOT: &str = "•";
        let shown = if secret { DOT.repeat(value.chars().count()) } else { value.clone() };
        let layout = self.gfx.text_layout(&shown, style, f32::INFINITY, Align::Start, 1);
        let x_of = |i: usize| {
            let (mut x, mut y, mut m) = (0.0, 0.0, Default::default());
            let at = if secret { value[..i].chars().count() } else { value[..i].encode_utf16().count() } as u32;
            if let Some(l) = &layout {
                // SAFETY: plain query with live out-pointers.
                unsafe {
                    let _ = l.raw.HitTestTextPosition(at, false, &mut x, &mut y, &mut m);
                }
            }
            x
        };
        if let (Some(p), Some(l)) = (resp.drag, &layout) {
            let (mut trailing, mut inside, mut m) = Default::default();
            // SAFETY: plain query with live out-pointers.
            unsafe {
                let _ = l.raw.HitTestPoint(p.x - r.x + e.scroll, 1.0, &mut trailing, &mut inside, &mut m);
            }
            let unit = m.textPosition + if trailing.as_bool() { m.length } else { 0 };
            let mut units = 0;
            let index = value.char_indices().find(|(_, c)| {
                let here = units >= unit;
                units += if secret { 1 } else { c.len_utf16() as u32 };
                here
            });
            e.caret = index.map_or(value.len(), |(i, _)| i);
            if self.mem.press_began {
                e.anchor = e.caret;
            }
        }
        let caret_x = x_of(e.caret);
        e.scroll = e.scroll.min(caret_x).max(caret_x - r.w + 2.0).max(0.0);
        let line = rect(r.x, r.y + (r.h - style.line) / 2.0, r.w, style.line);
        self.with_clip(r.inset_xy(-1.0, 0.0), |ui| {
            if value.is_empty() {
                ui.text(r, hint, style, ui.s.on_surface_variant, Align::Start);
            }
            if focused && e.caret != e.anchor {
                let (a, b) = (x_of(e.caret.min(e.anchor)), x_of(e.caret.max(e.anchor)));
                ui.fill(rect(line.x + a - e.scroll, line.y, b - a, line.h), 4.0, ui.s.primary.alpha(0.3));
            }
            let width = layout.as_ref().map_or(0.0, |l| l.width) + 4.0;
            ui.text(rect(r.x - e.scroll, r.y, width, r.h), &shown, style, ui.s.on_surface, Align::Start);
            if let Some(since) = e.blink {
                let phase = (ui.now - since).as_millis() % 1060;
                if phase < 530 {
                    let x = line.x + caret_x - e.scroll;
                    ui.fill(rect(x, line.y + 1.0, 2.0, line.h - 2.0), 1.0, ui.s.primary);
                }
                ui.wake_after(Duration::from_millis(530 - phase as u64 % 530));
            }
        });
        self.mem.edits.insert(field, e);
        changed
    }
}

fn replace_selection(e: &mut Edit, value: &mut String, with: &str) {
    let (a, b) = (e.caret.min(e.anchor), e.caret.max(e.anchor));
    value.replace_range(a..b, with);
    e.caret = a + with.len();
    e.anchor = e.caret;
}

/// Applies an editing key. Keys that mean nothing here go to `rest`.
fn edit_key(e: &mut Edit, value: &mut String, k: Key, rest: &mut Vec<Key>) -> bool {
    let prev = |i: usize| value[..i].char_indices().next_back().map_or(0, |(i, _)| i);
    let next = |i: usize| value[i..].chars().next().map_or(i, |c| i + c.len_utf8());
    let word_start = |i: usize| {
        let head = value[..i].trim_end();
        head.rfind(char::is_whitespace).map_or(0, |p| p + head[p..].chars().next().map_or(1, char::len_utf8))
    };
    let word_end = |i: usize| {
        let tail = &value[i..];
        let skip = tail.len() - tail.trim_start().len();
        tail[skip..].find(char::is_whitespace).map_or(value.len(), |p| i + skip + p)
    };
    let selected = e.caret != e.anchor;
    let moved = match k.code {
        VK_LEFT if selected && !k.shift => e.caret.min(e.anchor),
        VK_RIGHT if selected && !k.shift => e.caret.max(e.anchor),
        VK_LEFT => {
            if k.ctrl {
                word_start(e.caret)
            } else {
                prev(e.caret)
            }
        }
        VK_RIGHT => {
            if k.ctrl {
                word_end(e.caret)
            } else {
                next(e.caret)
            }
        }
        VK_HOME => 0,
        VK_END => value.len(),
        VK_BACK | VK_DELETE => {
            if !selected {
                e.anchor = match (k.code, k.ctrl) {
                    (VK_BACK, false) => prev(e.caret),
                    (VK_BACK, true) => word_start(e.caret),
                    (_, false) => next(e.caret),
                    (_, true) => word_end(e.caret),
                };
            }
            let changed = e.anchor != e.caret;
            replace_selection(e, value, "");
            return changed;
        }
        VK_A if k.ctrl => {
            (e.anchor, e.caret) = (0, value.len());
            return false;
        }
        VK_C | VK_X if k.ctrl => {
            let part = value[e.caret.min(e.anchor)..e.caret.max(e.anchor)].to_owned();
            if part.is_empty() {
                return false;
            }
            crate::clipboard::set_text(&part);
            if k.code == VK_X {
                replace_selection(e, value, "");
            }
            return k.code == VK_X;
        }
        VK_V if k.ctrl => {
            let Some(text) = crate::clipboard::text() else { return false };
            let line: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
            replace_selection(e, value, line.trim());
            return true;
        }
        _ => {
            rest.push(k);
            return false;
        }
    };
    e.caret = moved;
    if !k.shift {
        e.anchor = moved;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Key {
        Key { code, ctrl, shift, alt: false }
    }

    fn hit(id: Id, r: Rect, sense: Sense) -> Hit {
        Hit { id, rect: r, top: r.y, bottom: r.bottom(), sense, role: Role::Button, label: String::new(), toggled: None, value: None }
    }

    #[test]
    fn editing_respects_characters_and_words() {
        let mut v = String::from("héllo wörld");
        let mut e = Edit { caret: v.len(), anchor: v.len(), ..Default::default() };
        let mut rest = vec![];
        edit_key(&mut e, &mut v, key(VK_LEFT, true, true), &mut rest);
        assert_eq!(&v[e.caret..e.anchor], "wörld");
        replace_selection(&mut e, &mut v, "é");
        assert_eq!(v, "héllo é");
        assert!(edit_key(&mut e, &mut v, key(VK_BACK, false, false), &mut rest));
        assert!(edit_key(&mut e, &mut v, key(VK_BACK, true, false), &mut rest));
        assert_eq!(v, "");
        assert!(!edit_key(&mut e, &mut v, key(VK_BACK, false, false), &mut rest));
        edit_key(&mut e, &mut v, key(VK_DOWN, false, false), &mut rest);
        assert_eq!(rest.len(), 1);
    }

    #[test]
    fn click_needs_press_and_release_on_the_same_region() {
        let mut m = Memory {
            hits: vec![hit(1, rect(0.0, 0.0, 10.0, 10.0), Sense::CLICK), hit(2, rect(20.0, 0.0, 10.0, 10.0), Sense::CLICK)],
            ..Default::default()
        };
        m.input(Event::PointerDown(Button::Left, point(5.0, 5.0)));
        m.input(Event::PointerUp(Button::Left, point(25.0, 5.0)));
        assert_eq!(m.clicked, None);
        m.input(Event::PointerDown(Button::Left, point(5.0, 5.0)));
        m.input(Event::PointerUp(Button::Left, point(6.0, 5.0)));
        assert_eq!(m.clicked, Some((1, Button::Left)));
        // A layout that just changed under the pointer ignores presses for a moment.
        m.clicked = None;
        m.calm_until = Some(Instant::now() + Duration::from_secs(60));
        m.input(Event::PointerDown(Button::Left, point(5.0, 5.0)));
        m.input(Event::PointerUp(Button::Left, point(5.0, 5.0)));
        assert_eq!(m.clicked, None);
    }

    #[test]
    fn the_last_drawn_region_is_on_top_and_wheel_passes_through_it() {
        let area = rect(0.0, 0.0, 10.0, 10.0);
        let mut m = Memory { hits: vec![hit(1, area, Sense::WHEEL), hit(2, area, Sense::CLICK)], ..Default::default() };
        m.input(Event::PointerMove(point(5.0, 5.0)));
        assert_eq!(m.hot, 2);
        m.input(Event::Wheel(point(5.0, 5.0), 1.0));
        assert_eq!(m.wheel, Some((1, 1.0)));
    }

    #[test]
    fn an_interrupted_press_leaves_nothing_running() {
        let hits = || vec![hit(1, rect(0.0, 0.0, 10.0, 10.0), Sense::CLICK), hit(2, rect(20.0, 0.0, 10.0, 10.0), Sense::CLICK)];
        // A second button, or losing the mouse, ends the first press.
        for end in [Event::PointerDown(Button::Right, point(25.0, 5.0)), Event::PointerCancel] {
            let mut m = Memory { hits: hits(), ..Default::default() };
            m.input(Event::PointerDown(Button::Left, point(5.0, 5.0)));
            m.input(end);
            assert!(m.ripples.values().all(|r| r.released.is_some()));
            m.input(Event::PointerUp(Button::Left, point(5.0, 5.0)));
            assert_eq!(m.clicked, None);
        }
        // The cancel that follows every normal release must not undo the click.
        let mut m = Memory { hits: hits(), ..Default::default() };
        m.input(Event::PointerDown(Button::Left, point(5.0, 5.0)));
        m.input(Event::PointerUp(Button::Left, point(5.0, 5.0)));
        m.input(Event::PointerCancel);
        assert_eq!(m.clicked, Some((1, Button::Left)));
    }

    #[test]
    fn tab_walks_the_regions_in_order() {
        let area = rect(0.0, 0.0, 10.0, 10.0);
        let mut m =
            Memory { hits: vec![hit(1, area, Sense::CLICK), hit(9, area, Sense::HOVER), hit(2, area, Sense::CLICK)], ..Default::default() };
        let mut order = vec![];
        for back in [false, false, false, true] {
            m.move_focus(back);
            order.push(m.focus);
        }
        assert_eq!(order, [1, 2, 1, 2]);
    }
}
