//! What is in the selected file: in a pane at the side, or large over the window (quick look).

use std::{
    io::Read,
    path::{Path, PathBuf},
};

use monet_material::{shape, text};
use monet_platform::{
    Image,
    icons::{self, IconSource},
    image,
    listing::Entry,
};
use monet_ui::{Align, Emphasis, Gfx, Icon, Info, Rect, Role, Sense, Ui, id, rect};
use windows::Win32::{Graphics::Direct2D::ID2D1Bitmap1, UI::Input::KeyboardAndMouse::*};

use super::{
    Act, State, count,
    view::{Picture, date_of, kind_of, size_text},
};

/// The longer side of a picture, in pixels.
const LARGEST: u32 = 1600;
/// How much of a text is read.
const WORDS: u64 = 16 * 1024;

/// A file in the state it had, so that a changed one is read again.
pub type Key = (PathBuf, i64, u64);

/// Read on another thread.
pub enum Loaded {
    /// With the size that the file has.
    Picture(Image, Option<(u32, u32)>),
    Words(String),
    Nothing,
}

#[derive(Default)]
enum Body {
    Picture(ID2D1Bitmap1, (u32, u32), Option<(u32, u32)>),
    Words(String),
    #[default]
    Nothing,
}

#[derive(Default)]
pub struct Preview {
    /// What is on the screen now, `None` when nothing is shown.
    wanted: Option<Key>,
    /// What `body` is about.
    shown: Option<Key>,
    body: Body,
    loading: bool,
    /// Large over the window.
    pub look: bool,
}

impl Preview {
    /// The next one to read. One at a time, so that holding an arrow key does not start a hundred.
    pub fn next(&mut self) -> Option<Key> {
        if self.wanted.is_none() {
            (self.shown, self.body) = (None, Body::Nothing);
        }
        let next = self.wanted.clone().filter(|w| !self.loading && self.shown.as_ref() != Some(w));
        self.loading |= next.is_some();
        next
    }

    pub fn receive(&mut self, gfx: &Gfx, key: Key, loaded: Loaded) {
        self.loading = false;
        if self.wanted.as_ref() != Some(&key) {
            return;
        }
        self.body = match loaded {
            Loaded::Picture(i, real) => {
                gfx.bitmap(i.width, i.height, &i.bgra).map_or(Body::Nothing, |b| Body::Picture(b, (i.width, i.height), real))
            }
            Loaded::Words(words) => Body::Words(words),
            Loaded::Nothing => Body::Nothing,
        };
        self.shown = Some(key);
    }

    /// The graphics device is a new one.
    pub fn forget(&mut self) {
        (self.shown, self.body) = (None, Body::Nothing);
    }
}

pub fn load(path: &Path) -> Loaded {
    if let Some(picture) = image::load_file(path, LARGEST) {
        return Loaded::Picture(picture, image::size_of_file(path));
    }
    if let Some(picture) = icons::load(&IconSource::Thumbnail(path.to_owned()), 512) {
        return Loaded::Picture(picture, None);
    }
    let mut bytes = vec![];
    let read = std::fs::File::open(path).and_then(|f| f.take(WORDS).read_to_end(&mut bytes));
    read.ok().and_then(|_| words(&bytes)).map_or(Loaded::Nothing, Loaded::Words)
}

/// The text in these bytes, if it is one.
fn words(bytes: &[u8]) -> Option<String> {
    let wide =
        |from: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].as_chunks::<2>().0.iter().map(|b| from(*b)).collect::<Vec<_>>());
    let text = match bytes {
        [] => return None,
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ if bytes.iter().any(|b| *b < 32 && !matches!(b, b'\t' | b'\r' | b'\n' | 0x0C | 0x1B)) => return None,
        _ => String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').to_owned(),
    };
    // Tabs are as wide as the font wants, which is too much here.
    Some(text.replace("\r\n", "\n").replace('\t', "    "))
}

/// The one file that is selected.
fn chosen(st: &mut State) -> Option<(Entry, PathBuf)> {
    let pane = st.pane();
    match pane.selected_entries()[..] {
        [e] if !pane.is_home() => Some((e.clone(), pane.path_of(e))),
        _ => None,
    }
}

/// The pane at the side. `tab` is taken out of the state while it is drawn, so this comes after it.
pub fn side(ui: &mut Ui, st: &mut State, r: Rect) {
    let s = ui.s;
    ui.fill(r, shape::L_INCREASED, s.surface);
    let area = r.inset(16.0);
    match chosen(st) {
        Some((e, path)) => {
            let date = st.pane().date_label();
            show(ui, st, date, &e, &path, area)
        }
        None => {
            let n = st.pane().selected.len();
            let words = if n == 0 { "Select a file to see it here".to_owned() } else { count(n, "item") };
            ui.text(area, &words, text::BODY_MEDIUM, s.on_surface_variant, Align::Center);
        }
    }
}

pub fn show(ui: &mut Ui, st: &mut State, date: &str, e: &Entry, path: &Path, r: Rect) {
    let s = ui.s;
    let mut area = r;
    let facts = area.cut_bottom(72.0);
    area.cut_bottom(12.0);
    let (icon, kind, picture) = kind_of(e);
    let key = (path.to_owned(), e.modified, e.size);
    // Looking into a file that is only online would download it.
    let reads = !e.is_folder() && !e.is_online_only() && !e.packed;
    if reads {
        st.preview.wanted = Some(key.clone());
    }
    let is_there = reads && st.preview.shown.as_ref() == Some(&key);
    let mut size = None;
    match &st.preview.body {
        Body::Picture(bitmap, (w, h), real) if is_there => {
            size = *real;
            let (w, h) = (*w as f32 / ui.scale, *h as f32 / ui.scale);
            let by = (area.w / w).min(area.h / h).min(1.0);
            ui.image(bitmap, area.centered(w * by, h * by), shape::M, 1.0);
        }
        Body::Words(words) if is_there => {
            ui.fill(area, shape::M, s.surface_container);
            let inner = area.inset(12.0);
            const LINES: u32 = 400;
            let height = ui.paragraph_height(inner.w, words, text::BODY_SMALL, LINES);
            ui.scroll(id(("files-words", path)), inner, height, |ui, c| {
                ui.paragraph(rect(c.x, c.y, inner.w, height), words, text::BODY_SMALL, s.on_surface, Align::Start, LINES);
            });
        }
        _ => {
            let edge = area.w.min(area.h).min(96.0);
            let face = area.centered(edge, edge);
            let own = picture == Picture::Icon && st.icons.draw(ui, &IconSource::Path(path.to_owned()), face, 0.0, true);
            if !own {
                ui.icon(face, icon, edge * 0.8, 1.0, if e.is_folder() { s.primary } else { s.on_surface_variant });
            }
        }
    }
    let mut facts = facts;
    ui.text(facts.cut_top(24.0), &e.text, text::TITLE_SMALL, s.on_surface, Align::Start);
    let mut line = kind;
    if !e.is_folder() || e.measured {
        line += &format!("  ·  {}", size_text(e.size));
    }
    if let Some((w, h)) = size {
        line += &format!("  ·  {w} × {h}");
    }
    ui.text(facts.cut_top(22.0), &line, text::BODY_SMALL, s.on_surface_variant, Align::Start);
    let changed = if e.is_online_only() {
        "Only online".to_owned()
    } else if e.modified == 0 {
        String::new()
    } else {
        format!("{} {}", date, date_of(e.modified))
    };
    ui.text(facts.cut_top(22.0), &changed, text::BODY_SMALL, s.on_surface_variant, Align::Start);
}

/// Nothing on the screen asks for a file until one of the views does.
pub fn begin(st: &mut State) {
    st.preview.wanted = None;
}

/// The large view. The arrows go on to the next file.
pub fn look(ui: &mut Ui, st: &mut State) {
    if !st.preview.look {
        return;
    }
    let mut close = ui.take_key(VK_SPACE) | ui.take_key(VK_ESCAPE);
    if ui.take_key(VK_RETURN) {
        st.act(Act::OpenSelected);
        close = true;
    }
    ui.take_text();
    let columns = st.pane().columns.max(1) as isize;
    for (key, by) in [(VK_RIGHT, 1), (VK_LEFT, -1), (VK_DOWN, columns), (VK_UP, -columns)] {
        if ui.take_key(key) {
            st.pane().walk(by, false);
            ui.redraw();
        }
    }
    let Some((e, path)) = chosen(st) else {
        st.preview.look = false;
        return ui.redraw();
    };
    let s = ui.s;
    let shade = || Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    close |= ui.interact(id("files-look-shade"), ui.bounds, Sense::CLICK, shade()).clicked;
    ui.fill(ui.bounds, 0.0, s.scrim.alpha(0.5));
    let r = ui.bounds.inset_xy((ui.bounds.w * 0.08).max(16.0), (ui.bounds.h * 0.06).max(16.0));
    // Takes the clicks beside the picture.
    ui.interact(id("files-look"), r, Sense::CLICK, shade());
    ui.shadow(r, shape::XL, 1.0);
    ui.fill(r, shape::XL, s.surface_container_high);
    let mut area = r.inset(20.0);
    let mut head = area.cut_top(40.0);
    close |= ui.icon_button(id("files-look-x"), head.cut_right(40.0), Icon::CLOSE, "Close", Emphasis::Plain, None).clicked;
    head.cut_right(8.0);
    let w = ui.button_width("Open", true);
    if ui.button(id("files-look-open"), head.cut_right(w), "Open", Some(Icon::OPEN_IN_NEW), Emphasis::Tonal).clicked {
        st.act(Act::OpenSelected);
        close = true;
    }
    area.cut_top(8.0);
    let date = st.pane().date_label();
    show(ui, st, date, &e, &path, area);
    if close {
        st.preview.look = false;
        ui.mem.focus = 0;
        ui.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_a_text() {
        assert_eq!(words(b"a\r\n\tb").as_deref(), Some("a\n    b"));
        assert_eq!(words(&[0xFF, 0xFE, 0x61, 0, 0xE4, 0]).as_deref(), Some("aä"));
        assert_eq!(words("\u{feff}ü".as_bytes()).as_deref(), Some("ü"));
        assert_eq!((words(b""), words(b"MZ\0\x01")), (None, None));
    }
}
