//! The window "Properties": what a file, a folder or a drive is, and what can be changed about it.

use std::path::PathBuf;

use monet_material::{motion, shape, text};
use monet_platform::{
    fileops::{Marks, name_problem},
    places::{Drive, DriveKind},
    props::{Facts, Sum},
};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, id, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};

use super::{Act, State, ask, count, view};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Tab {
    #[default]
    General,
    Details,
    Security,
    Look,
    Windows,
}

pub struct Properties {
    pub files: Vec<PathBuf>,
    pub title: String,
    pub icon: Icon,
    pub kind: String,
    /// The file has a name of its own that can be another one.
    pub can_rename: bool,
    pub drive: Option<Drive>,
    pub facts: Option<Facts>,
    pub sum: Option<Sum>,
    tab: Tab,
    name: String,
    marks: Marks,
    deep: bool,
}

const LINE: f32 = 30.0;
const MARK: f32 = 46.0;

impl Properties {
    pub fn new(files: Vec<PathBuf>, title: String, icon: Icon, kind: String) -> Self {
        let name = title.clone();
        Self {
            files,
            title,
            icon,
            kind,
            can_rename: false,
            drive: None,
            facts: None,
            sum: None,
            tab: Tab::General,
            name,
            marks: Marks::default(),
            deep: false,
        }
    }

    /// Forgets what was changed, because it is done.
    pub fn applied(&mut self) {
        (self.marks, self.deep) = (Marks::default(), false);
    }

    fn new_name(&self) -> Option<String> {
        (self.can_rename && self.name != self.title && name_problem(&self.name).is_none()).then(|| self.name.clone())
    }

    fn is_changed(&self) -> bool {
        self.marks != Marks::default() || self.new_name().is_some()
    }

    /// "Read-only" as it is now. For folders that is what all files in them have.
    fn read_only(&self) -> Option<bool> {
        let facts = self.facts.as_ref()?;
        match &self.sum {
            _ if !facts.folders => facts.read_only,
            Some(sum) if sum.read_only == 0 => Some(false),
            Some(sum) if sum.read_only == sum.files => Some(true),
            _ => None,
        }
    }
}

pub fn draw(ui: &mut Ui, st: &mut State) {
    let Some(mut p) = st.facts.take() else { return };
    let s = ui.s;
    let mut area = ask::cover(ui, "properties", (580.0, 660.0));

    let mut head = area.cut_top(52.0);
    let badge = head.cut_left(48.0).centered(48.0, 48.0);
    ui.fill(badge, shape::L, s.primary_container);
    ui.icon(badge, p.icon, 26.0, 1.0, s.on_primary_container);
    head.cut_left(16.0);
    let field = id("properties-name");
    let mut problem = None;
    if p.can_rename {
        let r = head.cut_top(32.0);
        ui.fill(r, shape::S, s.surface_container_highest);
        problem = name_problem(&p.name);
        if ui.is_focused(field) || problem.is_some() {
            ui.stroke(r.inset(1.0), shape::S, 2.0, if problem.is_some() { s.error } else { s.primary });
        }
        ui.edit(field, r.inset_xy(12.0, 0.0), &mut p.name, "Name", text::TITLE_MEDIUM);
    } else {
        ui.text(head.cut_top(32.0), &p.title, text::TITLE_LARGE, s.on_surface, Align::Start);
    }
    let (words, color) = problem.map_or((&*p.kind, s.on_surface_variant), |problem| (problem, s.error));
    ui.text(head, words, text::BODY_MEDIUM, color, Align::Start);
    area.cut_top(16.0);

    let mut tabs = vec![(Tab::General, "General")];
    let single = p.files.len() == 1;
    if single && p.drive.is_none() && p.facts.as_ref().is_some_and(|f| !f.folders) {
        tabs.push((Tab::Details, "Details"));
    }
    if single {
        tabs.push((Tab::Security, "Security"));
    }
    if p.drive.is_none() {
        tabs.push((Tab::Look, "Customise"));
    }
    if single {
        tabs.push((Tab::Windows, "More"));
    }
    if tabs.len() > 1 {
        let labels: Vec<&str> = tabs.iter().map(|t| t.1).collect();
        let now = tabs.iter().position(|t| t.0 == p.tab).unwrap_or(0);
        if let Some(i) = ui.choice(id("properties-tabs"), area.cut_top(40.0), &labels, now) {
            p.tab = tabs[i].0;
        }
        area.cut_top(12.0);
    }

    let changed = p.is_changed() && problem.is_none();
    let mut foot = area.cut_bottom(40.0);
    area.cut_bottom(16.0);
    let ok = foot.cut_right(ui.button_width("OK", false));
    let mut done = ui.button(id("properties-ok"), ok, "OK", None, Emphasis::Filled).clicked;
    foot.cut_right(8.0);
    let mut apply = false;
    ui.with_alpha(if changed { 1.0 } else { 0.38 }, |ui| {
        let r = foot.cut_right(ui.button_width("Apply", false));
        apply = ui.button(id("properties-apply"), r, "Apply", None, Emphasis::Tonal).clicked && changed;
    });
    foot.cut_right(8.0);
    let cancel = foot.cut_right(ui.button_width("Cancel", false));
    let mut leave = ui.button(id("properties-cancel"), cancel, "Cancel", None, Emphasis::Plain).clicked;

    match p.tab {
        Tab::General if p.drive.is_some() => drive(ui, st, &p, area),
        Tab::General => general(ui, st, &mut p, area),
        Tab::Details => {
            let rows = p.facts.as_ref().map_or(&[][..], |f| &f.details);
            let rows: Vec<(&str, &str)> = rows.iter().map(|(a, b)| (&**a, &**b)).collect();
            table(ui, area, &rows, "Windows knows nothing more about this file");
        }
        Tab::Security => security(ui, &p, area),
        Tab::Look => look(ui, st, &p, area),
        Tab::Windows => pages(ui, st, &p, area),
    }

    leave |= ui.take_key(VK_ESCAPE);
    // A name that cannot be keeps it open, or nobody would see why nothing happened.
    done |= ui.take_key(VK_RETURN);
    done &= problem.is_none();
    if (done || apply) && changed {
        let name = p.new_name();
        done |= name.is_some();
        st.act(Act::Change(p.files.clone(), p.marks, p.deep, name));
    }
    if done || leave {
        ui.mem.focus = 0;
        ui.redraw();
    } else {
        st.facts = Some(p);
    }
}

fn line(ui: &mut Ui, c: &mut Rect, label: &str, value: &str) {
    let s = ui.s;
    let mut row = c.cut_top(LINE);
    ui.text(row.cut_left(132.0).inset_xy(4.0, 0.0), label, text::LABEL_LARGE, s.on_surface_variant, Align::Start);
    ui.text(row, value, text::BODY_MEDIUM, s.on_surface, Align::Start);
}

fn table(ui: &mut Ui, area: Rect, rows: &[(&str, &str)], none: &str) {
    if rows.is_empty() {
        ui.text(area.centered(area.w, 40.0), none, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Center);
    }
    ui.scroll(id("properties-table"), area, rows.len() as f32 * LINE, |ui, mut c| {
        for (label, value) in rows {
            line(ui, &mut c, label, value);
        }
    });
}

/// A switch that can also be in between: some have it and some have not. Returns what was chosen.
fn mark(ui: &mut Ui, c: &mut Rect, label: &str, about: &str, on: Option<bool>) -> Option<bool> {
    let s = ui.s;
    let r = c.cut_top(MARK);
    let shown = on.unwrap_or(false);
    let resp = ui.interact(id(("properties-mark", label)), r, Sense::CLICK, Info::toggle(Role::Switch, label, shown));
    ui.state_layer(&resp, r, shape::S, s.on_surface);
    let mut inner = r.inset_xy(4.0, 3.0);
    let control = inner.cut_right(60.0).centered(52.0, 32.0);
    ui.text(inner.cut_top(20.0), label, text::LABEL_LARGE, s.on_surface, Align::Start);
    ui.text(inner, if on.is_none() { "Some have it, some have not" } else { about }, text::BODY_SMALL, s.on_surface_variant, Align::Start);
    ui.switch_visual(&resp, control, shown);
    resp.clicked.then_some(!shown)
}

fn general(ui: &mut Ui, st: &mut State, p: &mut Properties, area: Rect) {
    let Some(facts) = p.facts.clone() else { return };
    let mut rows = vec![];
    if let Some(folder) = p.files[0].parent() {
        rows.push(("Location", folder.to_string_lossy().into_owned()));
    }
    let size = |bytes: u64| format!("{} ({} bytes)", view::size_text(bytes), grouped(bytes));
    match &p.sum {
        Some(sum) => {
            let least = if sum.unread > 0 { "At least " } else { "" };
            rows.push(("Size", format!("{least}{}", size(sum.size))));
            rows.push(("Size on disk", format!("{least}{}", size(sum.on_disk))));
            if facts.folders {
                rows.push(("Contains", format!("{}, {}", count(sum.files as usize, "file"), count(sum.folders as usize, "folder"))));
            }
        }
        None => rows.push(("Size", "Measuring…".into())),
    }
    for (label, time) in [("Created", facts.created), ("Changed", facts.modified), ("Opened", facts.opened)] {
        if time > 0 {
            rows.push((label, view::date_of(time)));
        }
    }
    let single_file = p.files.len() == 1 && !facts.folders;
    let marks = 3.0 + f32::from(u8::from(facts.folders)) + f32::from(u8::from(facts.blocked));
    let height = (rows.len() as f32 + f32::from(u8::from(single_file)) * 1.4) * LINE + 17.0 + marks * MARK;
    ui.scroll(id("properties-general"), area, height, |ui, mut c| {
        c.w -= 8.0;
        if single_file {
            let mut row = c.cut_top(LINE * 1.4);
            let w = ui.button_width("Change…", false);
            if ui.button(id("properties-with"), row.cut_right(w).centered(w, 32.0), "Change…", None, Emphasis::Tonal).clicked {
                st.act(Act::Verb("openas", p.files.clone()));
            }
            row.y += (row.h - LINE) / 2.0;
            line(ui, &mut row, "Opens with", facts.opens_with.as_deref().unwrap_or("No program yet"));
        }
        for (label, value) in &rows {
            line(ui, &mut c, label, value);
        }
        let gap = c.cut_top(17.0);
        ui.fill(gap.centered(gap.w, 1.0), 0.0, ui.s.outline_variant);
        // What is chosen goes back to "unchanged" when it is what the files have.
        let new = |now: Option<bool>, on: bool| (now != Some(on)).then_some(on);
        let now = p.read_only();
        let about = if facts.folders { "All files in it, not the folder itself" } else { "Programs refuse to change it" };
        if let Some(on) = mark(ui, &mut c, "Read-only", about, p.marks.read_only.or(now)) {
            p.marks.read_only = new(now, on);
        }
        if let Some(on) = mark(ui, &mut c, "Hidden", "Shown only with “Show hidden files”", p.marks.hidden.or(facts.hidden)) {
            p.marks.hidden = new(facts.hidden, on);
        }
        let about = "The search of Windows looks into what is written in it";
        if let Some(on) = mark(ui, &mut c, "Search the contents", about, p.marks.indexed.or(facts.indexed)) {
            p.marks.indexed = new(facts.indexed, on);
        }
        if facts.folders
            && let Some(on) = mark(ui, &mut c, "Also for everything in it", "“Hidden” and the search, for all below", Some(p.deep))
        {
            p.deep = on;
        }
        if facts.blocked {
            let mut row = c.cut_top(MARK);
            let w = ui.button_width("Unblock", false);
            if ui.button(id("properties-unblock"), row.cut_right(w).centered(w, 32.0), "Unblock", None, Emphasis::Tonal).clicked {
                st.act(Act::Unblock(p.files[0].clone()));
            }
            ui.icon(row.cut_left(28.0), Icon::SHIELD, 20.0, 1.0, ui.s.error);
            row.cut_left(8.0);
            let about = "Came from another computer. Unblock it only if you trust where it is from";
            ui.paragraph(row.inset_xy(0.0, 5.0), about, text::BODY_SMALL, ui.s.on_surface_variant, Align::Start, 2);
        }
    });
}

/// 1234567 as 1,234,567.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

fn drive(ui: &mut Ui, st: &mut State, p: &Properties, area: Rect) {
    let s = ui.s;
    let Some(d) = &p.drive else { return };
    let mut c = area;
    let Some((free, total)) = d.space else {
        ui.text(area.centered(area.w, 40.0), "This drive is not ready", text::BODY_MEDIUM, s.on_surface_variant, Align::Center);
        return;
    };
    let used = total.saturating_sub(free);
    let part = used as f32 / total as f32;
    let color = if part > 0.9 { s.error } else { s.primary };
    let mut top = c.cut_top(52.0);
    ui.text(top.cut_top(36.0), &format!("{} free", view::size_text(free)), text::HEADLINE_SMALL, s.on_surface, Align::Start);
    let t = ui.spring_from(id("properties-used"), 0, 0.0, part, motion::DEFAULT_SPATIAL).clamp(0.0, 1.0);
    let bar = c.cut_top(16.0);
    ui.fill(bar, 8.0, s.secondary_container);
    ui.fill(rect(bar.x, bar.y, (bar.w * t).max(16.0), bar.h), 8.0, color);
    c.cut_top(16.0);
    let size = |bytes: u64| format!("{} ({} bytes)", view::size_text(bytes), grouped(bytes));
    line(ui, &mut c, "Used", &format!("{}, {:.0}%", size(used), part * 100.0));
    line(ui, &mut c, "Free", &size(free));
    line(ui, &mut c, "Capacity", &size(total));
    if let Some(about) = p.facts.as_ref().and_then(|f| f.drive.as_ref()) {
        line(ui, &mut c, "File system", &about.system);
        line(ui, &mut c, "Cluster", &format!("{} bytes", grouped(u64::from(about.cluster))));
        line(ui, &mut c, "Serial number", &format!("{:04X}-{:04X}", about.serial >> 16, about.serial & 0xFFFF));
    }
    c.cut_top(16.0);
    let mut row = c.cut_top(40.0);
    let w = ui.button_width("What takes the room", true);
    let open = row.cut_left(w);
    if ui.button(id("properties-usage"), open, "What takes the room", Some(Icon::GRID_VIEW), Emphasis::Tonal).clicked {
        st.act(Act::CloseProperties);
        st.act(Act::Usage(d.path.clone()));
    }
    row.cut_left(8.0);
    if d.kind == DriveKind::Fixed {
        let w = ui.button_width("Clean up…", true);
        if ui.button(id("properties-clean"), row.cut_left(w), "Clean up…", Some(Icon::CLEANING_SERVICES), Emphasis::Tonal).clicked {
            st.act(Act::CleanUp(d.path.clone()));
        }
    }
}

fn security(ui: &mut Ui, p: &Properties, area: Rect) {
    let s = ui.s;
    let Some(facts) = &p.facts else { return };
    let mut c = area;
    let owner = if facts.owner.is_empty() { "Not known" } else { &facts.owner };
    line(ui, &mut c, "Owner", owner);
    c.cut_top(8.0);
    if facts.access.is_empty() {
        let words = "Windows does not say who may use this";
        ui.text(c.centered(c.w, 40.0), words, text::BODY_MEDIUM, s.on_surface_variant, Align::Center);
        return;
    }
    const ROW: f32 = 60.0;
    ui.scroll(id("properties-access"), c, facts.access.len() as f32 * ROW, |ui, mut c| {
        c.w -= 8.0;
        let count = facts.access.len();
        for (i, a) in facts.access.iter().enumerate() {
            let r = c.cut_top(ROW);
            let r = rect(r.x, r.y, r.w, ROW - 2.0);
            ui.fill(r, Ui::group_shape(i, count), s.surface_container_highest);
            let from = if a.inherited { "From the folder above" } else { "Only here" };
            let words = format!("{}{}  ·  {from}", if a.denied { "Not allowed: " } else { "" }, a.rights);
            let icon = if a.denied { Icon::BLOCK } else { Icon::PERSON };
            ui.row_content(r, Some(icon), &a.who, Some(&words), s.on_surface, if a.denied { s.error } else { s.on_surface_variant });
        }
    });
}

/// The colour of a folder and the tags of all, which only Files has. They count at once.
fn look(ui: &mut Ui, st: &mut State, p: &Properties, area: Rect) {
    let s = ui.s;
    let mut c = area;
    if let ([one], Some(true)) = (&p.files[..], p.facts.as_ref().map(|f| f.folders)) {
        ui.text(c.cut_top(32.0), "Colour", text::TITLE_SMALL, s.primary, Align::Start);
        let mut row = c.cut_top(52.0);
        let now = st.prefs.colors.get(one).copied();
        for color in std::iter::once(None).chain((0..view::COLORS.len()).map(Some)) {
            let r = row.cut_left(50.0).centered(44.0, 44.0);
            let name = color.map_or("As the theme", |i| view::COLORS[i]);
            let resp = ui.interact(id(("properties-color", color)), r, Sense::CLICK, Info::toggle(Role::RadioButton, name, now == color));
            if now == color {
                ui.fill(r, shape::M, s.secondary_container);
            }
            ui.state_layer(&resp, r, shape::M, s.on_surface);
            ui.icon(r, Icon::FOLDER, 30.0, 1.0, color.map_or(s.primary, |i| monet_material::tag_color(i, s.dark)));
            ui.hint(&resp, name);
            if resp.clicked {
                st.act(Act::Color(one.clone(), color));
            }
        }
        c.cut_top(12.0);
    }
    ui.text(c.cut_top(32.0), "Tags", text::TITLE_SMALL, s.primary, Align::Start);
    let mut row = c.cut_top(36.0);
    let names: Vec<String> = st.tags.names().map(str::to_owned).collect();
    for name in &names {
        let on = p.files.iter().all(|f| st.tags.has(f, name));
        let w = (ui.gfx.measure(name, text::LABEL_LARGE) + 44.0).min(c.w);
        if w > row.w {
            c.cut_top(8.0);
            row = c.cut_top(36.0);
        }
        let r = row.cut_left(w);
        row.cut_left(8.0);
        let resp = ui.interact(id(("properties-tag", name)), r, Sense::CLICK, Info::toggle(Role::CheckBox, name, on));
        ui.fill(r, shape::S, if on { s.secondary_container } else { s.surface_container_highest });
        let color = if on { s.on_secondary_container } else { s.on_surface };
        ui.state_layer(&resp, r, shape::S, color);
        let mut inner = r.inset_xy(12.0, 0.0);
        ui.fill(inner.cut_left(12.0).centered(12.0, 12.0), 6.0, monet_material::tag_color(st.tags.color(name), s.dark));
        inner.cut_left(8.0);
        ui.text(inner, name, text::LABEL_LARGE, color, Align::Start);
        if resp.clicked {
            st.act(Act::SetTag(p.files.clone(), name.clone(), !on));
        }
    }
    c.cut_top(12.0);
    let r = c.cut_top(40.0).cut_left(ui.button_width("New tag…", true));
    if ui.button(id("properties-new-tag"), r, "New tag…", Some(Icon::ADD), Emphasis::Tonal).clicked {
        st.act(Act::CloseProperties);
        st.act(Act::TagThese(p.files.clone()));
    }
}

/// What only Windows can do, each at its page there.
fn pages(ui: &mut Ui, st: &mut State, p: &Properties, area: Rect) {
    type Page = (Icon, &'static str, &'static str, &'static str);
    const SHARING: Page = (Icon::GROUP, "Sharing", "Lets other computers in the network use it", "Sharing");
    const SECURITY: Page = (Icon::SHIELD, "Change who may use it", "Owner, rights and what is inherited", "Security");
    const VERSIONS: Page = (Icon::HISTORY, "Previous versions", "From File History and restore points", "Previous Versions");
    let folder = p.facts.as_ref().is_some_and(|f| f.folders);
    let rows: Vec<Page> = if p.drive.is_some() {
        vec![
            (Icon::CLEANING_SERVICES, "Tools", "Look for errors, optimise", "Tools"),
            (Icon::HARD_DRIVE, "Hardware", "The device, its driver and its state", "Hardware"),
            SHARING,
            SECURITY,
            VERSIONS,
        ]
    } else if folder {
        let known = st.places.iter().any(|k| p.files[0] == k.path);
        let mut rows = vec![SHARING, SECURITY, VERSIONS, (Icon::IMAGE, "Icon and picture", "As File Explorer shows it", "Customise")];
        if known {
            rows.insert(0, (Icon::LOCATION_ON, "Location", "Where Windows keeps this folder", "Location"));
        }
        rows
    } else {
        vec![SECURITY, VERSIONS]
    };
    const ROW: f32 = 64.0;
    let mut c = area;
    ui.scroll(id("properties-pages"), c.cut_top(area.h), (rows.len() + 1) as f32 * ROW, |ui, mut c| {
        c.w -= 8.0;
        let count = rows.len() + 1;
        let all = (Icon::OPEN_IN_NEW, "Everything", "The window of Windows, with the pages of other programs", "");
        for (i, (icon, label, about, page)) in rows.into_iter().chain([all]).enumerate() {
            let r = c.cut_top(ROW);
            let r = rect(r.x, r.y, r.w, ROW - 2.0);
            let resp = ui.interact(id(("properties-page", label)), r, Sense::CLICK, Info::button(label));
            ui.fill(r, Ui::group_shape(i, count), ui.s.surface_container_highest);
            ui.state_layer(&resp, r, Ui::group_shape(i, count), ui.s.on_surface);
            ui.row_content(r, Some(icon), label, Some(about), ui.s.on_surface, ui.s.on_surface_variant);
            if resp.clicked {
                st.act(Act::WindowsPage(p.files[0].clone(), page));
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_changes() {
        assert_eq!([0, 999, 1000, 1_234_567].map(grouped), ["0", "999", "1,000", "1,234,567"]);
        let mut p = Properties::new(vec!["C:\\a.txt".into()], "a.txt".into(), Icon::DESCRIPTION, "Text".into());
        p.can_rename = true;
        assert!(!p.is_changed());
        p.name = "b?.txt".into();
        assert!(!p.is_changed());
        p.name = "b.txt".into();
        assert_eq!(p.new_name().as_deref(), Some("b.txt"));
        let sum = |files, read_only| Some(Sum { files, read_only, ..Default::default() });
        p.facts = Some(Facts { folders: true, ..Default::default() });
        for (sum, shown) in [(None, None), (sum(3, 0), Some(false)), (sum(3, 3), Some(true)), (sum(3, 1), None)] {
            p.sum = sum;
            assert_eq!(p.read_only(), shown);
        }
    }
}
