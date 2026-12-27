//! New names for many files at once. Shows each one before anything happens.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use monet_material::{shape, text};
use monet_platform::fileops::{name_problem, stem_len};
use monet_ui::{Align, Emphasis, Icon, Info, Role, Sense, Ui, id, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN};

use super::{Act, State, count};

pub struct Batch {
    /// Path, name, and whether it is a folder.
    files: Vec<(PathBuf, String, bool)>,
    find: String,
    replace: String,
    /// `{name}` stands for the old name, `{n}` for a number.
    pattern: String,
    begins: bool,
}

impl Batch {
    pub fn new(files: Vec<(PathBuf, String, bool)>) -> Self {
        Self { files, find: String::new(), replace: String::new(), pattern: "{name}".into(), begins: true }
    }

    fn names(&self) -> Vec<String> {
        let digits = self.files.len().to_string().len();
        let one = |(i, (_, old, is_folder)): (usize, &(PathBuf, String, bool))| {
            let (stem, ending) = old.split_at(stem_len(old.as_ref(), *is_folder));
            let stem = if self.find.is_empty() { stem.to_owned() } else { stem.replace(&self.find, &self.replace) };
            // The number first, because a name could have `{n}` in it.
            let parts: Vec<String> = self.pattern.split("{name}").map(|p| p.replace("{n}", &format!("{:0digits$}", i + 1))).collect();
            parts.join(&stem) + ending
        };
        self.files.iter().enumerate().map(one).collect()
    }

    /// What is wrong with each new name.
    fn problems(&self, names: &[String]) -> Vec<Option<&'static str>> {
        let mut seen = HashSet::new();
        let each = self.files.iter().zip(names).map(|((path, ..), name)| {
            let is_new = seen.insert((path.parent().map(Path::to_owned), name.to_lowercase()));
            name_problem(name).or((!is_new).then_some("Two would have this name"))
        });
        each.collect()
    }

    /// Those that change. What lies deeper comes first, or its folder would have another name by then.
    fn changes(&self, names: Vec<String>) -> Vec<(PathBuf, String)> {
        let all = self.files.iter().zip(names).filter(|((_, old, _), new)| old != new);
        let mut all: Vec<_> = all.map(|((path, ..), new)| (path.clone(), new)).collect();
        all.sort_by_key(|(path, _)| std::cmp::Reverse(path.components().count()));
        all
    }
}

pub fn draw(ui: &mut Ui, st: &mut State) {
    let Some(mut batch) = st.batch.take() else { return };
    let s = ui.s;
    let shade = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    ui.interact(id("batch-shade"), ui.bounds, Sense::CLICK, shade);
    ui.fill(ui.bounds, 0.0, s.scrim.alpha(0.4));
    let r = ui.bounds.centered((ui.bounds.w - 32.0).min(680.0), (ui.bounds.h - 32.0).min(620.0));
    ui.shadow(r, shape::XL, 1.0);
    ui.fill(r, shape::XL, s.surface_container_high);
    let mut area = r.inset(24.0);
    ui.text(area.cut_top(36.0), &format!("Rename {}", count(batch.files.len(), "item")), text::TITLE_LARGE, s.on_surface, Align::Start);
    area.cut_top(8.0);
    let fields = [
        ("Find", "Text in the old name", &mut batch.find),
        ("Replace with", "Nothing", &mut batch.replace),
        ("New name", "{name}", &mut batch.pattern),
    ];
    for (i, (label, hint, value)) in fields.into_iter().enumerate() {
        let mut row = area.cut_top(48.0).centered(area.w, 40.0);
        ui.text(row.cut_left(112.0), label, text::LABEL_LARGE, s.on_surface_variant, Align::Start);
        let field = id(("batch-field", i));
        if i == 0 && std::mem::take(&mut batch.begins) {
            ui.mem.focus = field;
            ui.redraw();
        }
        ui.fill(row, shape::S, s.surface_container_highest);
        if ui.is_focused(field) {
            ui.stroke(row.inset(1.0), shape::S, 2.0, s.primary);
        }
        if ui.edit(field, row.inset_xy(12.0, 0.0), value, hint, text::BODY_LARGE) {
            ui.redraw();
        }
    }
    let help = "{name} is the old name, {n} a number. The ending of a file stays.";
    ui.text(area.cut_top(28.0), help, text::BODY_SMALL, s.on_surface_variant, Align::Start);
    area.cut_top(8.0);

    let names = batch.names();
    let problems = batch.problems(&names);
    let mut foot = area.cut_bottom(40.0);
    area.cut_bottom(16.0);
    ui.fill(area, shape::M, s.surface_container);
    const LINE: f32 = 28.0;
    let list = area.inset_xy(16.0, 8.0);
    ui.scroll(id("batch-list"), list, names.len() as f32 * LINE, |ui, c| {
        // Only the rows that can be seen.
        let first = ((list.y - c.y) / LINE).floor().max(0.0) as usize;
        let rows = (list.h / LINE).ceil() as usize + 1;
        for (i, new) in names.iter().enumerate().skip(first).take(rows) {
            let mut line = rect(c.x, c.y + i as f32 * LINE, list.w, LINE);
            let old = &batch.files[i].1;
            ui.text(line.cut_left(line.w / 2.0 - 16.0), old, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
            ui.icon(line.cut_left(32.0), Icon::ARROW_FORWARD, 16.0, 0.0, s.on_surface_variant);
            let color = match problems[i] {
                Some(_) => s.error,
                None if old == new => s.on_surface_variant,
                None => s.on_surface,
            };
            ui.text(line, if new.is_empty() { "–" } else { new }, text::BODY_MEDIUM, color, Align::Start);
        }
    });

    let changes = batch.changes(names);
    let problem = problems.into_iter().flatten().next();
    let ready = problem.is_none() && !changes.is_empty();
    let w = ui.button_width("Rename", false);
    let mut go = false;
    ui.with_alpha(if ready { 1.0 } else { 0.38 }, |ui| {
        go = ui.button(id("batch-go"), foot.cut_right(w), "Rename", None, Emphasis::Filled).clicked;
    });
    foot.cut_right(8.0);
    let w = ui.button_width("Cancel", false);
    let cancel = ui.button(id("batch-cancel"), foot.cut_right(w), "Cancel", None, Emphasis::Plain).clicked | ui.take_key(VK_ESCAPE);
    if let Some(problem) = problem {
        ui.text(foot, problem, text::BODY_MEDIUM, s.error, Align::Start);
    }
    go |= ui.take_key(VK_RETURN);
    if cancel || go && ready {
        ui.mem.focus = 0;
        ui.redraw();
        if !cancel {
            st.act(Act::RenameAll(changes));
        }
    } else {
        st.batch = Some(batch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(names: &[&str], find: &str, replace: &str, pattern: &str) -> Batch {
        let files =
            names.iter().map(|n| (Path::new(r"C:\x").join(n), Path::new(n).file_name().unwrap().to_string_lossy().into_owned(), false));
        Batch { find: find.into(), replace: replace.into(), pattern: pattern.into(), ..Batch::new(files.collect()) }
    }

    #[test]
    fn new_names() {
        assert_eq!(batch(&["IMG_1.jpg", "IMG_2.JPG"], "IMG_", "Lake ", "{name}").names(), ["Lake 1.jpg", "Lake 2.JPG"]);
        assert_eq!(batch(&["a{n}.txt", "b"], "", "", "{n} {name}").names(), ["1 a{n}.txt", "2 b"]);
        let ten: Vec<&str> = vec!["x.txt"; 10];
        assert_eq!(batch(&ten, "", "", "trip {n}").names()[8..], ["trip 09.txt", "trip 10.txt"]);
    }

    #[test]
    fn names_that_clash_are_told_and_the_deepest_goes_first() {
        let b = batch(&["a.txt", "A.txt", "b.txt"], "b", "", "{name}");
        let problems = b.problems(&b.names());
        assert!(problems[0].is_none() && problems[1].is_some());
        assert!(batch(&["a.txt", r"sub\a.txt"], "", "", "{name}").problems(&["n".into(), "n".into()]).iter().all(Option::is_none));
        let b = batch(&["a", r"a\a", "c"], "a", "z", "{name}");
        assert_eq!(b.changes(b.names()), [(r"C:\x\a\a".into(), "z".to_owned()), (r"C:\x\a".into(), "z".to_owned())]);
    }
}
