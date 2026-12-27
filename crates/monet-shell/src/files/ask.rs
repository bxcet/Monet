//! Dialogs of Files: the questions of a file operation, how far it is, properties, and tags.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use monet_material::{shape, text};
use monet_platform::talk::{Answer, Question, Talk};
use monet_ui::{Align, Emphasis, Icon, Info as Region, Rect, Role, Sense, Ui, id, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};

use super::{Act, State, count, tags, title, view::size_text};

/// What "Properties" shows.
pub struct Facts {
    pub title: String,
    pub icon: Icon,
    pub rows: Vec<(&'static str, String)>,
    /// To be opened in the window of Windows.
    pub files: Vec<PathBuf>,
}

/// Choosing the tags of some files.
pub struct Tagging {
    pub files: Vec<PathBuf>,
    pub new: String,
}

pub fn is_open(st: &State) -> bool {
    st.facts.is_some() || st.tagging.is_some() || st.talks.iter().any(|t| t.question().is_some())
}

/// A dialog of this size in the middle, with everything under it covered. Returns the room in it.
fn sheet(ui: &mut Ui, name: &'static str, (w, h): (f32, f32), icon: Icon, words: &str) -> Rect {
    let s = ui.s;
    let shade = Region { role: Role::GenericContainer, label: "", toggled: None, value: None };
    ui.interact(id(("sheet", name)), ui.bounds, Sense::CLICK, shade);
    ui.fill(ui.bounds, 0.0, s.scrim.alpha(0.4));
    let r = ui.bounds.centered(w.min(ui.bounds.w - 32.0), h.min(ui.bounds.h - 32.0));
    ui.shadow(r, shape::XL, 1.0);
    ui.fill(r, shape::XL, s.surface_container_high);
    let mut area = r.inset(24.0);
    ui.icon(area.cut_top(24.0), icon, 24.0, 1.0, s.secondary);
    area.cut_top(16.0);
    ui.text(area.cut_top(32.0), words, text::HEADLINE_SMALL, s.on_surface, Align::Center);
    area.cut_top(16.0);
    area
}

/// Buttons at the lower right, the last one at the edge.
fn buttons(ui: &mut Ui, area: &mut Rect, name: (&'static str, u64), all: &[(&str, Emphasis)]) -> Option<usize> {
    let mut foot = area.cut_bottom(40.0);
    area.cut_bottom(20.0);
    let mut hit = None;
    for (i, (label, emphasis)) in all.iter().enumerate().rev() {
        let w = ui.button_width(label, false);
        if ui.button(id(("sheet", name, i)), foot.cut_right(w), label, None, *emphasis).clicked {
            hit = Some(i);
        }
        foot.cut_right(8.0);
    }
    hit
}

pub fn draw(ui: &mut Ui, st: &mut State) {
    // The oldest one stays until it is answered, or a click could answer another one than the one that was read.
    let asked = st.talks.iter().filter_map(|t| Some((t.number(), t.clone(), t.question()?))).min_by_key(|t| t.0);
    if let Some((number, talk, question)) = asked {
        if std::mem::replace(&mut st.asking, number) != number {
            ui.ignore_presses(Duration::from_millis(400));
        }
        if let Some(answer) = ask(ui, &question, number) {
            talk.answer(answer);
            ui.mem.focus = 0;
            ui.redraw();
        }
    } else if st.tagging.is_some() {
        tagging(ui, st);
    } else if st.facts.is_some() {
        facts(ui, st);
    }
}

fn ask(ui: &mut Ui, question: &Question, number: u64) -> Option<Answer> {
    use Answer::*;
    let s = ui.s;
    let forever = "This cannot be undone.";
    let (icon, words, body, all): (Icon, String, String, Vec<(&str, Emphasis, Answer)>) = match question {
        Question::Delete { what } => (
            Icon::DELETE,
            "Delete for good?".into(),
            format!("{what}\n{forever}"),
            vec![("Cancel", Emphasis::Plain, Cancel), ("Delete", Emphasis::Filled, Yes)],
        ),
        Question::Empty { count: n } => (
            Icon::DELETE,
            "Empty the Recycle Bin?".into(),
            format!("{} will be deleted.\n{forever}", count(*n as usize, "item")),
            vec![("Cancel", Emphasis::Plain, Cancel), ("Empty", Emphasis::Filled, Yes)],
        ),
        Question::NoBin { what } => (
            Icon::WARNING,
            "Delete for good?".into(),
            format!("The Recycle Bin cannot take {what}.\n{forever}"),
            vec![("Cancel", Emphasis::Plain, Cancel), ("Delete", Emphasis::Filled, Yes)],
        ),
        Question::Conflict { names, folders, to } => {
            let what = if let [one] = &names[..] { format!("{one} is") } else { format!("{} are", count(names.len(), "item")) };
            let more = match (folders, names.len()) {
                (true, _) => "Replacing puts folders together and replaces the files in them that have the same name.",
                (false, 1) => "Replacing deletes the file that is there now.",
                (false, _) => "Replacing deletes the files that are there now.",
            };
            (
                Icon::CONTENT_COPY,
                format!("Already in “{}”", title(to)),
                format!("{what} there already. {more}"),
                vec![
                    ("Cancel", Emphasis::Plain, Cancel),
                    ("Skip", Emphasis::Plain, Skip),
                    ("Replace", Emphasis::Plain, Replace),
                    ("Keep both", Emphasis::Filled, KeepBoth),
                ],
            )
        }
        Question::Failed { items, again } => {
            let mut all = vec![("Close", Emphasis::Plain, Cancel)];
            if *again {
                all.push(("Try again", Emphasis::Filled, Yes));
            }
            (Icon::ERROR, format!("{} did not work", count(items.len(), "item")), String::new(), all)
        }
    };
    let list = if let Question::Failed { items, .. } = question { &items[..] } else { &[] };
    const LINE: f32 = 48.0;
    let height = if list.is_empty() { ui.paragraph_height(432.0, &body, text::BODY_MEDIUM, 6) } else { list.len().min(6) as f32 * LINE };
    let mut area = sheet(ui, "ask", (480.0, 48.0 + 88.0 + height + 60.0), icon, &words);
    let labels: Vec<(&str, Emphasis)> = all.iter().map(|a| (a.0, a.1)).collect();
    let hit = buttons(ui, &mut area, ("ask", number), &labels);
    if list.is_empty() {
        ui.paragraph(area, &body, text::BODY_MEDIUM, s.on_surface_variant, Align::Center, 6);
    } else {
        ui.scroll(id("ask-list"), area, list.len() as f32 * LINE, |ui, c| {
            for (i, (name, why)) in list.iter().enumerate() {
                let r = rect(c.x, c.y + i as f32 * LINE, area.w, LINE);
                ui.text(rect(r.x, r.y + 4.0, r.w, 20.0), name, text::TITLE_SMALL, s.on_surface, Align::Start);
                ui.text(rect(r.x, r.y + 24.0, r.w, 18.0), why, text::BODY_SMALL, s.on_surface_variant, Align::Start);
            }
        });
    }
    // Enter does nothing by itself: what is asked here is worth a look.
    ui.take_key(VK_RETURN);
    if ui.take_key(VK_ESCAPE) { Some(Cancel) } else { hit.map(|i| all[i].2) }
}

/// Operations that take longer than a moment, at the lower right.
pub fn progress(ui: &mut Ui, st: &mut State) {
    const SOON: Duration = Duration::from_millis(600);
    const H: f32 = 116.0;
    let s = ui.s;
    let mut bottom = ui.bounds.bottom() - 48.0;
    let talks: Vec<Arc<Talk>> = st.talks.clone();
    for (i, talk) in talks.iter().enumerate() {
        if talk.question().is_some() {
            continue;
        }
        if let Some(left) = SOON.checked_sub(talk.since.elapsed()) {
            ui.wake_after(left);
            continue;
        }
        let p = talk.progress();
        let w = 360.0_f32.min(ui.bounds.w - 32.0);
        let r = rect(ui.bounds.right() - w - 16.0, bottom - H, w, H);
        bottom -= H + 8.0;
        let shade = Region { role: Role::GenericContainer, label: "", toggled: None, value: None };
        ui.interact(id(("progress", i)), r, Sense::CLICK, shade);
        ui.shadow(r, shape::L, 0.8);
        ui.fill(r, shape::L, s.surface_container_high);
        let mut area = r.inset(16.0);
        let mut head = area.cut_top(36.0);
        let stop = head.cut_right(36.0);
        if ui.icon_button(id(("progress-stop", i)), stop, Icon::CLOSE, "Cancel", Emphasis::Plain, None).clicked {
            talk.cancel();
        }
        let paused = talk.is_paused();
        let (icon, label) = if paused { (Icon::PLAY_ARROW, "Go on") } else { (Icon::PAUSE, "Pause") };
        if ui.icon_button(id(("progress-pause", i)), head.cut_right(36.0), icon, label, Emphasis::Plain, None).clicked {
            talk.pause(!paused);
            ui.redraw();
        }
        let words = match () {
            () if talk.is_cancelled() => "Stopping…".to_owned(),
            () if paused => "Paused".to_owned(),
            () if st.closing => "Closes when this is done".to_owned(),
            () if p.name.is_empty() => "Preparing…".to_owned(),
            () => p.name.clone(),
        };
        ui.text(head, &words, text::TITLE_SMALL, s.on_surface, Align::Start);
        let line = area.cut_top(20.0);
        let track = line.centered(line.w, 4.0);
        ui.fill(track, 2.0, s.secondary_container);
        if let Some(part) = p.part {
            ui.fill(rect(track.x, track.y, (track.w * part).max(4.0), 4.0), 2.0, s.primary);
        }
        let mut words = p.part.map_or_else(String::new, |part| format!("{:.0}%", part * 100.0));
        if p.bytes.1 > 0 {
            words += &format!("  ·  {} of {}", size_text(p.bytes.0), size_text(p.bytes.1));
        }
        ui.text(area, &words, text::BODY_SMALL, s.on_surface_variant, Align::Start);
    }
}

fn facts(ui: &mut Ui, st: &mut State) {
    let Some(f) = st.facts.take() else { return };
    let s = ui.s;
    const LINE: f32 = 30.0;
    let mut area = sheet(ui, "facts", (520.0, 48.0 + 88.0 + f.rows.len() as f32 * LINE + 60.0), f.icon, &f.title);
    let mut all = vec![("Close", Emphasis::Filled)];
    if !f.files.is_empty() {
        all.insert(0, ("More from Windows", Emphasis::Plain));
    }
    let hit = buttons(ui, &mut area, ("facts", 0), &all);
    for (label, value) in &f.rows {
        let mut row = area.cut_top(LINE);
        ui.text(row.cut_left(112.0), label, text::LABEL_LARGE, s.on_surface_variant, Align::Start);
        ui.text(row, value, text::BODY_MEDIUM, s.on_surface, Align::Start);
    }
    let more = all.len() == 2 && hit == Some(0);
    if more {
        st.act(Act::MoreProperties(f.files.clone()));
    }
    if hit.is_some() || ui.take_key(VK_ESCAPE) | ui.take_key(VK_RETURN) {
        ui.mem.focus = 0;
        ui.redraw();
    } else {
        st.facts = Some(f);
    }
}

fn tagging(ui: &mut Ui, st: &mut State) {
    let Some(mut t) = st.tagging.take() else { return };
    let s = ui.s;
    const LINE: f32 = 44.0;
    let names: Vec<String> = st.tags.names().map(str::to_owned).collect();
    let rows = names.len().clamp(1, 7) as f32;
    let words = if let [one] = &t.files[..] { title(one) } else { count(t.files.len(), "item") };
    let mut area = sheet(ui, "tags", (420.0, 48.0 + 88.0 + rows * LINE + 56.0 + 60.0), Icon::STAR, &format!("Tags of {words}"));
    let hit = buttons(ui, &mut area, ("tags", 0), &[("Done", Emphasis::Filled)]);
    let mut add = area.cut_bottom(44.0);
    area.cut_bottom(12.0);
    let field = id("tags-new");
    let button = add.cut_right(44.0).centered(40.0, 40.0);
    add.cut_right(8.0);
    ui.fill(add, shape::S, s.surface_container_highest);
    if ui.is_focused(field) {
        ui.stroke(add.inset(1.0), shape::S, 2.0, s.primary);
    }
    ui.edit(field, add.inset_xy(12.0, 0.0), &mut t.new, "New tag", text::BODY_LARGE);
    let good = tags::is_name(&t.new);
    let entered = ui.take_key(VK_RETURN);
    let mut clicked = false;
    ui.with_alpha(if good { 1.0 } else { 0.38 }, |ui| {
        clicked = ui.icon_button(id("tags-add"), button, Icon::ADD, "Add this tag", Emphasis::Tonal, None).clicked;
    });
    if names.is_empty() {
        ui.text(area, "No tags yet", text::BODY_MEDIUM, s.on_surface_variant, Align::Center);
    }
    ui.scroll(id("tags-list"), area, names.len() as f32 * LINE, |ui, c| {
        for (i, name) in names.iter().enumerate() {
            let r = rect(c.x, c.y + i as f32 * LINE, area.w, LINE - 4.0);
            let on = t.files.iter().all(|f| st.tags.has(f, name));
            let resp = ui.interact(id(("tags-row", name)), r, Sense::CLICK, Region::toggle(Role::CheckBox, name, on));
            ui.fill(r, shape::M, if on { s.secondary_container } else { s.surface_container });
            let color = if on { s.on_secondary_container } else { s.on_surface };
            ui.state_layer(&resp, r, shape::M, color);
            let mut inner = r.inset_xy(14.0, 0.0);
            ui.fill(inner.cut_left(12.0).centered(12.0, 12.0), 6.0, monet_material::tag_color(st.tags.color(name), s.dark));
            inner.cut_left(12.0);
            if on {
                ui.icon(inner.cut_right(20.0), Icon::CHECK, 20.0, 1.0, color);
            }
            ui.text(inner, name, text::BODY_LARGE, color, Align::Start);
            if resp.clicked {
                st.act(Act::SetTag(t.files.clone(), name.clone(), !on));
            }
        }
    });
    if good && (entered || clicked) {
        st.act(Act::SetTag(t.files.clone(), t.new.trim().to_owned(), true));
        t.new.clear();
        ui.redraw();
    }
    // Enter with nothing typed is "Done".
    if hit.is_some() || entered && t.new.is_empty() && !good || ui.take_key(VK_ESCAPE) {
        ui.mem.focus = 0;
        ui.redraw();
    } else {
        st.tagging = Some(t);
    }
}

/// The dots of the tags of a file, from the right. Returns their width.
pub fn dots(ui: &mut Ui, st: &State, path: &Path, r: Rect) -> f32 {
    let colors = st.tags.of(path);
    for (i, color) in colors.iter().rev().take(5).enumerate() {
        let at = rect(r.right() - 10.0 - i as f32 * 13.0, r.y, 10.0, r.h).centered(10.0, 10.0);
        ui.fill(at, 5.0, monet_material::tag_color(*color, ui.s.dark));
    }
    if colors.is_empty() { 0.0 } else { colors.len().min(5) as f32 * 13.0 + 6.0 }
}
