//! Two files or two folders beside each other.

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use monet_material::{Color, shape, text};
use monet_platform::{
    compare::{How, Result, Row},
    icons::IconSource,
};
use monet_ui::{Align, Emphasis, Icon, Rect, Ui, id, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_UP};

use super::{State, count, space::sheet, title};

pub struct Compare {
    pub left: PathBuf,
    pub right: PathBuf,
    pub stop: Arc<AtomicBool>,
    pub result: Option<Result>,
    /// Where each group of changed lines begins.
    groups: Vec<usize>,
    /// The one that was jumped to.
    group: Option<usize>,
}

impl Compare {
    pub fn new(left: PathBuf, right: PathBuf) -> Self {
        Self { left, right, stop: Arc::default(), result: None, groups: vec![], group: None }
    }

    pub fn finish(&mut self, result: Result) {
        if let Result::Text(rows) = &result {
            self.groups = groups(rows);
        }
        self.result = Some(result);
    }
}

impl Drop for Compare {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn groups(rows: &[Row]) -> Vec<usize> {
    (0..rows.len()).filter(|i| !rows[*i].same && (*i == 0 || rows[*i - 1].same)).collect()
}

const LINE: f32 = 20.0;

pub fn draw(ui: &mut Ui, st: &mut State) {
    let Some(mut c) = st.compare.take() else { return };
    let s = ui.s;
    let (mut area, mut head, close) = sheet(ui, "compare", Icon::CONTENT_COPY, "Compare");
    if close {
        ui.mem.focus = 0;
        return ui.redraw();
    }
    let names = area.cut_top(44.0);
    area.cut_top(8.0);
    let half = (area.w - 8.0) / 2.0;
    for (path, x) in [(&c.left, names.x), (&c.right, names.x + half + 8.0)] {
        ui.text(rect(x, names.y, half, 22.0), &title(path), text::TITLE_SMALL, s.on_surface, Align::Start);
        let folder = path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        ui.text(rect(x, names.y + 22.0, half, 18.0), &folder, text::BODY_SMALL, s.on_surface_variant, Align::Start);
    }
    let summary = match &c.result {
        None => "Comparing…".to_owned(),
        Some(Result::Same) => "Both are the same".to_owned(),
        Some(Result::SameWords) => "The same text".to_owned(),
        Some(Result::Text(_)) => count(c.groups.len(), "difference"),
        Some(Result::Bytes { .. }) => "They differ".to_owned(),
        Some(Result::Folders { differ, same, .. }) => {
            format!("{}, {} the same", count(differ.len(), "difference"), count(*same as usize, "file"))
        }
        Some(Result::Failed(_)) => "Could not be compared".to_owned(),
    };
    let key = id("compare-list");
    if let Some(Result::Text(rows)) = &c.result {
        let mut to = None;
        for (icon, label, code, down) in
            [(Icon::KEYBOARD_ARROW_DOWN, "Next difference", VK_DOWN, true), (Icon::KEYBOARD_ARROW_UP, "Previous difference", VK_UP, false)]
        {
            if ui.icon_button(id(("compare-go", label)), head.cut_right(40.0), icon, label, Emphasis::Plain, None).clicked
                | ui.take_key(code)
            {
                to = Some(match (c.group, down) {
                    (None, _) => 0,
                    (Some(g), true) => (g + 1).min(c.groups.len().saturating_sub(1)),
                    (Some(g), false) => g.saturating_sub(1),
                });
            }
        }
        // The first one comes into view by itself.
        if c.group.is_none() && !c.groups.is_empty() {
            to = Some(0);
        }
        if let Some(row) = to.and_then(|g| c.groups.get(g)) {
            c.group = to;
            let most = (rows.len() as f32 * LINE - area.h).max(0.0);
            ui.scroll_to(key, (*row as f32 * LINE - area.h / 3.0).clamp(0.0, most));
            ui.redraw();
        }
    }
    ui.text(head, &summary, text::TITLE_SMALL, s.on_surface_variant, Align::Start);

    ui.fill(area, shape::M, s.surface);
    match &c.result {
        Some(Result::Text(rows)) => ui.scroll(key, area, rows.len() as f32 * LINE, |ui, top| {
            let first = ((area.y - top.y) / LINE).floor().max(0.0) as usize;
            let shown = (area.h / LINE).ceil() as usize + 1;
            for (i, row) in rows.iter().enumerate().skip(first).take(shown) {
                let y = top.y + i as f32 * LINE;
                let marked = |own: bool| {
                    if row.same {
                        None
                    } else if own {
                        Some(true)
                    } else {
                        Some(false)
                    }
                };
                side(
                    ui,
                    rect(area.x, y, half, LINE),
                    row.left.as_ref(),
                    marked(row.left.is_some()),
                    (s.error_container.alpha(0.45), s.on_surface),
                );
                let r = rect(area.x + half + 8.0, y, half, LINE);
                side(ui, r, row.right.as_ref(), marked(row.right.is_some()), (s.primary_container.alpha(0.7), s.on_surface));
            }
        }),
        Some(Result::Folders { differ, capped, .. }) => {
            const ROW: f32 = 32.0;
            let extra = usize::from(*capped);
            ui.scroll(key, area, (differ.len() + extra) as f32 * ROW, |ui, top| {
                let first = ((area.y - top.y) / ROW).floor().max(0.0) as usize;
                let shown = (area.h / ROW).ceil() as usize + 1;
                for i in (first..differ.len() + extra).take(shown) {
                    let mut r = rect(area.x + 16.0, top.y + i as f32 * ROW, area.w - 32.0, ROW);
                    let Some((name, how)) = differ.get(i) else {
                        ui.text(r, "There are more", text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
                        continue;
                    };
                    let (words, back, ink) = match how {
                        How::OnlyLeft => ("Only left", s.error_container, s.on_error_container),
                        How::OnlyRight => ("Only right", s.primary_container, s.on_primary_container),
                        How::Different => ("Different", s.tertiary_container, s.on_tertiary_container),
                        How::Unknown => ("Not compared", s.surface_container_highest, s.on_surface_variant),
                    };
                    let mark = r.cut_left(104.0).centered(104.0, 22.0);
                    ui.fill(mark, shape::FULL, back);
                    ui.text(mark, words, text::LABEL_MEDIUM, ink, Align::Center);
                    r.cut_left(12.0);
                    ui.text(r, if name.is_empty() { "The folder itself" } else { name }, text::BODY_MEDIUM, s.on_surface, Align::Start);
                }
            });
        }
        other => {
            // Pictures say more than a number.
            let mut below = area;
            let words = match other {
                None => "This can take a while",
                Some(Result::Same) => "Every byte is the same.",
                Some(Result::SameWords) => "Only the line endings, an empty line at the end or the way the letters are stored differ.",
                Some(Result::Failed(why)) => why,
                Some(Result::Bytes { at }) => {
                    &format!("These are no texts, or very long ones. The first difference is at byte {}.", at + 1)
                }
                _ => "",
            };
            let pictures = matches!(other, Some(Result::Bytes { .. }));
            let line = if pictures { below.cut_bottom(48.0) } else { below };
            ui.text(line, words, text::BODY_MEDIUM, s.on_surface_variant, Align::Center);
            if pictures {
                let edge = (half - 32.0).min(below.h - 32.0).clamp(32.0, 512.0);
                for (path, x) in [(&c.left, below.x), (&c.right, below.x + half + 8.0)] {
                    let r = rect(x, below.y, half, below.h).centered(edge, edge);
                    st.icons.draw(ui, &IconSource::Thumbnail(path.clone()), r, shape::S, true);
                }
            }
        }
    }
    st.compare = Some(c);
}

/// One line of one text. `own` is `Some(false)` where the other text has a line and this one has none.
fn side(ui: &mut Ui, mut r: Rect, line: Option<&(usize, String)>, own: Option<bool>, (back, ink): (Color, Color)) {
    let s = ui.s;
    match own {
        Some(true) => ui.fill(r, 0.0, back),
        Some(false) => ui.fill(r, 0.0, s.surface_container),
        None => {}
    }
    let Some((number, words)) = line else { return };
    let (quiet, ink) = if own.is_some() { (ink.alpha(0.7), ink) } else { (s.on_surface_variant, s.on_surface) };
    ui.text(r.cut_left(48.0), &number.to_string(), text::LABEL_SMALL, quiet, Align::End);
    r.cut_left(12.0);
    ui.text(r, &words.replace('\t', "    "), text::BODY_SMALL, ink, Align::Start);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_that_follow_each_other_are_one() {
        let row = |same| Row { left: None, right: None, same };
        assert_eq!(groups(&[false, false, true, false, true].map(row)), [0, 3]);
        assert!(groups(&[row(true)]).is_empty());
    }
}
