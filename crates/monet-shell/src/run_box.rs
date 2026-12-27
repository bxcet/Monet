//! The box for a command, in place of Win + R.

use std::{
    sync::mpsc::{Receiver, Sender, channel},
    time::Duration,
};

use monet_material::{motion, shape, text};
use monet_platform::{
    icons::IconSource,
    run::{self, What},
};
use monet_search::calculate;
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, id, rect};
use serde::{Deserialize, Serialize};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::{
    config,
    cx::{Action, Cx},
};

const FILE: &str = "run.toml";
const KEPT: usize = 50;
const PAD: f32 = 20.0;
const ROW: f32 = 44.0;
const FIELD: &str = "run-field";

#[derive(Default, Serialize, Deserialize)]
struct History {
    #[serde(default)]
    commands: Vec<String>,
}

impl History {
    fn load() -> Self {
        let file = monet_recovery::state_dir().join(FILE);
        std::fs::read_to_string(file).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    fn add(&mut self, command: &str) {
        self.commands.retain(|c| !c.eq_ignore_ascii_case(command));
        self.commands.insert(0, command.to_owned());
        self.commands.truncate(KEPT);
    }

    fn save(&self) {
        if let Err(error) = toml::to_string(self).map_err(std::io::Error::other).and_then(|t| config::write_atomic(FILE, &t)) {
            monet_recovery::log(&format!("{FILE}: {error}"));
        }
    }
}

pub fn remember(command: &str) {
    let mut history = History::load();
    history.add(command.trim());
    history.save();
}

pub fn forget() {
    History::default().save();
}

type Answer = (String, What, Vec<String>);

/// Looks at the disk away from the thread of the window.
struct Worker {
    ask: Sender<String>,
    answers: Receiver<Answer>,
}

impl Worker {
    fn start() -> Self {
        let (ask, questions) = channel::<String>();
        let (send, answers) = channel();
        std::thread::spawn(move || {
            let before = History::load().commands;
            // The commands of before are there at once, the programs of this computer a moment later.
            let mut names = run::Names::default();
            let mut read = false;
            while let Ok(mut text) = questions.recv() {
                while let Ok(newer) = questions.try_recv() {
                    text = newer;
                }
                if !read && !text.trim().is_empty() {
                    (names, read) = (run::Names::read(), true);
                }
                let (what, more) = run::look(&text, &names, &before);
                if send.send((text, what, more)).is_err() {
                    return;
                }
            }
        });
        Self { ask, answers }
    }
}

#[derive(Default)]
pub struct RunState {
    text: String,
    worker: Option<Worker>,
    asked: Option<String>,
    answer: Answer,
    selected: Option<usize>,
    admin: bool,
    keep: Option<bool>,
}

fn result(text: &str) -> Option<String> {
    calculate(text.trim().trim_start_matches('='))
}

pub fn panel_size(st: &RunState) -> (f32, f32) {
    let rows = st.answer.2.len() as f32 * (ROW + 2.0);
    (500.0, 2.0 * PAD + 40.0 + 56.0 + 52.0 + if rows > 0.0 { rows + 12.0 } else { 0.0 } + 52.0)
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, st: &mut RunState, r: Rect) {
    let s = ui.s;
    if ui.mem.focus == 0 {
        ui.mem.focus = id(FIELD);
    }
    let keep = st.keep.get_or_insert(cx.config.run.keep_open);
    let mut area = r.inset(PAD);
    let mut head = area.cut_top(40.0);
    head.h -= 8.0;
    ui.text(head, "Run", text::TITLE_LARGE, s.on_surface, Align::Start);

    // Keys that belong to the list come before the field sees them.
    let count = st.answer.2.len();
    for (key, step) in [(VK_DOWN, 1), (VK_UP, count.max(1) - 1)] {
        if count > 0 && ui.take_key(key) {
            let next = st.selected.map_or(if key == VK_DOWN { 0 } else { count - 1 }, |i| (i + step) % count);
            st.selected = Some(next);
            st.text = st.answer.2[next].clone();
            ui.select_text(id(FIELD), st.text.len(), st.text.len());
            ui.redraw();
        }
    }
    // Tab takes the first proposal, as in a console.
    let tab = ui.mem.keys.iter().any(|k| k.code == VK_RETURN && k.ctrl && k.shift);
    let field = area.cut_top(56.0);
    ui.fill(field, shape::L_INCREASED, s.surface_container_highest);
    let mut inner = field.inset_xy(18.0, 0.0);
    ui.icon(inner.cut_left(24.0), Icon::TERMINAL, 24.0, 0.0, s.on_surface_variant);
    inner.cut_left(12.0);
    if !st.text.is_empty() {
        let clear = inner.cut_right(28.0).centered(32.0, 32.0);
        if ui.icon_button(id("run-clear"), clear, Icon::CLOSE, "Clear", Emphasis::Plain, None).clicked {
            st.text.clear();
            st.selected = None;
        }
    }
    if ui.edit(id(FIELD), inner, &mut st.text, "Program, folder, document or web address", text::BODY_LARGE) {
        st.selected = None;
    }

    // While the list is walked through it stays as it is.
    let worker = st.worker.get_or_insert_with(Worker::start);
    if st.selected.is_none() && st.asked.as_ref() != Some(&st.text) {
        let _ = worker.ask.send(st.text.clone());
        st.asked = Some(st.text.clone());
    }
    while let Ok(answer) = worker.answers.try_recv() {
        if st.selected.is_none() {
            st.answer = answer;
            ui.redraw();
        }
    }
    if st.asked.as_ref() != Some(&st.answer.0) && st.selected.is_none() {
        ui.wake_after(Duration::from_millis(30));
    }

    // What will happen
    let line = area.cut_top(52.0).inset_xy(4.0, 6.0);
    let number = result(&st.text);
    let of = |p: &std::path::Path| p.display().to_string();
    let known = st.asked.as_ref() == Some(&st.answer.0) && st.selected.is_none();
    let (icon, words) = match &st.answer.1 {
        _ if number.is_some() => (Err(Icon::CALCULATE), format!("= {}   Enter copies it", number.as_deref().unwrap_or_default())),
        _ if st.text.trim().is_empty() => (Err(Icon::INFO), "Ctrl + Shift + Enter runs it as administrator".to_owned()),
        _ if !known => (Err(Icon::ARROW_FORWARD), st.text.clone()),
        What::Program(p) => (Ok(IconSource::Path(p.clone())), of(p)),
        What::File(p) => (Ok(IconSource::Path(p.clone())), of(p)),
        What::Folder(p) => (Err(Icon::FOLDER), of(p)),
        What::Address => (Err(Icon::PUBLIC), "Opens with the app for this address".to_owned()),
        What::Nothing | What::Unknown => (Err(Icon::HELP), "Not found on this computer. Windows may still know it".to_owned()),
    };
    let mut l = line;
    let at = l.cut_left(24.0).centered(24.0, 24.0);
    match icon {
        Ok(source) => cx.draw_icon(ui, &source, at),
        Err(icon) => ui.icon(at, icon, 20.0, 1.0, s.on_surface_variant),
    }
    l.cut_left(12.0);
    ui.text(l, &words, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);

    let mut go = false;
    if count > 0 {
        let more = st.answer.2.clone();
        for (i, words) in more.iter().enumerate() {
            let row = area.cut_top(ROW + 2.0);
            let row = rect(row.x, row.y, row.w, ROW);
            let resp = ui.interact(id(("run-row", words)), row, Sense::CLICK, Info::button(words));
            let on = ui.spring(resp.id, 0, f32::from(u8::from(st.selected == Some(i))), motion::DEFAULT_EFFECTS);
            let corners = Ui::group_shape(i, count);
            ui.fill(row, corners, s.surface_container_highest.alpha(0.55).lerp(s.secondary_container, on));
            ui.state_layer(&resp, row, corners, s.on_surface);
            ui.text(row.inset_xy(16.0, 0.0), words, text::BODY_LARGE, s.on_surface.lerp(s.on_secondary_container, on), Align::Start);
            if resp.clicked {
                st.text = words.clone();
                // A folder goes on in the field, anything else is meant to start.
                go = !words.ends_with('\\');
                st.selected = None;
                ui.select_text(id(FIELD), st.text.len(), st.text.len());
                ui.redraw();
            }
        }
        area.cut_top(12.0);
    }

    let mut foot = area.cut_top(52.0);
    foot.cut_top(12.0);
    let chip = |ui: &mut Ui, foot: &mut Rect, icon: Icon, label: &str, on: &mut bool| {
        let r = foot.cut_left(ui.button_width(label, true));
        foot.cut_left(8.0);
        let resp = ui.interact(id(label), r, Sense::CLICK, Info::toggle(Role::CheckBox, label, *on));
        let t = ui.spring(resp.id, 0, f32::from(u8::from(*on)), motion::DEFAULT_EFFECTS);
        let radius = ui.press_morph(&resp, shape::M, shape::S);
        ui.fill(r, radius, s.surface_container_highest.lerp(s.secondary_container, t));
        ui.state_layer(&resp, r, radius, s.on_surface);
        let color = s.on_surface_variant.lerp(s.on_secondary_container, t);
        let mut inner = r.inset_xy(14.0, 0.0);
        ui.icon(inner.cut_left(20.0), if *on { Icon::CHECK } else { icon }, 20.0, 1.0, color);
        inner.cut_left(8.0);
        ui.text(inner, label, text::LABEL_LARGE, color, Align::Start);
        if resp.clicked {
            *on = !*on;
            ui.redraw();
        }
    };
    chip(ui, &mut foot, Icon::ADMIN_PANEL_SETTINGS, "Administrator", &mut st.admin);
    chip(ui, &mut foot, Icon::TERMINAL, "Keep console open", keep);
    let w = ui.button_width("Run", true);
    go |= ui.button(id("run-go"), foot.cut_right(w), "Run", Some(Icon::PLAY_ARROW), Emphasis::Filled).clicked;
    go |= ui.take_key(VK_RETURN);
    let command = st.text.trim();
    if go && !command.is_empty() {
        match number {
            Some(number) => cx.act(Action::Copy(number)),
            None => cx.act(Action::Run(command.to_owned(), st.admin || tab, *keep)),
        }
        cx.act(Action::ClosePanel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_kept_once_and_the_newest_first() {
        let mut h = History::default();
        for c in ["a", "b", "A"] {
            h.add(c);
        }
        assert_eq!(h.commands, ["A", "b"]);
        (0..99).for_each(|i| h.add(&i.to_string()));
        assert_eq!(h.commands.len(), KEPT);
    }
}
