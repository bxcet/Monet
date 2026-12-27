//! The icons on the desktop: a folder without a window around it, in which every file has its place. `monet --desktop` runs it as a
//! process of its own, for the reasons of ADR 7. What can be done with files is the same code as in the windows of Files.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    path::{Path, PathBuf},
};

use monet_material::{Color, Scheme, TextStyle, shape, text};
use monet_platform::{icons::IconSource, listing::Entry};
use monet_ui::{Align, Icon, Info, Point, Rect, Role, Sense, Ui, id, modifiers, point, rect};
use serde::{Deserialize, Serialize};
use windows::Win32::{Foundation::RECT, UI::Input::KeyboardAndMouse::*};

use super::ask;
use super::{
    About, Act, MenuItem, OpenMenu, Pane, State,
    pane::Clicked,
    view::{self, Picture},
};
use crate::{
    app::{Display, double_click_time},
    cards,
    config::{Arrange, Card, Config, DeskIcons, IconStyle, write_atomic},
};
use monet_platform::{lists::BIN, places::PlaceKind};

const FILE: &str = "desktop.toml";
/// What Explorer calls it.
const BIN_OF_WINDOWS: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";
/// Places of Windows among the names, what Explorer calls them, and how they look. No file can be called like that.
const SPOTS: [(&str, &str, Icon, &str); 3] = [
    ("::computer", "::{20D04FE0-3AEA-1069-A2D8-08002B30309D}", Icon::COMPUTER, "This PC"),
    ("::home", "::{59031A47-3F72-44A7-89C5-5595FE6B30EE}", Icon::PERSON, "Your folder"),
    ("::network", "::{F02C1A0D-BE21-4350-88B0-7367FC96EF3C}", Icon::LAN, "Network"),
];
/// Begins the name of a group.
const GROUP: &str = "::group ";
const EDGE: f32 = 16.0;

/// For icons without room. No click, frame or key gets there.
const NOWHERE: Rect = Rect { x: -1e6, y: -1e6, w: 0.0, h: 0.0 };

/// Column and row in the grid. Not whole numbers when icons do not snap to it.
type Place = [f32; 2];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    places: BTreeMap<String, Place>,
    /// Names whose place is on another display than the main one, by the name that Windows gives it.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    displays: BTreeMap<String, String>,
    groups: Vec<Group>,
}

/// Icons that lie on one place. Only here: the files stay where they are.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Group {
    id: u32,
    name: String,
    files: Vec<String>,
}

fn group_name(id: u32) -> String {
    format!("{GROUP}{id}")
}

/// The number of the group that a target stands for.
pub fn group_of(target: &Path) -> Option<u32> {
    target.to_str()?.strip_prefix(GROUP)?.parse().ok()
}

/// A display, as a part of the window.
struct Region {
    id: String,
    area: Rect,
    /// How much larger everything is there than on the display that the window goes by.
    zoom: f32,
    /// Its columns come after those of the display before it. Between them is one that stays empty.
    first: usize,
    /// Columns and rows, and the size of a cell.
    count: (usize, usize),
    cell: (f32, f32),
    /// Areas of the widgets, which icons keep away from.
    widgets: Vec<Rect>,
}

impl Region {
    /// The place of an icon with its centre here, as near as the grid allows.
    fn place_of(&self, centre: Point) -> Place {
        let edge = EDGE * self.zoom;
        let part = |v: f32, size: f32, count: usize| (v / size - 0.5).clamp(0.0, count as f32 - 1.0);
        let column = part(centre.x - self.area.x - edge, self.cell.0, self.count.0);
        [self.first as f32 + column, part(centre.y - self.area.y - edge, self.cell.1, self.count.1)]
    }
}

pub struct Desk {
    pub icons: DeskIcons,
    /// Those that the icons are on, and the corner of the window. In pixels of the screen.
    displays: Vec<Display>,
    corner: (i32, i32),
    /// Never empty once something was drawn.
    regions: Vec<Region>,
    /// The one where the user did something last. Menus and dialogs come there.
    active: usize,
    saved: Saved,
    /// The places that Explorer has are not known yet.
    pub adopting: bool,
    /// Areas of the widgets in dp, each with its display.
    widgets: Vec<(String, Rect)>,
    /// Explorer did not say where its icons are, so nothing is kept until the user moves something.
    provisional: bool,
    /// Where each name is shown now.
    now: BTreeMap<String, Place>,
    /// How many there is no room for, and where that is said.
    more: Option<(usize, Rect)>,
    /// Where each entry was drawn last. Those without room are nowhere.
    drawn: Vec<Rect>,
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
    /// The group that is open.
    open: Option<u32>,
    /// Its name was changed.
    unsaved: bool,
    /// Nothing is written.
    #[cfg(test)]
    is_test: bool,
    /// One of [`SPOTS`] that was clicked once.
    clicked: Option<(String, std::time::Instant)>,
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

/// The displays that the icons are on, the main one first. Without the chosen one that is the main one.
fn displays_of(icons: &DeskIcons) -> Vec<Display> {
    let mut all = crate::app::displays();
    if !icons.all {
        let chosen = all.iter().position(|d| d.id == icons.display).unwrap_or(0);
        all = all.into_iter().skip(chosen).take(1).collect();
    }
    all
}

/// The smallest rectangle with all displays, without their taskbars at its edges.
fn around(displays: &[Display]) -> RECT {
    let join = |a: RECT, b: RECT| RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    };
    displays.iter().map(|d| d.work).reduce(join).unwrap_or_default()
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
            displays: vec![],
            corner: (0, 0),
            regions: vec![],
            active: 0,
            widgets: vec![],
            provisional: false,
            now: BTreeMap::new(),
            more: None,
            drawn: vec![],
            from: None,
            new_at: None,
            coming: vec![],
            bin: 0,
            bin_chosen: false,
            bin_focused: false,
            open: None,
            unsaved: false,
            #[cfg(test)]
            is_test: false,
            clicked: None,
        };
        desk.configure(config);
        desk
    }

    pub fn configure(&mut self, config: &Config) {
        self.icons = config.desktop.icons.clone();
        self.displays = displays_of(&self.icons);
        let area = around(&self.displays);
        self.corner = (area.left, area.top);
        let widget = |c: &Card| {
            let (w, h) = cards::extent((c.w, c.h));
            (c.display.clone(), rect(c.x, c.y, w, h))
        };
        self.widgets = config.desktop.cards.iter().map(widget).collect();
        self.saved.places.retain(|_, p| p.iter().all(|v| v.is_finite()));
        // Numbers that somebody has written twice, or not at all.
        let mut seen = vec![0];
        for g in &mut self.saved.groups {
            if seen.contains(&g.id) || g.id > 1_000_000 {
                g.id = seen.iter().max().unwrap_or(&0) + 1;
            }
            seen.push(g.id);
        }
    }

    fn save(&self) {
        #[cfg(test)]
        if self.is_test {
            return;
        }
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
            let spot = SPOTS.iter().find(|s| name.eq_ignore_ascii_case(s.1)).map(|s| s.0);
            let name = if name.eq_ignore_ascii_case(BIN_OF_WINDOWS) { BIN.to_owned() } else { spot.map_or(name, Into::into) };
            self.saved.places.entry(name).or_insert([x.round().max(0.0), y.round().max(0.0)]);
        }
        // Once is enough: from now on the places are those of Monet.
        self.save();
    }

    /// Where the window has to be.
    pub fn area(&self) -> RECT {
        around(&self.displays)
    }

    /// Divides a window with this scale among the displays.
    fn divide(&mut self, window: Rect, scale: f32) {
        let part = |d: &Display| {
            let px = |v: i32| v as f32 / scale;
            let w = d.work;
            let area = rect(px(w.left - self.corner.0), px(w.top - self.corner.1), px(w.right - w.left), px(w.bottom - w.top));
            (d.id.clone(), area, d.scale / scale)
        };
        let parts = match &self.displays[..] {
            [] => vec![(String::new(), window, 1.0)],
            [one] => vec![(one.id.clone(), window, 1.0)],
            all => all.iter().map(part).collect(),
        };
        self.place_regions(parts);
    }

    fn place_regions(&mut self, parts: Vec<(String, Rect, f32)>) {
        let (w, h) = self.cell();
        let mut first = 0;
        self.regions = parts
            .into_iter()
            .map(|(id, area, zoom)| {
                let count = |v: f32, size: f32| ((v - 2.0 * EDGE * zoom) / size).floor().max(1.0) as usize;
                let cell = (w * zoom, h * zoom);
                let count = (count(area.w, cell.0), count(area.h, cell.1));
                let widget = |r: Rect| rect(area.x + r.x * zoom, area.y + r.y * zoom, r.w * zoom, r.h * zoom);
                let widgets = self.widgets.iter().filter(|w| w.0 == id).map(|w| widget(w.1)).collect();
                let region = Region { id, area, zoom, first, count, cell, widgets };
                first += count.0 + 1;
                region
            })
            .collect();
        self.active = self.active.min(self.regions.len() - 1);
    }

    /// The display under a point, or the nearest one.
    fn region_at(&self, p: Point) -> usize {
        let far = |r: &Region| {
            let a = r.area;
            (p.x - p.x.clamp(a.x, a.right())).hypot(p.y - p.y.clamp(a.y, a.bottom()))
        };
        (0..self.regions.len()).min_by(|a, b| far(&self.regions[*a]).total_cmp(&far(&self.regions[*b]))).unwrap_or(0)
    }

    fn region_of(&self, place: Place) -> &Region {
        self.regions.iter().rev().find(|r| r.first as f32 <= place[0]).unwrap_or(&self.regions[0])
    }

    /// Columns and rows of all displays together.
    fn grid(&self) -> (usize, usize) {
        (self.regions.last().map_or(1, |r| r.first + r.count.0), self.regions.iter().map(|r| r.count.1).max().unwrap_or(1))
    }

    /// The places that are kept, as places in the grid of all displays. Those on a display that is not there are left out.
    fn known(&self) -> BTreeMap<String, Place> {
        if !self.icons.all {
            return self.saved.places.clone();
        }
        let place = |(name, p): (&String, &Place)| {
            let id = self.saved.displays.get(name).map_or("", String::as_str);
            let r = self.regions.iter().find(|r| r.id == id)?;
            // Beyond its edge would be another display.
            (0.0..=r.count.0 as f32 - 1.0).contains(&p[0]).then(|| (name.clone(), [r.first as f32 + p[0], p[1]]))
        };
        self.saved.places.iter().filter_map(place).collect()
    }

    /// Keeps a place in the grid of all displays.
    fn keep(&mut self, name: String, place: Place) {
        let r = self.region_of(place);
        let (id, place) = (r.id.clone(), [place[0] - r.first as f32, place[1]]);
        if self.icons.all && !id.is_empty() {
            self.saved.displays.insert(name.clone(), id);
        } else {
            self.saved.displays.remove(&name);
        }
        self.saved.places.insert(name, place);
    }

    /// Size of the pictures, room around them, and how much larger that is than usual, for what lies there.
    fn look(&self, at: Rect) -> (f32, f32, f32) {
        let zoom = self.regions[self.region_at(at.center())].zoom;
        (self.icons.size * zoom, self.icons.spacing / 2.0 * zoom, zoom)
    }

    fn cell(&self) -> (f32, f32) {
        let i = &self.icons;
        let wide = if i.labels { (i.size + 36.0).max(88.0) } else { i.size + 20.0 };
        (wide + i.spacing, i.size + if i.labels { 52.0 } else { 20.0 } + i.spacing)
    }

    fn area_of(&self, p: Place) -> Rect {
        let r = self.region_of(p);
        let ((w, h), edge) = (r.cell, EDGE * r.zoom);
        rect(r.area.x + edge + (p[0] - r.first as f32) * w, r.area.y + edge + p[1] * h, w, h)
    }

    /// Cells under widgets, and those that no display has.
    fn blocked(&self) -> Vec<(i32, i32)> {
        let (columns, rows) = self.grid();
        let all = (0..columns as i32).flat_map(|x| (0..rows as i32).map(move |y| (x, y)));
        let hidden = |c: &(i32, i32)| {
            let place = [c.0 as f32, c.1 as f32];
            let region = self.region_of(place);
            if c.0 as usize >= region.first + region.count.0 || c.1 as usize >= region.count.1 {
                return true;
            }
            let r = self.area_of(place).inset(4.0);
            region.widgets.iter().any(|o| r.x < o.right() && r.right() > o.x && r.y < o.bottom() && r.bottom() > o.y)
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
        let mut taken = self.taken(names);
        for name in names {
            // From where it is seen, which on a small display need not be where it belongs.
            let Some(old) = self.now.get(name).copied() else { continue };
            let at = self.area_of(old).translate(dx, dy).center();
            let mut to = self.regions[self.region_at(at)].place_of(at);
            if self.icons.snap {
                to = to.map(f32::round);
                if cells(to).any(|c| taken.contains(&c)) {
                    to = nearest(to, &taken, self.grid());
                }
            }
            taken.extend(cells(to));
            self.keep(name.clone(), to);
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
        let first = self.regions[self.region_at(at)].place_of(at);
        let first = if self.icons.snap { first.map(f32::round) } else { first };
        let names = files.iter().filter_map(|f| Some(f.file_name()?.to_string_lossy().into_owned()));
        self.coming = names.map(|n| (n, first)).collect();
    }

    fn group_with(&self, file: &str) -> Option<&Group> {
        self.saved.groups.iter().find(|g| g.files.iter().any(|f| f == file))
    }

    /// Puts files into one group, a new one without a number. They leave any other.
    pub fn group(&mut self, mut files: Vec<String>, into: Option<u32>) {
        // Let go where they are already.
        let there = into.and_then(|id| self.saved.groups.iter().find(|g| g.id == id));
        files.retain(|f| !there.is_some_and(|g| g.files.contains(f)));
        if files.is_empty() {
            return;
        }
        let place = files.iter().find_map(|f| self.now.get(f)).copied();
        self.leave(&files);
        if let Some(g) = into.and_then(|id| self.saved.groups.iter_mut().find(|g| g.id == id)) {
            g.files.extend(files);
        } else if !files.is_empty() {
            let id = self.saved.groups.iter().map(|g| g.id).max().unwrap_or(0) + 1;
            // It takes the place of the first of them.
            if let Some(place) = place {
                self.keep(group_name(id), place);
            }
            self.saved.groups.push(Group { id, name: "Group".into(), files });
        }
        self.provisional = false;
        self.save();
    }

    fn leave(&mut self, files: &[String]) {
        for g in &mut self.saved.groups {
            g.files.retain(|f| !files.contains(f));
        }
        self.saved.groups.retain(|g| !g.files.is_empty());
        // Their old place would be under the group.
        for f in files {
            self.saved.places.remove(f);
            self.saved.displays.remove(f);
        }
    }

    /// Files leave their group and come to a place, or to the next free one. Returns whether one was in a group.
    pub fn take_out(&mut self, files: &[String], at: Option<Point>) -> bool {
        if !files.iter().any(|f| self.group_with(f).is_some()) {
            return false;
        }
        self.leave(files);
        if let Some(at) = at {
            let to = self.regions[self.region_at(at)].place_of(at).map(f32::round);
            self.coming.extend(files.iter().map(|f| (f.clone(), to)));
        }
        self.open = None;
        self.save();
        true
    }

    pub fn open_group(&mut self, id: Option<u32>) {
        self.open = id;
    }

    pub fn dissolve(&mut self, id: u32) {
        if let Some(files) = self.saved.groups.iter().find(|g| g.id == id).map(|g| g.files.clone()) {
            self.take_out(&files, None);
        }
    }

    /// A new name does not mean a new place.
    pub fn renamed(&mut self, old: &str, new: &str) {
        let mut changed = false;
        for f in self.saved.groups.iter_mut().flat_map(|g| &mut g.files).filter(|f| *f == old) {
            new.clone_into(f);
            changed = true;
        }
        if let Some(place) = self.saved.places.get(old).copied() {
            self.saved.places.insert(new.to_owned(), place);
            match self.saved.displays.get(old).cloned() {
                Some(display) => _ = self.saved.displays.insert(new.to_owned(), display),
                None => _ = self.saved.displays.remove(new),
            }
            changed = true;
        } else if let Some(place) = self.now.get(old).copied() {
            self.keep(new.to_owned(), place);
            changed = true;
        }
        if changed {
            self.save();
        }
    }

    /// All icons one after the other, in the order of the list. Forgets those of files that are gone as well.
    pub fn tidy(&mut self) {
        self.saved.places.clear();
        self.saved.displays.clear();
        self.provisional = false;
    }

    /// Takes the names in the folder and gives each a place. Those for which there is no room get none.
    fn lay_out(&mut self, names: &[&str], is_done: bool) -> Vec<Option<Rect>> {
        let free = self.icons.arrange == Arrange::Free;
        let mut changed = false;
        for (name, near) in std::mem::take(&mut self.coming) {
            if names.contains(&&*name) {
                let place = nearest(near, &self.taken(std::slice::from_ref(&name)), self.grid());
                self.now.insert(name.clone(), place);
                self.keep(name, place);
                changed = true;
            } else {
                self.coming.push((name, near));
            }
        }
        let (places, more) = arrange(names, &self.known(), self.grid(), &self.blocked(), !free);
        let known = names.iter().zip(&places).filter_map(|(n, p)| Some(((*n).to_owned(), (*p)?)));
        self.now = known.collect();
        self.more = more.map(|p| (places.iter().filter(|p| p.is_none()).count(), self.area_of(p)));
        // New ones keep the place that they get now. One that does not fit today keeps the one it has: the display may only be smaller
        // for a moment.
        if free && is_done && !self.adopting && !self.provisional {
            let new: Vec<_> = self.now.iter().filter(|(n, _)| !self.saved.places.contains_key(*n)).map(|(n, p)| (n.clone(), *p)).collect();
            changed |= !new.is_empty();
            new.into_iter().for_each(|(name, place)| self.keep(name, place));
            if changed {
                // The places of files that are gone are kept, because some come back. Not all of them for ever.
                if self.saved.places.len() > names.len() + 300 {
                    self.saved.places.retain(|n, _| names.contains(&&**n));
                    self.saved.displays.retain(|n, _| names.contains(&&**n));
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
    let covered = st.menu.is_some() || ask::is_open(st);
    if !covered {
        keys(ui, st);
    }
    ui.without_input(covered, |ui| content(ui, st));
    // Everything that comes over the icons belongs to one display and not to the middle of all of them.
    let whole = ui.bounds;
    let at = st.wants_menu.as_ref().map(|m| m.0).or(st.menu.as_ref().map(|m| m.at));
    if let Some(desk) = &mut st.desk {
        if let Some(at) = at.or(ui.pointer().filter(|_| ui.mem.press_began())) {
            desk.active = desk.region_at(at);
        }
        ui.bounds = desk.regions[desk.active].area;
    }
    ui.without_input(covered, |ui| view::message(ui, st));
    ask::progress(ui, st);
    view::menu(ui, st, whole);
    ask::draw(ui, st);
    ui.bounds = whole;
}

fn content(ui: &mut Ui, st: &mut State) {
    let Some(mut desk) = st.desk.take() else { return };
    let mut tab = st.tabs.remove(0);
    let pane = &mut tab.panes[0];
    if ui.mem.press_began() {
        (desk.bin_chosen, desk.from) = (false, None);
    }
    st.targets.push((ui.bounds, pane.path.clone()));
    let entries = pane.listing.entries.clone();
    // Groups with files that are here. A file that is gone for a while finds its group again.
    let groups: Vec<(u32, String, Vec<usize>)> = desk
        .saved
        .groups
        .iter()
        .map(|g| (g.id, g.name.clone(), (0..entries.len()).filter(|i| g.files.iter().any(|f| **f == *entries[*i].text)).collect()))
        .filter(|g: &(u32, String, Vec<usize>)| !g.2.is_empty())
        .collect();
    let grouped: std::collections::HashSet<usize> = groups.iter().flat_map(|g| g.2.iter().copied()).collect();
    desk.open = desk.open.filter(|id| groups.iter().any(|g| g.0 == *id));
    ui.without_input(desk.open.is_some(), |ui| view::background(ui, st, pane, ui.bounds, 0.0));
    let on = [desk.icons.computer, desk.icons.home, desk.icons.network];
    let mut fixed: Vec<String> = desk.icons.bin.then(|| BIN.to_owned()).into_iter().collect();
    fixed.extend(SPOTS.iter().zip(on).filter(|s| s.1).map(|s| s.0.0.to_owned()));
    fixed.extend(groups.iter().map(|g| group_name(g.0)));
    let single: Vec<usize> = (0..entries.len()).filter(|i| !grouped.contains(i)).collect();
    let names: Vec<&str> = fixed.iter().map(String::as_str).chain(single.iter().map(|i| &*entries[*i].text)).collect();
    desk.divide(ui.bounds, ui.scale);
    let areas = desk.lay_out(&names, pane.listing.done);
    desk.drawn = vec![NOWHERE; entries.len()];
    for (i, r) in single.iter().zip(&areas[fixed.len()..]) {
        desk.drawn[*i] = r.unwrap_or(NOWHERE);
    }
    let sheet = desk.open.and_then(|id| groups.iter().find(|g| g.0 == id)).map(|g| {
        // On the display where it lies.
        let region = desk.now.get(&group_name(g.0)).map_or(&desk.regions[0], |p| desk.region_of(*p));
        let ((w, h), room) = (region.cell, region.area);
        let count = g.2.len() as f32;
        let most = (((room.w - 80.0) / w).floor().max(1.0), ((room.h - 124.0) / h).floor().max(1.0));
        let columns = count.sqrt().ceil().max(2.0).max((count / most.1).ceil()).min(most.0);
        let rows = (count / columns).ceil().min(most.1);
        let r = room.centered((columns * w + 40.0).max(280.0), (rows * h + 84.0).min(room.h - 40.0));
        let left = r.center().x - columns * w / 2.0;
        // More than fit are not shown, and so cannot be chosen.
        for (n, i) in g.2.iter().enumerate().take((columns * rows) as usize) {
            let (x, y) = ((n % columns as usize) as f32, (n / columns as usize) as f32);
            desk.drawn[*i] = rect(left + x * w, r.y + 64.0 + y * h, w, h);
        }
        r
    });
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
        ui.without_input(sheet.is_some(), |ui| {
            for (name, r) in fixed.iter().zip(&areas).filter_map(|(n, r)| Some((n, (*r)?))) {
                if name == BIN {
                    bin(ui, st, pane, &mut desk, r);
                } else if let Some(s) = SPOTS.iter().find(|s| s.0 == name) {
                    spot(ui, st, pane, &mut desk, s, r);
                } else if let Some(g) = groups.iter().find(|g| group_name(g.0) == *name) {
                    group(ui, st, pane, &mut desk, (g.0, &g.1), &g.2, &entries, r);
                }
            }
            for i in single.iter().copied().filter(|i| desk.drawn[*i] != NOWHERE).collect::<Vec<_>>() {
                icon(ui, st, pane, &mut desk, i, &entries[i]);
            }
            if let Some((count, r)) = desk.more {
                more(ui, st, &desk, count, r);
            }
        });
        if let (Some(r), Some(id)) = (sheet, desk.open)
            && let Some(g) = groups.iter().find(|g| g.0 == id)
        {
            open_group(ui, st, pane, &mut desk, (g.0, &g.1), &g.2, &entries, r);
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
}

/// Shortcuts look like what they lead to, as in Explorer.
fn shown_name(e: &Entry) -> &str {
    let hidden = !e.is_folder() && matches!(&*e.extension(), "lnk" | "url");
    if hidden { &e.text[..e.text.len() - 4] } else { &e.text }
}

/// Light on every wallpaper, with a dark edge around it.
fn label(ui: &mut Ui, (r, face): (Rect, Rect), words: &str, zoom: f32) {
    let r = rect(r.x + 2.0, face.bottom() + 6.0 * zoom, r.w - 4.0, 34.0 * zoom);
    let t = text::BODY_SMALL;
    let style = TextStyle { size: t.size * zoom, line: t.line * zoom, tracking: t.tracking * zoom, ..t };
    let s: &Scheme = ui.s;
    let ink = if s.dark { s.on_surface } else { s.surface_bright };
    ui.without_labels(|ui| {
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0), (0.0, 2.0)] {
            ui.paragraph(r.translate(dx, dy), words, style, s.scrim.alpha(0.4), Align::Center, 2);
        }
    });
    ui.paragraph(r, words, style, ink, Align::Center, 2);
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

/// Where the picture is, above the name.
fn face_of(r: Rect, size: f32, zoom: f32) -> Rect {
    rect(r.x, r.y + 8.0 * zoom, r.w, size).centered(size, size)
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
    let (size, air, zoom) = desk.look(cell);
    let r = cell.inset(air);
    let resp = ui.interact(key, r, Sense::CLICK | Sense::DRAG, Info::toggle(Role::ListItem, &e.text, on));
    if pane.follow_focus(i, resp.focus_visible) {
        ui.redraw();
    }
    let over = e.is_folder() && !(on && st.own_drag) && st.over.is_some_and(|p| r.contains(p));
    ground(ui, r, on, over, resp.hovered);
    if resp.focus_visible {
        ui.stroke(r.inset(-2.0), shape::L, 2.0, s.secondary);
    }
    let face = face_of(r, size, zoom);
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
            label(ui, (r, face), shown_name(e), zoom);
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
    let (size, air, zoom) = desk.look(cell);
    let r = cell.inset(air);
    let resp = ui.interact(id("desk-more"), r, Sense::CLICK, Info::button(&format!("{words} in the folder")));
    ground(ui, r, false, false, resp.hovered);
    if resp.focus_visible {
        ui.stroke(r.inset(-2.0), shape::L, 2.0, s.secondary);
    }
    let face = face_of(r, size, zoom);
    plate(ui, face, Icon::MORE_HORIZ, 1.0, s.secondary_container, s.on_secondary_container);
    label(ui, (r, face), &words, zoom);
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
    let (size, air, zoom) = desk.look(cell);
    let r = cell.inset(air);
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
    let face = face_of(r, size, zoom);
    let full = desk.bin > 0;
    let (back, front) =
        if full { (s.tertiary_container, s.on_tertiary_container) } else { (s.surface_container_highest, s.on_surface_variant) };
    plate(ui, face, Icon::DELETE, f32::from(u8::from(full)), back, front);
    if desk.icons.labels {
        label(ui, (r, face), "Recycle Bin", zoom);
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

/// What the places of Windows and groups have in common: they are no files, so they move alone and without the dragging of Windows.
/// Returns whether it was clicked, and with the right button.
fn piece(
    ui: &mut Ui,
    pane: &mut Pane,
    desk: &mut Desk,
    (name, words): (&str, &str),
    cell: Rect,
    over: bool,
    face: impl Fn(&mut Ui, Rect),
) -> (bool, bool) {
    let (size, air, zoom) = desk.look(cell);
    let r = cell.inset(air);
    let resp = ui.interact(id(("desk-piece", name)), r, Sense::CLICK | Sense::DRAG, Info::button(words));
    ground(ui, r, false, over, resp.hovered);
    if resp.focus_visible {
        ui.stroke(r.inset(-2.0), shape::L, 2.0, ui.s.secondary);
    }
    let at = face_of(r, size, zoom);
    face(ui, at);
    if desk.icons.labels {
        label(ui, (r, at), words, zoom);
    }
    if let Some(p) = resp.drag {
        let from = *desk.from.get_or_insert(p);
        if (p.x - from.x).hypot(p.y - from.y) > 8.0 {
            ui.with_alpha(0.7, |ui| face(ui, at.translate(p.x - from.x, p.y - from.y)));
        }
    } else if resp.released
        && let Some(p) = ui.pointer()
    {
        let (dx, dy) = desk.distance(p);
        if dx.hypot(dy) > 8.0 {
            desk.move_by(&[name.to_owned()], (dx, dy));
            ui.redraw();
            return (false, false);
        }
    }
    if resp.clicked {
        pane.select_none();
        ui.redraw();
        // With the keyboard once is enough.
        if resp.focus_visible {
            desk.clicked = Some((name.to_owned(), std::time::Instant::now()));
        }
    }
    (resp.clicked, resp.right_clicked)
}

fn spot(ui: &mut Ui, st: &mut State, pane: &mut Pane, desk: &mut Desk, s: &(&str, &str, Icon, &str), cell: Rect) {
    let (back, front) = (ui.s.secondary_container, ui.s.on_secondary_container);
    if !piece(ui, pane, desk, (s.0, s.3), cell, false, |ui, r| plate(ui, r, s.2, 1.0, back, front)).0 {
        return;
    }
    let double = u128::from(double_click_time());
    if !desk.clicked.take().is_some_and(|(n, t)| n == s.0 && t.elapsed().as_millis() <= double) {
        desk.clicked = Some((s.0.to_owned(), std::time::Instant::now()));
        return;
    }
    match s.0 {
        "::computer" => super::open_window(Path::new("")),
        "::home" => super::open_window(&st.places.iter().find(|p| p.kind == PlaceKind::Home).map(|p| p.path.clone()).unwrap_or_default()),
        _ => st.act(Act::Explorer("shell:NetworkPlacesFolder".into())),
    }
}

/// Up to four small icons on one plate. One click opens it.
#[allow(clippy::too_many_arguments)]
fn group(
    ui: &mut Ui,
    st: &mut State,
    pane: &mut Pane,
    desk: &mut Desk,
    (number, name): (u32, &str),
    files: &[usize],
    entries: &[Entry],
    cell: Rect,
) {
    let key = group_name(number);
    let (size, air, zoom) = desk.look(cell);
    let r = cell.inset(air);
    let over = st.over.is_some_and(|p| r.contains(p));
    let back = ui.s.surface_container_high.alpha(0.86);
    let (clicked, right) = piece(ui, pane, desk, (&key, name), cell, over, |ui, r| ui.fill(r, r.w * 0.28, back));
    if clicked {
        desk.open = Some(number);
    }
    let face = face_of(r, size, zoom);
    let small = size * 0.36;
    for (n, i) in files.iter().take(4).enumerate() {
        let (x, y) = ((n % 2) as f32, (n / 2) as f32);
        let at = rect(face.x + size * (0.11 + 0.42 * x), face.y + size * (0.11 + 0.42 * y), small, small);
        picture(ui, st, pane, &entries[*i], at);
    }
    st.targets.push((r, PathBuf::from(&key)));
    if right {
        pane.select_none();
        st.wants_menu = ui.pointer().map(|at| (at, About::Group(number)));
    }
}

/// The icon of a file without anything around it.
fn picture(ui: &mut Ui, st: &mut State, pane: &Pane, e: &Entry, r: Rect) {
    let s = ui.s;
    let (glyph, _, picture) = view::kind_of(e);
    let source = match picture {
        Picture::None => None,
        Picture::Icon => Some(IconSource::Path(pane.path_of(e))),
        Picture::Content => Some(IconSource::Thumbnail(pane.path_of(e))),
    };
    if !source.is_some_and(|source| st.icons.draw(ui, &source, r, shape::XS, true)) {
        let (back, front) =
            if e.is_folder() { (s.primary_container, s.on_primary_container) } else { (s.surface_container_highest, s.on_surface_variant) };
        plate(ui, r, glyph, 1.0, back, front);
    }
}

/// The icons of a group over everything else. A click beside it closes it.
#[allow(clippy::too_many_arguments)]
fn open_group(
    ui: &mut Ui,
    st: &mut State,
    pane: &mut Pane,
    desk: &mut Desk,
    (number, name): (u32, &str),
    files: &[usize],
    entries: &[Entry],
    r: Rect,
) {
    let s = ui.s;
    let blank = || Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    let beside = ui.interact(id("group-shade"), ui.bounds, Sense::CLICK, blank());
    ui.interact(id("group-sheet"), r, Sense::CLICK, blank());
    let t = ui.spring_from(id(("group-sheet", number)), 0, 0.0, 1.0, monet_material::motion::FAST_EFFECTS).clamp(0.0, 1.0);
    let field = id("group-name");
    let mut words = name.to_owned();
    let mut done = false;
    ui.with_alpha(t, |ui| {
        ui.shadow(r, shape::XL, 1.0);
        ui.fill(r, shape::XL, s.surface_container_high);
        let head = rect(r.x + 24.0, r.y + 14.0, r.w - 48.0, 36.0);
        if ui.is_focused(field) {
            ui.fill(head.inset(-4.0), shape::S, s.surface_container_highest);
            done = ui.take_key(VK_RETURN);
        }
        ui.edit(field, head, &mut words, "Name of the group", text::TITLE_LARGE);
    });
    if words != name
        && let Some(g) = desk.saved.groups.iter_mut().find(|g| g.id == number)
    {
        g.name = words.chars().take(60).collect();
        desk.unsaved = true;
    }
    // Not with each letter.
    if desk.unsaved && !ui.is_focused(field) {
        desk.unsaved = false;
        desk.save();
    }
    st.targets.push((r, PathBuf::from(group_name(number))));
    let shown: Vec<usize> = files.iter().copied().filter(|i| desk.drawn[*i] != NOWHERE).collect();
    for i in &shown {
        icon(ui, st, pane, desk, *i, &entries[*i]);
    }
    if shown.len() < files.len() {
        let words = format!("{} more in the folder", files.len() - shown.len());
        ui.text(rect(r.x, r.y + 48.0, r.w - 24.0, 16.0), &words, text::LABEL_SMALL, s.on_surface_variant, Align::End);
    }
    if done {
        ui.mem.focus = 0;
        ui.redraw();
    }
    // Escape first takes back a selection or leaves the field.
    let escape = pane.selected.is_empty() && pane.rename.is_none() && !done && ui.take_key(VK_ESCAPE);
    if beside.clicked || beside.right_clicked || escape {
        desk.open = None;
        if std::mem::take(&mut desk.unsaved) {
            desk.save();
        }
        ui.mem.focus = 0;
        ui.redraw();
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
                let at = cursor.and_then(|i| st.desk.as_ref()?.drawn.get(i)).map_or_else(
                    || {
                        let room = st.desk.as_ref().map_or(ui.bounds, |d| d.regions[d.active.min(d.regions.len() - 1)].area);
                        point(room.x + room.w / 2.0, room.y + room.h / 3.0)
                    },
                    Rect::center,
                );
                view::open_menu(st, at, about);
                None
            }
            (VK_ESCAPE, ..) => {
                if st.pane().selected.is_empty() {
                    // Closes a group that is open.
                    ui.mem.keys.push(k);
                }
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
    let item = |icon, label, keys, act| MenuItem { dot: None, icon, label, keys, act };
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
    let names: Vec<String> = chosen.iter().map(|e| e.text.to_string()).collect();
    let in_group = st.desk.as_ref().is_some_and(|d| names.iter().any(|n| d.group_with(n).is_some()));
    let pane = st.pane();
    let chosen = pane.selected_entries();
    let groups = match about {
        About::Group(id) => vec![vec![
            item(Icon::OPEN_IN_NEW, "Open", "", Act::OpenGroup(id)),
            item(Icon::GRID_VIEW, "Take everything out", "", Act::Dissolve(id)),
        ]],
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
            if in_group {
                change.push(item(Icon::GRID_VIEW, "Take out of the group", "", Act::Ungroup(names)));
            } else if names.len() > 1 {
                change.push(item(Icon::GRID_VIEW, "Group", "", Act::Group(names)));
            }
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
    fn groups_take_files_and_give_them_back() {
        let mut desk = Desk::empty();
        desk.is_test = true;
        desk.place_regions(vec![(String::new(), rect(0.0, 0.0, 1000.0, 800.0), 1.0)]);
        desk.now = places(&[("a", [2.0, 3.0]), ("b", [4.0, 0.0])]);
        desk.saved.places = desk.now.clone();
        desk.group(vec!["a".into(), "b".into()], None);
        assert_eq!((desk.saved.places.get("::group 1"), desk.saved.places.get("a")), (Some(&[2.0, 3.0]), None));
        desk.group(vec!["c".into()], Some(1));
        desk.renamed("c", "d");
        desk.saved.groups[0].name = "Taxes".into();
        desk.group(vec!["a".into(), "b".into(), "d".into()], Some(1));
        assert_eq!((&*desk.saved.groups[0].name, desk.saved.groups[0].id), ("Taxes", 1), "let go on itself");
        assert_eq!(desk.saved.groups[0].files, ["a", "b", "d"]);
        // In another group a file leaves the first one.
        desk.group(vec!["a".into(), "e".into()], None);
        assert_eq!((desk.saved.groups.len(), desk.saved.groups[0].files.len()), (2, 2));
        assert!(!desk.take_out(&["x".into()], None) && desk.take_out(&["b".into(), "d".into()], None));
        assert_eq!((desk.saved.groups.len(), desk.saved.groups[0].id), (1, 2), "an empty one goes");
        desk.dissolve(2);
        assert!(desk.saved.groups.is_empty());
        assert_eq!((group_of(Path::new("::group 12")), group_of(Path::new(r"C:\a"))), (Some(12), None));
    }

    #[test]
    fn a_smaller_display_does_not_change_the_places() {
        let mut desk = Desk::empty();
        desk.saved.places = places(&[("low", [0.0, 8.0]), ("top", [0.0, 0.0])]);
        // Not done, so nothing is written to the disk.
        desk.place_regions(vec![(String::new(), rect(0.0, 0.0, 400.0, 300.0), 1.0)]);
        let small = desk.lay_out(&["low", "top"], false);
        assert!(small.iter().all(Option::is_some) && desk.now["low"] != [0.0, 8.0]);
        assert_eq!(desk.saved.places["low"], [0.0, 8.0]);
        desk.place_regions(vec![(String::new(), rect(0.0, 0.0, 400.0, 1400.0), 1.0)]);
        desk.lay_out(&["low", "top"], false);
        assert_eq!(desk.now["low"], [0.0, 8.0]);
    }

    #[test]
    fn icons_on_two_displays() {
        let mut desk = Desk::empty();
        desk.is_test = true;
        (desk.icons.all, desk.adopting) = (true, false);
        let (one, two) = ((String::new(), rect(0.0, 0.0, 400.0, 300.0), 1.0), ("two".to_owned(), rect(400.0, 100.0, 1000.0, 900.0), 1.5));
        desk.place_regions(vec![one.clone(), two.clone()]);
        assert_eq!((desk.regions[0].count, desk.regions[1].first), ((3, 2), 4));
        let areas = desk.lay_out(&["a", "b"], true);
        assert!(areas.iter().flatten().all(|r| r.right() < 400.0), "the main one is filled first");
        // To the other display, where everything is larger.
        desk.move_by(&["b".to_owned()], (700.0, 300.0));
        assert_eq!((&*desk.saved.displays["b"], desk.saved.places["b"].map(f32::fract)), ("two", [0.0, 0.0]));
        let there = desk.lay_out(&["a", "b"], true)[1].unwrap();
        assert!(there.x > 400.0 && (there.w / areas[1].unwrap().w - 1.5).abs() < 0.01);
        desk.renamed("b", "c");
        assert_eq!(desk.saved.displays["c"], "two");
        // Without that display it is on the main one for a while.
        let kept = desk.saved.clone();
        desk.place_regions(vec![one.clone()]);
        assert!(desk.lay_out(&["a", "c"], true)[1].unwrap().right() < 400.0);
        assert_eq!(desk.saved, kept);
        desk.place_regions(vec![one, two]);
        assert_eq!(desk.lay_out(&["a", "c"], true)[1], Some(there));
        desk.move_by(&["c".to_owned()], (-900.0, 0.0));
        assert_eq!(desk.saved.displays.get("c"), None);
        // More than the main one has room for go on beside it, and never into the column between them.
        let names: Vec<String> = (0..12).map(|i| format!("f{i}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let areas = desk.lay_out(&names, false);
        assert!(areas.iter().flatten().filter(|r| r.x > 400.0).count() >= 6 && desk.now.values().all(|p| p[0] != 3.0));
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
