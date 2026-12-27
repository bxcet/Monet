//! File shelf: a place to put files down for a moment and pick them up somewhere else. It keeps references only.

use std::{
    fs,
    path::{Path, PathBuf},
};

use monet_material::{Color, motion, shape, text};
use monet_platform::{clipboard::Content, icons::IconSource, transfer};
use monet_ui::{Align, Emphasis, Icon, Info, Point, Rect, Role, Sense, Ui, clipboard, id, rect};
use serde::{Deserialize, Serialize};

use crate::{
    app::double_click_time,
    bar::{WIDE, pill, wide},
    clip::Grab,
    config::write_atomic,
    cx::{Action, Cx, Panel},
    panels::empty,
};

const FILE: &str = "shelf.toml";
const MOST: usize = 200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Item {
    path: PathBuf,
    /// Stays when the shelf is cleared.
    #[serde(default)]
    pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shelf {
    items: Vec<Item>,
    /// Files that were not there when somebody last looked.
    #[serde(skip)]
    missing: Vec<PathBuf>,
}

impl Shelf {
    pub fn load() -> Self {
        let file = fs::read_to_string(monet_recovery::state_dir().join(FILE));
        file.ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self) {
        if let Err(error) = toml::to_string(self).map_err(std::io::Error::other).and_then(|t| write_atomic(FILE, &t)) {
            monet_recovery::log(&format!("could not save {FILE}: {error}"));
        }
    }

    pub fn paths(&self) -> Vec<PathBuf> {
        self.items.iter().map(|i| i.path.clone()).collect()
    }

    /// Without the ones that are gone. Windows can look for a file on a lost network drive for a long time.
    fn present(&self) -> Vec<PathBuf> {
        self.items.iter().map(|i| &i.path).filter(|p| !self.missing.contains(p)).cloned().collect()
    }

    pub fn set_missing(&mut self, missing: Vec<PathBuf>) {
        self.missing = missing;
    }

    /// Puts files in front of the item at `at`, or at the end. Files that are there already move.
    /// Returns whether there was room for all.
    pub fn insert(&mut self, files: Vec<PathBuf>, at: Option<usize>) -> bool {
        let mut at = at.unwrap_or(self.items.len()).min(self.items.len());
        let mut room = true;
        // A name that is no valid text cannot be written to the file, which would then not be written at all.
        for path in files.into_iter().filter(|f| f.to_str().is_some()) {
            let known = self.items.iter().position(|i| i.path == path);
            let item = known.map_or(Item { path: path.clone(), pinned: false }, |i| {
                at -= usize::from(i < at);
                self.items.remove(i)
            });
            self.missing.retain(|m| *m != path);
            if self.items.len() < MOST {
                self.items.insert(at, item);
                at += 1;
            } else {
                room = false;
            }
        }
        room
    }
}

// ---- widget --------------------------------------------------------------------------------

pub fn widget_width(cx: &Cx) -> f32 {
    if cx.shelf.items.is_empty() { 44.0 } else { 68.0 }
}

pub fn widget(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let count = cx.shelf.items.len();
    let label = if count == 0 { "File shelf: drop files here".to_owned() } else { format!("File shelf: {count} files") };
    let resp = ui.interact(id("shelf"), r, Sense::CLICK, Info::button(&label));
    pill(ui, cx, &resp, r, "shelf", Color::TRANSPARENT);
    let s = ui.s;
    let over = ui.spring(resp.id, 20, f32::from(u8::from(cx.shelf_over)), motion::FAST_SPATIAL);
    ui.fill(r, shape::L, s.primary_container.alpha(over.clamp(0.0, 1.0)));
    let color = s.on_surface.lerp(s.on_primary_container, over.clamp(0.0, 1.0));
    if r.w >= WIDE {
        let sub = match count {
            0 => "Drop files here".to_owned(),
            1 => "1 file".to_owned(),
            n => format!("{n} files"),
        };
        wide(ui, r, Icon::FOLDER_OPEN, f32::from(u8::from(count > 0)), "File shelf", &sub);
    } else if count == 0 {
        ui.icon(r, Icon::FOLDER_OPEN, 22.0 + 3.0 * over, 0.0, color);
    } else {
        let mut inner = r.inset_xy(11.0, 0.0);
        ui.icon(inner.cut_left(22.0), Icon::FOLDER_OPEN, 22.0 + 3.0 * over, 1.0, color);
        ui.text(inner, &count.to_string(), text::LABEL_LARGE, color, Align::End);
    }
    cx.tip(resp.id, label);
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Shelf, r));
    }
}

// ---- panel ---------------------------------------------------------------------------------

#[derive(Default)]
pub struct ShelfState {
    /// Where files are dragged over the panel.
    pub over: Option<Point>,
    /// Middle of each row as drawn last, to tell where a drop goes.
    rows: Vec<f32>,
    sure: bool,
    grab: Grab,
}

impl ShelfState {
    pub fn index_at(&self, p: Point) -> usize {
        self.rows.iter().position(|y| p.y < *y).unwrap_or(self.rows.len())
    }
}

const PAD: f32 = 20.0;
const ROW: f32 = 60.0;
const SHOWN: usize = 6;

pub fn panel_size(cx: &Cx) -> (f32, f32) {
    let list = match cx.shelf.items.len() {
        0 => 200.0,
        n => 52.0 + n.min(SHOWN) as f32 * (ROW + 2.0) + 52.0,
    };
    (400.0, 2.0 * PAD + 48.0 + list)
}

fn name(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, st: &mut ShelfState, r: Rect) {
    let s = ui.s;
    let over = ui.spring(id("shelf-over"), 0, f32::from(u8::from(st.over.is_some())), motion::DEFAULT_EFFECTS);
    ui.stroke(r.inset(2.0), shape::XL, 3.0, s.primary.alpha(over));
    let mut area = r.inset(PAD);
    let mut head = area.cut_top(48.0);
    head.h -= 8.0;
    let label = "Add from clipboard";
    if ui.icon_button(id("shelf-paste"), head.cut_right(40.0), Icon::CONTENT_PASTE, label, Emphasis::Plain, None).clicked {
        cx.act(Action::ShelfPaste);
    }
    ui.text(head, "File shelf", text::TITLE_LARGE, s.on_surface, Align::Start);
    if cx.shelf.items.is_empty() {
        st.rows.clear();
        let help = "Drag files or folders here, or onto the taskbar button. They stay where they are.";
        return empty(ui, area, Icon::FOLDER_OPEN, "Nothing on the shelf", help);
    }
    let before = cx.shelf.clone();
    let paths = cx.shelf.paths();

    // One handle for everything
    let mut bundle = area.cut_top(44.0);
    area.cut_top(8.0);
    let copy = bundle.cut_right(44.0);
    bundle.cut_right(8.0);
    let label = if paths.len() == 1 { "Drag the file".to_owned() } else { format!("Drag all {}", paths.len()) };
    // Only the mouse can drag. The button next to it is the way with the keyboard.
    let info = Info { role: Role::GenericContainer, label: &label, toggled: None, value: None };
    let resp = ui.interact(id("shelf-all"), bundle, Sense::DRAG, info);
    ui.fill(bundle, 22.0, s.primary_container);
    ui.state_layer(&resp, bundle, 22.0, s.on_primary_container);
    let mut inner = bundle.inset_xy(16.0, 0.0);
    ui.icon(inner.cut_left(20.0), Icon::DRAG_INDICATOR, 20.0, 1.0, s.on_primary_container);
    inner.cut_left(10.0);
    ui.text(inner, &label, text::LABEL_LARGE, s.on_primary_container, Align::Start);
    if st.grab.begins(u64::MAX, resp.drag) {
        cx.act(Action::DragOut(Content::Files(cx.shelf.present().into())));
    }
    if ui.icon_button(id("shelf-copy"), copy.centered(44.0, 44.0), Icon::CONTENT_COPY, "Copy the files", Emphasis::Tonal, None).clicked {
        transfer::copy(Content::Files(cx.shelf.present().into()), false);
    }

    let mut foot = area.cut_bottom(52.0);
    foot.cut_top(12.0);
    let label = if st.sure { "Take all but the pinned ones off" } else { "Clear" };
    let w = ui.button_width(label, true);
    let style = if st.sure { Emphasis::Filled } else { Emphasis::Plain };
    if ui.button(id("shelf-clear"), foot.cut_right(w), label, Some(Icon::DELETE), style).clicked {
        if st.sure {
            cx.shelf.items.retain(|i| i.pinned);
        }
        st.sure = !st.sure;
        ui.ignore_presses(std::time::Duration::from_millis(double_click_time()));
    }
    let label = "Copy paths";
    let w = ui.button_width(label, false).min(foot.w);
    if ui.button(id("shelf-paths"), foot.cut_left(w), label, None, Emphasis::Plain).clicked {
        clipboard::set_text(&paths.iter().map(|p| p.to_string_lossy()).collect::<Vec<_>>().join("\r\n"));
    }

    let count = cx.shelf.items.len();
    let mut take = None;
    st.rows.clear();
    ui.scroll(id("shelf-list"), area, count as f32 * (ROW + 2.0), |ui, mut c| {
        for i in 0..count {
            let r = c.cut_top(ROW);
            c.cut_top(2.0);
            st.rows.push(r.center().y);
            if row(ui, cx, st, i, r, Ui::group_shape(i, count)) {
                take = Some(i);
            }
        }
        if let Some(p) = st.over {
            let i = st.index_at(p);
            let y = st.rows.get(i).map_or(st.rows.last().map_or(0.0, |y| y + ROW / 2.0 + 1.0), |y| y - ROW / 2.0 - 1.0);
            ui.fill(rect(c.x + 8.0, y - 2.0, c.w - 16.0, 4.0), 2.0, s.primary);
        }
    });
    if let Some(i) = take {
        cx.shelf.items.remove(i);
        // Another file lies under the pointer now.
        ui.ignore_presses(std::time::Duration::from_millis(double_click_time()));
    }
    if cx.shelf != before {
        cx.act(Action::ShelfChanged);
    }
}

/// Returns whether the file is to be taken off the shelf.
fn row(ui: &mut Ui, cx: &mut Cx, st: &mut ShelfState, i: usize, r: Rect, corners: monet_ui::Corners) -> bool {
    let s = ui.s;
    let Item { path, pinned } = cx.shelf.items[i].clone();
    let gone = cx.shelf.missing.contains(&path);
    let title = name(&path);
    let key = id(("shelf", &path));
    let resp = ui.interact(key, r, Sense::CLICK | Sense::DRAG, Info::button(&format!("Open {title}")));
    ui.fill(r, corners, s.surface_container_highest.alpha(0.55));
    ui.state_layer(&resp, r, corners, s.on_surface);
    let mut inner = r.inset_xy(12.0, 0.0);
    let face = inner.cut_left(36.0).centered(32.0, 32.0);
    inner.cut_left(12.0);
    if gone {
        ui.icon(face, Icon::WARNING, 24.0, 0.0, s.error);
    } else {
        cx.draw_icon(ui, &IconSource::Path(path.clone()), face);
    }
    let mut button = |ui: &mut Ui, icon: Icon, label: &str, on: Option<bool>| {
        let at = inner.cut_right(32.0).centered(32.0, 32.0);
        ui.icon_button(id((label, &path)), at, icon, &format!("{label}: {title}"), Emphasis::Plain, on).clicked
    };
    let take = button(ui, Icon::CLOSE, "Take off the shelf", None);
    if button(ui, Icon::PUSH_PIN, "Pin", Some(pinned)) {
        cx.shelf.items[i].pinned = !pinned;
    }
    if button(ui, Icon::FOLDER, "Show in folder", None) {
        cx.act(Action::ShowInFolder(path.clone()));
        cx.act(Action::ClosePanel);
    }
    inner.cut_right(8.0);
    let folder = path.parent().map_or_else(String::new, |p| p.to_string_lossy().into_owned());
    let sub = if gone { "Not found".to_owned() } else { folder };
    let b = inner.centered(inner.w, 40.0);
    ui.text(rect(b.x, b.y, b.w, 22.0), &title, text::BODY_LARGE, s.on_surface, Align::Start);
    ui.text(rect(b.x, b.y + 22.0, b.w, 18.0), &sub, text::BODY_SMALL, if gone { s.error } else { s.on_surface_variant }, Align::Start);
    if st.grab.begins(key, resp.drag) {
        cx.act(Action::DragOut(Content::Files([path].into())));
    } else if resp.clicked {
        cx.act(Action::Open(path.to_string_lossy().into_owned()));
        cx.act(Action::ClosePanel);
    }
    take
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &str) -> Vec<PathBuf> {
        names.chars().map(|c| c.to_string().into()).collect()
    }

    fn shown(s: &Shelf) -> String {
        s.items.iter().map(|i| i.path.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn files_go_where_they_are_dropped_and_known_ones_move() {
        let mut s = Shelf::default();
        s.insert(paths("abcd"), None);
        s.insert(paths("x"), Some(1));
        assert_eq!(shown(&s), "axbcd");
        s.items[0].pinned = true;
        // Down, up, onto its own place, and past the end.
        s.insert(paths("a"), Some(3));
        assert_eq!(shown(&s), "xbacd");
        assert!(s.items[2].pinned);
        s.insert(paths("dc"), Some(0));
        assert_eq!(shown(&s), "dcxba");
        s.insert(paths("c"), Some(1));
        s.insert(paths("a"), Some(99));
        assert_eq!(shown(&s), "dcxba");
        s.insert(paths("dd"), Some(0));
        assert_eq!(shown(&s), "dcxba");
        assert!(!s.insert((0..500).map(|i| i.to_string().into()).collect(), None));
        assert_eq!(s.items.len(), MOST);
    }

    #[test]
    fn the_file_keeps_paths_and_pins_only() {
        let mut s = Shelf::default();
        s.insert(vec![r"C:\a b\ü.txt".into()], None);
        s.items[0].pinned = true;
        let text = toml::to_string(&s).unwrap();
        s.set_missing(s.paths());
        assert!(!text.contains("missing"));
        assert_eq!(toml::from_str::<Shelf>(&text).unwrap().items, s.items);
    }
}
