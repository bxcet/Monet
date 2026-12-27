//! The icons on the desktop: a folder without a window around it, in which every file has its place. `monet --desktop` runs it as a
//! process of its own, for the reasons of ADR 7. What can be done with files is the same code as in the windows of Files.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

use monet_material::{Color, Scheme, shape, text};
use monet_platform::{icons::IconSource, listing::Entry};
use monet_ui::{Align, Icon, Info, Point, Rect, Role, Sense, Ui, id, modifiers, point, rect};
use serde::{Deserialize, Serialize};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use super::{
    About, Act, MenuItem, OpenMenu, Pane, State,
    pane::Clicked,
    view::{self, Picture},
};
use crate::{
    app::double_click_time,
    cards,
    config::{Arrange, Config, DeskIcons, IconStyle, write_atomic},
};

const FILE: &str = "desktop.toml";
/// Stands for the Recycle Bin among the names. No file can be called like that.
pub const BIN: &str = "::bin";
/// What Explorer calls it.
const BIN_OF_WINDOWS: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
const EDGE: f32 = 16.0;

/// For icons without room. No click, frame or key gets there.
const NOWHERE: Rect = Rect { x: -1e6, y: -1e6, w: 0.0, h: 0.0 };

/// Column and row in the grid. Not whole numbers when icons do not snap to it.
type Place = [f32; 2];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    places: BTreeMap<String, Place>,
}

pub struct Desk {
    pub icons: DeskIcons,
    saved: Saved,
    /// The places that Explorer has are not known yet.
    pub adopting: bool,
    /// Areas of the widgets in dp, which icons keep away from.
    widgets: Vec<Rect>,
    /// Explorer did not say where its icons are, so nothing is kept until the user moves something.
    provisional: bool,
    /// Where each name is shown now.
    now: BTreeMap<String, Place>,
    /// How many there is no room for, and where that is said.
    more: Option<(usize, Rect)>,
    /// Where each entry was drawn last. Those without room are nowhere.
    drawn: Vec<Rect>,
    /// Columns and rows, and the size of a cell.
    grid: ((usize, usize), (f32, f32)),
    /// Where the mouse was when dragging began.
    from: Option<Point>,
    new_at: Option<Point>,
    /// Files that were dropped at a place and are not in the list yet.
    coming: Vec<(String, Place)>,
    /// Things in the Recycle Bin.
    pub bin: u64,
    bin_chosen: bool,
    /// The ring of the keyboard is on it.
    bin_focused: bool,
}

/// Which cells are taken when something lies at a place.
fn cells(p: Place) -> impl Iterator<Item = (i32, i32)> {
    let range = |v: f32| (v + 0.05).floor() as i32..=(v - 0.05).ceil() as i32;
    let rows = range(p[1]);
    range(p[0]).flat_map(move |x| rows.clone().map(move |y| (x, y)))
}

/// A place for each name: the one it has, otherwise the first free cell from the upper left corner down. `ordered` ignores the places.
/// When there are more names than cells, some get none, and the second value is the cell that says so.
fn arrange(
    names: &[&str],
    places: &BTreeMap<String, Place>,
    (columns, rows): (usize, usize),
    blocked: &[(i32, i32)],
    ordered: bool,
) -> (Vec<Option<Place>>, Option<Place>) {
    let mut taken: Vec<(i32, i32)> = blocked.to_vec();
    let inside = |p: &Place| (0.0..=columns as f32 - 1.0).contains(&p[0]) && (0.0..=rows as f32 - 1.0).contains(&p[1]);
    // Under a widget nobody could reach it.
    let fits = |p: &Place| inside(p) && !cells(*p).any(|c| blocked.contains(&c));
    let mut out: Vec<Option<Place>> = names.iter().map(|n| places.get(*n).copied().filter(|p| !ordered && fits(p))).collect();
    for i in 0..out.len() {
        let Some(p) = out[i] else { continue };
        let whole = p.iter().all(|v| v.fract() == 0.0);
        // Two on one cell happen after the grid was changed. Free places may overlap, because somebody put them so.
        if whole && out[..i].contains(&Some(p)) {
            out[i] = None;
        } else {
            taken.extend(cells(p));
        }
    }
    let all = (0..columns as i32).flat_map(|x| (0..rows as i32).map(move |y| (x, y)));
    let mut free: Vec<(i32, i32)> = all.filter(|c| !taken.contains(c)).collect();
    let place = |c: (i32, i32)| [c.0 as f32, c.1 as f32];
    let surplus = out.iter().filter(|p| p.is_none()).count() > free.len();
    let more = surplus.then(|| free.pop().map_or([columns as f32 - 1.0, rows as f32 - 1.0], place));
    let mut free = free.into_iter();
    for p in out.iter_mut().filter(|p| p.is_none()) {
        *p = free.next().map(place);
    }
    (out, more)
}

/// The free cell that is nearest to a place.
fn nearest(to: Place, taken: &[(i32, i32)], (columns, rows): (usize, usize)) -> Place {
    let far = |c: &(i32, i32)| (c.0 as f32 - to[0]).hypot(c.1 as f32 - to[1]);
    let all = (0..columns as i32).flat_map(|x| (0..rows as i32).map(move |y| (x, y)));
    let best = all.filter(|c| !taken.contains(c)).min_by(|a, b| far(a).total_cmp(&far(b)));
    best.map_or(to, |c| [c.0 as f32, c.1 as f32])
}

/// Which of these areas one gets to with an arrow key.
fn neighbour(all: &[Rect], from: usize, (dx, dy): (f32, f32)) -> Option<usize> {
    let a = all.get(from)?.center();
    let cost = |r: &Rect| {
        let c = r.center();
        let (x, y) = (c.x - a.x, c.y - a.y);
        let (along, across) = (x * dx + y * dy, (x * dy).abs() + (y * dx).abs());
        (along > 1.0 && *r != NOWHERE).then_some(along + 2.0 * across)
    };
    all.iter().enumerate().filter_map(|(i, r)| Some((i, cost(r)?))).min_by(|a, b| a.1.total_cmp(&b.1)).map(|b| b.0)
}

impl Desk {
    #[cfg(test)]
    fn empty() -> Self {
        Self::with(&Config::default(), Some(Saved::default()))
    }

    pub fn load(config: &Config) -> Self {
        let text = std::fs::read_to_string(monet_recovery::state_dir().join(FILE));
        let saved: Option<Saved> = text.ok().and_then(|t| {
            let read = toml::from_str(&t);
            if let Err(error) = &read {
                monet_recovery::log(&format!("{FILE} is damaged, a copy is in desktop.broken.toml: {error}"));
                let _ = write_atomic("desktop.broken.toml", &t);
            }
            read.ok()
        });
        Self::with(config, saved)
    }

    fn with(config: &Config, saved: Option<Saved>) -> Self {
        let mut desk = Self {
            icons: config.desktop.icons.clone(),
            adopting: saved.is_none(),
            saved: saved.unwrap_or_default(),
            widgets: vec![],
            provisional: false,
            now: BTreeMap::new(),
            more: None,
            drawn: vec![],
            grid: ((1, 1), (100.0, 100.0)),
            from: None,
            new_at: None,
            coming: vec![],
            bin: 0,
            bin_chosen: false,
            bin_focused: false,
        };
        desk.configure(config);
        desk
    }

    pub fn configure(&mut self, config: &Config) {
        self.icons = config.desktop.icons.clone();
        let here = config.desktop.cards.iter().filter(|c| c.display.is_empty());
        self.widgets = here
            .map(|c| {
                let (w, h) = cards::extent((c.w, c.h));
                rect(c.x, c.y, w, h)
            })
            .collect();
        self.saved.places.retain(|_, p| p.iter().all(|v| v.is_finite()));
    }

    fn save(&self) {
        if let Err(error) = toml::to_string(&self.saved).map_err(std::io::Error::other).and_then(|t| write_atomic(FILE, &t)) {
            monet_recovery::log(&format!("could not save {FILE}: {error}"));
        }
    }

    /// Takes over the arrangement of Explorer, in its columns and rows. Without an answer the icons are shown one after the other, and
    /// that is not kept, so that it is asked again the next time.
    pub fn adopt(&mut self, places: Option<Vec<(OsString, (f32, f32))>>) {
        self.adopting = false;
        let Some(places) = places else {
            self.provisional = true;
            return;
        };
        for (name, (x, y)) in places {
            let name = name.to_string_lossy().into_owned();
            let name = if name.eq_ignore_ascii_case(BIN_OF_WINDOWS) { BIN.to_owned() } else { name };
            self.saved.places.entry(name).or_insert([x.round().max(0.0), y.round().max(0.0)]);
        }
        // Once is enough: from now on the places are those of Monet.
        self.save();
    }

    fn cell(&self) -> (f32, f32) {
        let i = &self.icons;
        let wide = if i.labels { (i.size + 36.0).max(88.0) } else { i.size + 20.0 };
        (wide + i.spacing, i.size + if i.labels { 52.0 } else { 20.0 } + i.spacing)
    }

    fn area_of(&self, p: Place) -> Rect {
        let (w, h) = self.grid.1;
        rect(EDGE + p[0] * w, EDGE + p[1] * h, w, h)
    }

    /// Cells under widgets.
    fn blocked(&self) -> Vec<(i32, i32)> {
        let ((columns, rows), (w, h)) = self.grid;
        let all = (0..columns as i32).flat_map(|x| (0..rows as i32).map(move |y| (x, y)));
        let hidden = |c: &(i32, i32)| {
            let r = rect(EDGE + c.0 as f32 * w, EDGE + c.1 as f32 * h, w, h).inset(4.0);
            self.widgets.iter().any(|o| r.x < o.right() && r.right() > o.x && r.y < o.bottom() && r.bottom() > o.y)
        };
        all.filter(hidden).collect()
    }

    /// Cells of the icons that are shown, except for these.
    fn taken(&self, but: &[String]) -> Vec<(i32, i32)> {
        let others = self.now.iter().filter(|(n, _)| !but.contains(n)).flat_map(|(_, p)| cells(*p));
        self.blocked().into_iter().chain(others).collect()
    }

    /// Moves icons by a distance in dp. What would lie on another one goes beside it.
    pub fn move_by(&mut self, names: &[String], (dx, dy): (f32, f32)) {
        if self.icons.arrange != Arrange::Free {
            return;
        }
        let ((columns, rows), (w, h)) = self.grid;
        let mut taken = self.taken(names);
        for name in names {
            // From where it is seen, which on a small display need not be where it belongs.
            let Some(old) = self.now.get(name).copied() else { continue };
            let most = [columns as f32 - 1.0, rows as f32 - 1.0];
            let mut to = [(old[0] + dx / w).clamp(0.0, most[0]), (old[1] + dy / h).clamp(0.0, most[1])];
            if self.icons.snap {
                to = to.map(f32::round);
                if cells(to).any(|c| taken.contains(&c)) {
                    to = nearest(to, &taken, (columns, rows));
                }
            }
            taken.extend(cells(to));
            self.saved.places.insert(name.clone(), to);
        }
        self.provisional = false;
        self.save();
    }

    /// Something new is to come here: to where the menu was opened, or where it was dropped.
    pub fn new_at(&mut self, at: Point) {
        self.new_at = Some(at);
    }

    /// These are new. They get the place that was meant for them as soon as they are in the list.
    pub fn expect(&mut self, files: &[PathBuf]) {
        let Some(at) = self.new_at.take() else { return };
        let (w, h) = self.grid.1;
        let first = [((at.x - EDGE) / w - 0.5).max(0.0), ((at.y - EDGE) / h - 0.5).max(0.0)];
        let first = if self.icons.snap { first.map(f32::round) } else { first };
        let names = files.iter().filter_map(|f| Some(f.file_name()?.to_string_lossy().into_owned()));
        self.coming = names.map(|n| (n, first)).collect();
    }

    /// A new name does not mean a new place.
    pub fn renamed(&mut self, old: &str, new: &str) {
        if let Some(place) = self.saved.places.get(old).or(self.now.get(old)).copied() {
            self.saved.places.insert(new.to_owned(), place);
            self.save();
        }
    }

    /// All icons one after the other, in the order of the list. Forgets those of files that are gone as well.
    pub fn tidy(&mut self) {
        self.saved.places.clear();
        self.provisional = false;
    }

    /// Takes the names in the folder and gives each a place. Those for which there is no room get none.
    fn lay_out(&mut self, names: &[&str], room: (f32, f32), is_done: bool) -> Vec<Option<Rect>> {
        let (w, h) = self.cell();
        let count = |v: f32, size: f32| ((v - 2.0 * EDGE) / size).floor().max(1.0) as usize;
        self.grid = ((count(room.0, w), count(room.1, h)), (w, h));
        let free = self.icons.arrange == Arrange::Free;
        let mut changed = false;
        for (name, near) in std::mem::take(&mut self.coming) {
            if names.contains(&&*name) {
                let place = nearest(near, &self.taken(std::slice::from_ref(&name)), self.grid.0);
                self.now.insert(name.clone(), place);
                self.saved.places.insert(name, place);
                changed = true;
            } else {
                self.coming.push((name, near));
            }
        }
        let (places, more) = arrange(names, &self.saved.places, self.grid.0, &self.blocked(), !free);
        let known = names.iter().zip(&places).filter_map(|(n, p)| Some(((*n).to_owned(), (*p)?)));
        self.now = known.collect();
        self.more = more.map(|p| (places.iter().filter(|p| p.is_none()).count(), self.area_of(p)));
        // New ones keep the place that they get now. One that does not fit today keeps the one it has: the display may only be smaller
        // for a moment.
        if free && is_done && !self.adopting && !self.provisional {
            for (name, place) in &self.now {
                if !self.saved.places.contains_key(name) {
                    self.saved.places.insert(name.clone(), *place);
                    changed = true;
                }
            }
            if changed {
                // The places of files that are gone are kept, because some come back. Not all of them for ever.
                if self.saved.places.len() > names.len() + 300 {
                    self.saved.places.retain(|n, _| names.contains(&&**n));
                }
                self.save();
            }
        }
        places.into_iter().map(|p| p.map(|p| self.area_of(p))).collect()
    }

    pub fn began(&mut self, at: Option<Point>) {
        self.from = at;
    }

    pub fn distance(&mut self, to: Point) -> (f32, f32) {
        self.from.take().map_or((0.0, 0.0), |f| (to.x - f.x, to.y - f.y))
    }
}

pub fn draw(ui: &mut Ui, st: &mut State) {
    st.targets.clear();
    if st.menu.is_none() {
        keys(ui, st);
    }
    ui.without_input(st.menu.is_some(), |ui| content(ui, st));
    view::menu(ui, st);
}

fn content(ui: &mut Ui, st: &mut State) {
    let Some(mut desk) = st.desk.take() else { return };
    let mut tab = st.tabs.remove(0);
    let pane = &mut tab.panes[0];
    if ui.mem.press_began() {
        (desk.bin_chosen, desk.from) = (false, None);
    }
    st.targets.push((ui.bounds, pane.path.clone()));
    view::background(ui, st, pane, ui.bounds, 0.0);
    let entries = pane.listing.entries.clone();
    let has_bin = desk.icons.bin;
    let names: Vec<&str> = has_bin.then_some(BIN).into_iter().chain(entries.iter().map(|e| &*e.text)).collect();
    let mut areas = desk.lay_out(&names, (ui.bounds.w, ui.bounds.h), pane.listing.done);
    let bin_area = if has_bin { areas.remove(0) } else { None };
    desk.drawn = areas.into_iter().map(|a| a.unwrap_or(NOWHERE)).collect();
    // What is not shown cannot be chosen, or the next command would be about files that nobody sees.
    for (e, _) in entries.iter().zip(&desk.drawn).filter(|(_, r)| **r == NOWHERE) {
        pane.selected.remove(&e.name);
        if pane.rename.as_ref().is_some_and(|r| r.name == e.name) {
            pane.rename = None;
        }
    }
    if pane.band.is_some() {
        // Only the icon itself counts, and not the air around it.
        let drawn = &desk.drawn;
        pane.apply_band(|i| drawn[i].inset(12.0));
    }
    if !desk.adopting {
        if let Some(r) = bin_area {
            bin(ui, st, pane, &mut desk, r);
        }
        for (i, e) in entries.iter().enumerate().filter(|(i, _)| desk.drawn[*i] != NOWHERE).collect::<Vec<_>>() {
            icon(ui, st, pane, &mut desk, i, e);
        }
        if let Some((count, r)) = desk.more {
            more(ui, st, &desk, count, r);
        }
    }
    if let Some(b) = &pane.band {
        let r = rect(b.from.x.min(b.to.x), b.from.y.min(b.to.y), (b.from.x - b.to.x).abs(), (b.from.y - b.to.y).abs());
        ui.fill(r, shape::XS, ui.s.primary.alpha(0.16));
        ui.stroke(r, shape::XS, 1.0, ui.s.primary);
    }
    st.tabs.insert(0, tab);
    st.desk = Some(desk);
    view::drop_hint(ui, st);
    view::message(ui, st);
}

/// Shortcuts look like what they lead to, as in Explorer.
fn shown_name(e: &Entry) -> &str {
    let hidden = !e.is_folder() && matches!(&*e.extension(), "lnk" | "url");
    if hidden { &e.text[..e.text.len() - 4] } else { &e.text }
}

/// Light on every wallpaper, with a dark edge around it.
fn label(ui: &mut Ui, r: Rect, words: &str) {
    let s: &Scheme = ui.s;
    let ink = if s.dark { s.on_surface } else { s.surface_bright };
    ui.without_labels(|ui| {
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (0.0, 2.0)] {
            ui.paragraph(r.translate(dx, dy), words, text::BODY_SMALL, s.scrim.alpha(0.4), Align::Center, 2);
        }
    });
    ui.paragraph(r, words, text::BODY_SMALL, ink, Align::Center, 2);
}

/// The ground under an icon that is chosen, or on which something is about to be dropped.
fn ground(ui: &mut Ui, r: Rect, on: bool, over: bool, hovered: bool) {
    let s = ui.s;
    if over {
        ui.fill(r, shape::L, s.primary.alpha(0.5));
        ui.stroke(r, shape::L, 2.0, s.primary);
    } else if on {
        ui.fill(r, shape::L, s.primary.alpha(0.32));
        ui.stroke(r, shape::L, 1.0, s.primary.alpha(0.7));
    } else if hovered {
        ui.fill(r, shape::L, s.inverse_on_surface.alpha(0.16));
    }
}

/// The plate of icons that have no picture of their own.
fn plate(ui: &mut Ui, r: Rect, icon: Icon, fill: f32, back: Color, front: Color) {
    ui.fill(r, r.w * 0.28, back);
    ui.icon(r, icon, r.w * 0.54, fill, front);
}

fn icon(ui: &mut Ui, st: &mut State, pane: &mut Pane, desk: &mut Desk, i: usize, e: &Entry) {
    let s = ui.s;
    let path = pane.path_of(e);
    let on = pane.selected.contains(&e.name);
    let key = id(("desk", &e.name));
    let cell = desk.drawn[i];
    let r = cell.inset(desk.icons.spacing / 2.0);
    let resp = ui.interact(key, r, Sense::CLICK | Sense::DRAG, Info::toggle(Role::ListItem, &e.text, on));
    if pane.follow_focus(i, resp.focus_visible) {
        ui.redraw();
    }
    let over = e.is_folder() && !(on && st.own_drag) && st.over.is_some_and(|p| r.contains(p));
    ground(ui, r, on, over, resp.hovered);
    if resp.focus_visible {
        ui.stroke(r.inset(-2.0), shape::L, 2.0, s.secondary);
    }
    let size = desk.icons.size;
    let mut inner = r;
    inner.cut_top(8.0);
    let face = inner.cut_top(size).centered(size, size);
    let (glyph, _, picture) = view::kind_of(e);
    ui.with_alpha(if st.cut.contains(&path) { 0.45 } else { 1.0 }, |ui| {
        let source = match picture {
            Picture::None => None,
            Picture::Icon => Some(IconSource::Path(path.clone())),
            Picture::Content => Some(IconSource::Thumbnail(path.clone())),
        };
        let round = match picture {
            Picture::Content => shape::M,
            _ if st.config.appearance.icons == IconStyle::Themed => size * 0.28,
            _ => 0.0,
        };
        if !source.is_some_and(|source| st.icons.draw(ui, &source, face, round, true)) {
            let folder = e.is_folder();
            let (back, front) =
                if folder { (s.primary_container, s.on_primary_container) } else { (s.surface_container_highest, s.on_surface_variant) };
            plate(ui, face, glyph, 1.0, back, front);
        }
        if pane.rename.as_ref().is_some_and(|n| n.name == e.name) {
            let wide = r.w.max(180.0);
            let field = rect((r.center().x - wide / 2.0).max(4.0), face.bottom() + 6.0, wide, 28.0);
            view::name(ui, st, pane, e, field, s.on_surface, true);
        } else if desk.icons.labels {
            label(ui, rect(r.x + 2.0, face.bottom() + 6.0, r.w - 4.0, 34.0), shown_name(e));
        }
    });
    if e.is_folder() {
        st.targets.push((r, path));
    }
    let renaming = pane.rename.as_ref().is_some_and(|n| n.name == e.name);
    if st.grab.begins(key, resp.drag) && !renaming {
        pane.grab(i);
        desk.began(ui.pointer());
        st.act(Act::Drag);
    } else if resp.clicked && !renaming {
        let (ctrl, shift) = modifiers();
        let time = std::time::Duration::from_millis(double_click_time());
        // Icons have no order in which Shift could select a range.
        if pane.click(i, ctrl || shift, false, time) == Clicked::Open(i) || resp.focus_visible {
            st.act(Act::OpenSelected);
        }
        pane.rename = None;
        ui.redraw();
    } else if resp.right_clicked {
        pane.grab(i);
        st.wants_menu = ui.pointer().map(|at| (at, About::Selection));
    }
}

/// Stands for the icons that have no room. Opens the folder with all of them.
fn more(ui: &mut Ui, st: &mut State, desk: &Desk, count: usize, cell: Rect) {
    let s = ui.s;
    let words = format!("{count} more");
    let r = cell.inset(desk.icons.spacing / 2.0);
    let resp = ui.interact(id("desk-more"), r, Sense::CLICK, Info::button(&format!("{words} in the folder")));
    ground(ui, r, false, false, resp.hovered);
    if resp.focus_visible {
        ui.stroke(r.inset(-2.0), shape::L, 2.0, s.secondary);
    }
    let size = desk.icons.size;
    let mut inner = r;
    inner.cut_top(8.0);
    let face = inner.cut_top(size).centered(size, size);
    plate(ui, face, Icon::MORE_HORIZ, 1.0, s.secondary_container, s.on_secondary_container);
    label(ui, rect(r.x + 2.0, face.bottom() + 6.0, r.w - 4.0, 34.0), &words);
    if resp.clicked {
        st.act(Act::NewWindow);
    }
}

fn bin(ui: &mut Ui, st: &mut State, pane: &mut Pane, desk: &mut Desk, cell: Rect) {
    let s = ui.s;
    if !pane.selected.is_empty() {
        desk.bin_chosen = false;
    }
    let words = match desk.bin {
        0 => "Recycle Bin, empty".to_owned(),
        1 => "Recycle Bin, 1 item".to_owned(),
        n => format!("Recycle Bin, {n} items"),
    };
    let r = cell.inset(desk.icons.spacing / 2.0);
    let resp = ui.interact(id("desk-bin"), r, Sense::CLICK | Sense::DRAG, Info::toggle(Role::ListItem, &words, desk.bin_chosen));
    ground(ui, r, desk.bin_chosen, st.over.is_some_and(|p| r.contains(p)), resp.hovered);
    if resp.focus_visible {
        ui.stroke(r.inset(-2.0), shape::L, 2.0, s.secondary);
        if !desk.bin_focused {
            // The keys are about what has the ring.
            pane.select_none();
            desk.bin_chosen = true;
            ui.redraw();
        }
    }
    desk.bin_focused = resp.focus_visible;
    let size = desk.icons.size;
    let mut inner = r;
    inner.cut_top(8.0);
    let face = inner.cut_top(size).centered(size, size);
    let full = desk.bin > 0;
    let (back, front) =
        if full { (s.tertiary_container, s.on_tertiary_container) } else { (s.surface_container_highest, s.on_surface_variant) };
    plate(ui, face, Icon::DELETE, f32::from(u8::from(full)), back, front);
    if desk.icons.labels {
        label(ui, rect(r.x + 2.0, face.bottom() + 6.0, r.w - 4.0, 34.0), "Recycle Bin");
    }
    st.targets.push((r, PathBuf::from(BIN)));
    // It is no file, so it moves alone and without the dragging of Windows.
    if let Some(p) = resp.drag {
        let from = *desk.from.get_or_insert(p);
        if (p.x - from.x).hypot(p.y - from.y) > 8.0 {
            let ghost = face.translate(p.x - from.x, p.y - from.y);
            ui.with_alpha(0.7, |ui| plate(ui, ghost, Icon::DELETE, f32::from(u8::from(full)), back, front));
        }
    } else if resp.released
        && let Some(p) = ui.pointer()
    {
        let (dx, dy) = desk.distance(p);
        if dx.hypot(dy) > 8.0 {
            desk.move_by(&[BIN.to_owned()], (dx, dy));
            ui.redraw();
            return;
        }
    }
    if resp.clicked {
        desk.bin_chosen = true;
        pane.select_none();
        let twice = st.bin_click.take().is_some_and(|t| t.elapsed().as_millis() <= u128::from(double_click_time()));
        if twice || resp.focus_visible {
            st.act(Act::OpenBin);
        } else {
            st.bin_click = Some(std::time::Instant::now());
        }
        ui.redraw();
    } else if resp.right_clicked {
        pane.select_none();
        desk.bin_chosen = true;
        st.wants_menu = ui.pointer().map(|at| (at, About::Bin));
    }
}

fn keys(ui: &mut Ui, st: &mut State) {
    let typing = ui.is_typing();
    for k in std::mem::take(&mut ui.mem.keys) {
        if typing {
            ui.mem.keys.push(k);
            continue;
        }
        let bin_chosen = st.desk.as_ref().is_some_and(|d| d.bin_chosen);
        let act = match (k.code, k.ctrl, k.shift) {
            (VK_F5, ..) | (VK_R, true, _) => Some(Act::Refresh),
            (VK_N, true, true) => Some(Act::NewFolder),
            (VK_A, true, _) => Some(Act::SelectAll),
            (VK_C, true, true) => Some(Act::CopyPath),
            (VK_C, true, _) | (VK_INSERT, true, _) => Some(Act::Copy),
            (VK_X, true, _) => Some(Act::Cut),
            (VK_V, true, _) | (VK_INSERT, _, true) => Some(Act::Paste),
            (VK_Z, true, _) => Some(Act::Undo),
            (VK_F2, ..) => Some(Act::Rename),
            (VK_DELETE, _, false) => Some(Act::Recycle),
            (VK_DELETE, _, true) => Some(Act::Delete),
            (VK_RETURN, ..) if bin_chosen => Some(Act::OpenBin),
            (VK_RETURN, ..) if k.alt => Some(Act::Properties),
            (VK_RETURN, ..) => Some(Act::OpenSelected),
            (VK_APPS, ..) | (VK_F10, _, true) => {
                let pane = st.pane();
                let about = match pane.selected.is_empty() {
                    true if bin_chosen => About::Bin,
                    true => About::Folder,
                    false => About::Selection,
                };
                let cursor = pane.cursor.as_ref().and_then(|c| pane.index_of(c));
                let at =
                    cursor.and_then(|i| st.desk.as_ref()?.drawn.get(i)).map_or(point(ui.bounds.w / 2.0, ui.bounds.h / 3.0), Rect::center);
                view::open_menu(st, at, about);
                None
            }
            (VK_ESCAPE, ..) => {
                st.pane().select_none();
                if let Some(desk) = &mut st.desk {
                    desk.bin_chosen = false;
                }
                None
            }
            (code, _, shift) => {
                let way = match code {
                    VK_LEFT => Some((-1.0, 0.0)),
                    VK_RIGHT => Some((1.0, 0.0)),
                    VK_UP => Some((0.0, -1.0)),
                    VK_DOWN => Some((0.0, 1.0)),
                    _ => None,
                };
                if let Some(way) = way {
                    let from = st.pane().cursor.clone().and_then(|c| st.pane().index_of(&c));
                    let drawn = st.desk.as_ref().map(|d| d.drawn.clone()).unwrap_or_default();
                    // The first press shows where one is.
                    let to = from.map_or(Some(0), |f| neighbour(&drawn, f, way));
                    if let Some(to) = to {
                        st.pane().go_to(to, shift);
                    }
                    ui.mem.focus = 0;
                } else {
                    ui.mem.keys.push(k);
                }
                None
            }
        };
        st.acts.extend(act);
        ui.redraw();
    }
    if !typing {
        let typed = ui.take_text();
        if !typed.is_empty() {
            st.pane().type_ahead(&typed, std::time::Instant::now());
            ui.redraw();
        }
    }
}

pub fn open_menu(st: &mut State, at: Point, about: About) {
    let item = |icon, label, keys, act| MenuItem { icon, label, keys, act };
    if let (About::Folder, Some(desk)) = (about, &mut st.desk) {
        desk.new_at(at);
    }
    let full = st.desk.as_ref().is_some_and(|d| d.bin > 0);
    let free = st.desk.as_ref().is_some_and(|d| d.icons.arrange == Arrange::Free);
    let pane = st.pane();
    let mixed = pane.is_mixed();
    let chosen = pane.selected_entries();
    let folder = match &chosen[..] {
        [e] if e.is_folder() => Some(pane.path_of(e)),
        _ => None,
    };
    let more = item(Icon::MORE_HORIZ, "More from Windows", "", Act::WindowsMenu(at));
    let groups = match about {
        About::Bin => {
            let mut all = vec![vec![item(Icon::OPEN_IN_NEW, "Open", "Enter", Act::OpenBin)]];
            if full {
                all.push(vec![item(Icon::DELETE, "Empty the Recycle Bin…", "", Act::EmptyBin)]);
            }
            all
        }
        About::Selection if !chosen.is_empty() => {
            let mut open = vec![item(Icon::OPEN_IN_NEW, "Open", "Enter", Act::OpenSelected)];
            if let Some(folder) = &folder {
                open.push(item(Icon::FOLDER_OPEN, "Open in File Explorer", "", Act::Explorer(folder.clone())));
                open.push(item(Icon::TERMINAL, "Open terminal here", "", Act::Terminal));
            } else if chosen.len() == 1 {
                open.push(item(Icon::APPS, "Open with…", "", Act::OpenWith));
            }
            let mut edit = vec![
                item(Icon::CONTENT_CUT, "Cut", "Ctrl X", Act::Cut),
                item(Icon::CONTENT_COPY, "Copy", "Ctrl C", Act::Copy),
                item(Icon::LINK, "Copy path", "Ctrl Shift C", Act::CopyPath),
            ];
            if let Some(folder) = folder {
                edit.push(item(Icon::CONTENT_PASTE, "Paste into it", "", Act::PasteInto(folder)));
            }
            let mut change = vec![];
            if chosen.len() == 1 {
                change.push(item(Icon::EDIT, "Rename", "F2", Act::Rename));
            }
            change.push(item(Icon::DELETE, "Delete", "Del", Act::Recycle));
            // Windows can show its menu only for the files of one folder.
            let windows = if mixed { vec![] } else { vec![item(Icon::INFO, "Properties", "Alt Enter", Act::Properties), more] };
            [open, edit, change, windows].into_iter().filter(|g| !g.is_empty()).collect()
        }
        _ => {
            let mut look = vec![item(Icon::REFRESH, "Refresh", "F5", Act::Refresh)];
            if free {
                look.insert(0, item(Icon::GRID_VIEW, "Tidy up the icons", "", Act::Tidy));
            }
            vec![
                vec![
                    item(Icon::CREATE_NEW_FOLDER, "New folder", "Ctrl Shift N", Act::NewFolder),
                    item(Icon::CONTENT_PASTE, "Paste", "Ctrl V", Act::Paste),
                    item(Icon::TERMINAL, "Open terminal here", "", Act::Terminal),
                ],
                look,
                vec![
                    item(Icon::WIDGETS, "Widgets and icons", "", Act::Monet("--desktop-settings")),
                    item(Icon::WALLPAPER, "Wallpaper", "", Act::Monet("--wallpaper-settings")),
                    item(Icon::MONITOR, "Display settings", "", Act::Explorer("ms-settings:display".into())),
                ],
                vec![more],
            ]
        }
    };
    st.menu = Some(OpenMenu { at, groups });
}

/// Whether a target is the Recycle Bin.
pub fn is_bin(path: &Path) -> bool {
    path == Path::new(BIN)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(all: &[(&str, Place)]) -> BTreeMap<String, Place> {
        all.iter().map(|(n, p)| ((*n).to_owned(), *p)).collect()
    }

    #[test]
    fn icons_keep_their_places_and_new_ones_fill_the_gaps() {
        let known = places(&[("b", [0.0, 1.0]), ("far", [9.0, 0.0]), ("half", [1.5, 0.0]), ("gone", [0.0, 0.0])]);
        let at = |names: &[&str], blocked: &[(i32, i32)], ordered| {
            let (places, more) = arrange(names, &known, (4, 2), blocked, ordered);
            assert_eq!(more, None);
            places.into_iter().flatten().collect::<Vec<_>>()
        };
        // "far" is outside of the grid, and "new" has no place yet. The cell of a file that is gone is free.
        let all = at(&["a", "b", "half", "far", "new"], &[(3, 0)], false);
        assert_eq!(all, [[0.0, 0.0], [0.0, 1.0], [1.5, 0.0], [1.0, 1.0], [2.0, 1.0]]);
        assert_eq!(at(&["a", "b", "c"], &[], true), [[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]]);
        assert_eq!(at(&["b"], &[(0, 0), (0, 1)], false), [[1.0, 0.0]], "not under a widget");
        // Two on one cell, after the grid has changed.
        let twice = places(&[("a", [1.0, 1.0]), ("b", [1.0, 1.0])]);
        assert_eq!(arrange(&["a", "b"], &twice, (3, 3), &[], false).0, [Some([1.0, 1.0]), Some([0.0, 0.0])]);
    }

    #[test]
    fn icons_without_room_are_not_stacked() {
        let (at, more) = arrange(&["a", "b", "c", "d"], &places(&[("d", [0.0, 0.0])]), (1, 3), &[], false);
        assert_eq!((at, more), (vec![Some([0.0, 1.0]), None, None, Some([0.0, 0.0])], Some([0.0, 2.0])));
        assert_eq!(arrange(&["a", "b"], &places(&[]), (1, 2), &[], false).1, None, "just enough");
        assert_eq!(arrange(&["a"], &places(&[]), (1, 1), &[(0, 0)], false), (vec![None], Some([0.0, 0.0])));
    }

    #[test]
    fn a_smaller_display_does_not_change_the_places() {
        let mut desk = Desk::empty();
        desk.saved.places = places(&[("low", [0.0, 8.0]), ("top", [0.0, 0.0])]);
        // Not done, so nothing is written to the disk.
        let small = desk.lay_out(&["low", "top"], (400.0, 300.0), false);
        assert!(small.iter().all(Option::is_some) && desk.now["low"] != [0.0, 8.0]);
        assert_eq!(desk.saved.places["low"], [0.0, 8.0]);
        desk.lay_out(&["low", "top"], (400.0, 1400.0), false);
        assert_eq!(desk.now["low"], [0.0, 8.0]);
    }

    #[test]
    fn the_nearest_free_cell() {
        assert_eq!(nearest([1.0, 1.0], &[], (3, 3)), [1.0, 1.0]);
        assert_eq!(nearest([1.2, 0.9], &[(1, 1)], (3, 3)), [2.0, 1.0]);
        assert_eq!(nearest([0.4, 0.4], &[(0, 0)], (1, 1)), [0.4, 0.4], "nothing is free");
        assert_eq!(cells([1.0, 2.0]).collect::<Vec<_>>(), [(1, 2)]);
        assert_eq!(cells([1.5, 0.0]).collect::<Vec<_>>(), [(1, 0), (2, 0)]);
    }

    #[test]
    fn arrow_keys_go_to_what_one_sees_there() {
        let all: Vec<Rect> =
            [(0.0, 0.0), (0.0, 100.0), (100.0, 10.0), (300.0, 0.0)].iter().map(|(x, y)| rect(*x, *y, 80.0, 80.0)).collect();
        let go = |from, way| neighbour(&all, from, way);
        assert_eq!((go(0, (1.0, 0.0)), go(0, (0.0, 1.0)), go(2, (1.0, 0.0)), go(2, (-1.0, 0.0))), (Some(2), Some(1), Some(3), Some(0)));
        assert_eq!((go(0, (0.0, -1.0)), go(9, (1.0, 0.0))), (None, None));
    }
}
