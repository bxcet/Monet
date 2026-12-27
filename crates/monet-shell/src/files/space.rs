//! Disk usage as a picture: the larger something is, the larger is its area. Clicking a folder goes into it.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use monet_material::{Color, Scheme, motion, shape, text};
use monet_platform::space::{Count, Node};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, id, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_BACK, VK_ESCAPE};

use super::{Act, State, count, title, view::size_text};

pub struct Space {
    pub path: PathBuf,
    pub count: Arc<Count>,
    pub stop: Arc<AtomicBool>,
    /// `None` while the disk is read.
    pub tree: Option<Node>,
    /// The way from the top to the folder that is shown.
    way: Vec<usize>,
}

impl Space {
    pub fn new(path: PathBuf) -> Self {
        Self { path, count: Arc::default(), stop: Arc::default(), tree: None, way: vec![] }
    }
}

impl Drop for Space {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Divides an area among sizes, the largest first, into pieces that are as square as possible (Bruls, Huizing and van Wijk, "Squarified
/// Treemaps").
fn divide(sizes: &[f64], area: Rect) -> Vec<Rect> {
    let sum: f64 = sizes.iter().sum();
    let mut out = Vec::with_capacity(sizes.len());
    if sum <= 0.0 || area.w <= 0.0 || area.h <= 0.0 {
        out.resize(sizes.len(), rect(area.x, area.y, 0.0, 0.0));
        return out;
    }
    let scale = f64::from(area.w) * f64::from(area.h) / sum;
    let mut left = area;
    let mut rest = sizes;
    while !rest.is_empty() {
        let side = f64::from(left.w.min(left.h)).max(1e-6);
        // The worst shape in a row along the shorter side.
        let worst = |row: &[f64]| {
            let all: f64 = row.iter().sum::<f64>() * scale;
            let (most, least) = (row[0] * scale, row[row.len() - 1] * scale);
            (side * side * most / (all * all)).max(all * all / (side * side * least.max(1e-9)))
        };
        let mut n = 1;
        while n < rest.len() && worst(&rest[..=n]) <= worst(&rest[..n]) {
            n += 1;
        }
        let thick = (rest[..n].iter().sum::<f64>() * scale / side) as f32;
        let wide = left.w >= left.h;
        let mut row = if wide { left.cut_left(thick) } else { left.cut_top(thick) };
        for size in &rest[..n] {
            let part = (size * scale / f64::from(thick).max(1e-6)) as f32;
            out.push(if wide { row.cut_top(part) } else { row.cut_left(part) });
        }
        rest = &rest[n..];
    }
    out
}

/// The folder at the end of a way.
fn at<'a>(tree: &'a Node, way: &[usize]) -> &'a Node {
    way.iter().fold(tree, |n, i| n.children.get(*i).unwrap_or(n))
}

fn colors(s: &Scheme, i: usize, is_folder: bool) -> (Color, Color) {
    if !is_folder {
        return (s.surface_container_highest, s.on_surface_variant);
    }
    [
        (s.primary_container, s.on_primary_container),
        (s.tertiary_container, s.on_tertiary_container),
        (s.secondary_container, s.on_secondary_container),
    ][i % 3]
}

/// The large sheet that this and the comparison are on. Returns the room under the head, and whether it is to be closed.
pub fn sheet(ui: &mut Ui, name: &'static str, icon: Icon, words: &str) -> (Rect, Rect, bool) {
    let s = ui.s;
    let shade = || Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    ui.interact(id(("large-shade", name)), ui.bounds, Sense::CLICK, shade());
    ui.fill(ui.bounds, 0.0, s.scrim.alpha(0.5));
    let r = ui.bounds.inset_xy(24.0, 20.0);
    ui.shadow(r, shape::XL, 1.0);
    ui.fill(r, shape::XL, s.surface_container_low);
    let mut area = r.inset(20.0);
    let mut head = area.cut_top(40.0);
    area.cut_top(12.0);
    let close = ui.icon_button(id(("large-x", name)), head.cut_right(40.0), Icon::CLOSE, "Close", Emphasis::Plain, None).clicked;
    head.cut_right(8.0);
    ui.icon(head.cut_left(24.0), icon, 24.0, 1.0, s.primary);
    head.cut_left(12.0);
    let w = ui.gfx.measure(words, text::TITLE_LARGE).min(head.w * 0.6);
    ui.text(head.cut_left(w + 2.0), words, text::TITLE_LARGE, s.on_surface, Align::Start);
    head.cut_left(16.0);
    (area, head, close | ui.take_key(VK_ESCAPE))
}

pub fn draw(ui: &mut Ui, st: &mut State) {
    let Some(mut space) = st.space.take() else { return };
    let s = ui.s;
    let (mut area, mut head, close) = sheet(ui, "space", Icon::HARD_DRIVE, &format!("What takes the room in {}", title(&space.path)));
    if close {
        ui.mem.focus = 0;
        return ui.redraw();
    }
    let Some(tree) = &space.tree else {
        let (files, bytes) = (space.count.files.load(Ordering::Relaxed), space.count.bytes.load(Ordering::Relaxed));
        let r = area.centered(area.w, 60.0);
        ui.text(rect(r.x, r.y, r.w, 32.0), &size_text(bytes), text::HEADLINE_SMALL, s.on_surface, Align::Center);
        let words = format!("{} so far", count(files as usize, "file"));
        ui.text(rect(r.x, r.y + 34.0, r.w, 24.0), &words, text::BODY_MEDIUM, s.on_surface_variant, Align::Center);
        ui.wake_after(Duration::from_millis(200));
        st.space = Some(space);
        return;
    };
    let mut path = space.path.clone();
    (0..space.way.len()).for_each(|i| path.push(&at(tree, &space.way[..=i]).name));
    let node = at(tree, &space.way);
    let mut go = None;
    let up =
        ui.icon_button(id("space-up"), head.cut_left(40.0), Icon::ARROW_UPWARD, "Up", Emphasis::Plain, None).clicked | ui.take_key(VK_BACK);
    if up && !space.way.is_empty() {
        go = Some(space.way[..space.way.len() - 1].to_vec());
    }
    head.cut_left(8.0);
    let w = ui.button_width("Show the folder", false);
    if ui.button(id("space-show"), head.cut_right(w).centered(w, 36.0), "Show the folder", None, Emphasis::Tonal).clicked {
        st.act(Act::Go(path.clone()));
        ui.mem.focus = 0;
        return ui.redraw();
    }
    head.cut_right(12.0);
    let words = if space.way.is_empty() { size_text(node.size) } else { format!("{}  ·  {}", node.name, size_text(node.size)) };
    ui.text(head, &words, text::TITLE_SMALL, s.on_surface, Align::Start);

    let foot = area.cut_bottom(32.0);
    area.cut_bottom(8.0);
    // What is left over is many small things.
    let small = node.size.saturating_sub(node.children.iter().map(|c| c.size).sum());
    let sizes: Vec<f64> = node.children.iter().map(|c| c.size as f64).collect();
    let share = if node.size == 0 { 0.0 } else { small as f64 / node.size as f64 };
    let mut map = area;
    let rest = (share > 0.002).then(|| map.cut_right((area.w as f64 * share) as f32));
    let mut told = None;
    // Another folder comes in softly.
    let t = ui.spring_from(id(("space", &path)), 0, 0.0, 1.0, motion::DEFAULT_EFFECTS);
    ui.with_alpha(t.clamp(0.0, 1.0), |ui| {
        for (i, (c, r)) in node.children.iter().zip(divide(&sizes, map)).enumerate() {
            let r = r.inset(1.5);
            if r.w < 2.0 || r.h < 2.0 {
                continue;
            }
            let (back, ink) = colors(s, i, c.is_folder);
            let label = format!("{}, {}", c.name, size_text(c.size));
            let resp = ui.interact(id(("space-part", &path, i)), r, Sense::CLICK, Info::button(&label));
            let round = shape::S.min(r.w / 4.0).min(r.h / 4.0);
            ui.fill(r, round, back);
            // One level deeper, to see what a folder is made of.
            if c.is_folder && r.w > 60.0 && r.h > 60.0 {
                let mut inner = r.inset(4.0);
                inner.cut_top(20.0);
                let known: u64 = c.children.iter().map(|c| c.size).sum();
                let sizes: Vec<f64> = c.children.iter().map(|c| c.size as f64).collect();
                let mut part = inner;
                part.cut_right((inner.w as f64 * (1.0 - known as f64 / c.size.max(1) as f64)) as f32);
                for q in divide(&sizes, part) {
                    let q = q.inset(1.0);
                    if q.w > 3.0 && q.h > 3.0 {
                        ui.fill(q, shape::XS.min(q.w / 4.0).min(q.h / 4.0), ink.alpha(0.12));
                    }
                }
            }
            ui.state_layer(&resp, r, round, ink);
            if resp.focus_visible {
                ui.stroke(r, round, 2.0, s.primary);
            }
            if r.w > 48.0 && r.h > 24.0 {
                let line = rect(r.x + 8.0, r.y + 4.0, r.w - 16.0, 18.0);
                let size = size_text(c.size);
                let wide = ui.gfx.measure(&size, text::LABEL_SMALL);
                if line.w > wide + 70.0 {
                    ui.text(line, &size, text::LABEL_SMALL, ink.alpha(0.8), Align::End);
                    ui.text(rect(line.x, line.y, line.w - wide - 8.0, line.h), &c.name, text::LABEL_MEDIUM, ink, Align::Start);
                } else {
                    ui.text(line, &c.name, text::LABEL_MEDIUM, ink, Align::Start);
                }
            }
            if resp.hovered || resp.focus_visible {
                told = Some(format!("{}  ·  {}  ·  {:.1}%", c.name, size_text(c.size), c.size as f64 / node.size.max(1) as f64 * 100.0));
            }
            if resp.clicked {
                if c.is_folder && !c.children.is_empty() {
                    go = Some(space.way.iter().copied().chain([i]).collect());
                } else {
                    st.act(if c.is_folder { Act::Go(path.join(&c.name)) } else { Act::ShowIn(path.join(&c.name)) });
                    st.act(Act::CloseLarge);
                }
            }
        }
        if let Some(r) = rest.map(|r| r.inset(1.5)).filter(|r| r.w > 2.0) {
            ui.fill(r, shape::S.min(r.w / 4.0), s.surface_container);
            if r.w > 60.0 {
                ui.text(r, "Small things", text::LABEL_MEDIUM, s.on_surface_variant, Align::Center);
            }
            if ui.pointer().is_some_and(|p| r.contains(p)) {
                told = Some(format!("Many small things  ·  {}", size_text(small)));
            }
        }
    });
    let unread = space.count.unread.load(Ordering::Relaxed);
    let words = told.unwrap_or_else(|| match unread {
        0 => "Click a folder to go into it, a file to see where it is".to_owned(),
        n => format!("{} could not be read and are missing here", count(n as usize, "folder")),
    });
    ui.text(foot, &words, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
    if let Some(way) = go {
        space.way = way;
        ui.redraw();
    }
    st.space = Some(space);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_are_as_large_as_what_they_stand_for() {
        let area = rect(10.0, 20.0, 600.0, 400.0);
        let sizes = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let parts = divide(&sizes, area);
        for (r, size) in parts.iter().zip(sizes) {
            assert!((r.w * r.h - 10_000.0 * size as f32).abs() < 5.0, "{r:?}");
            assert!(r.x >= 9.9 && r.y >= 19.9 && r.right() <= 610.1 && r.bottom() <= 420.1);
            assert!((r.w / r.h).max(r.h / r.w) < 3.0, "not a thin strip: {r:?}");
        }
        for (i, a) in parts.iter().enumerate() {
            for b in &parts[i + 1..] {
                let shared = a.intersect(*b);
                assert!(shared.w <= 0.01 || shared.h <= 0.01);
            }
        }
        assert_eq!((divide(&[], area).len(), divide(&[0.0, 0.0], area).len()), (0, 2));
    }
}
