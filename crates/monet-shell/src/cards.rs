//! Widgets on the desktop: their sizes, where they fit, and how each one looks. Their windows are in `app/widgets.rs`.

use std::{f32::consts::TAU, time::Duration};

use monet_material::{Color, Scheme, TextStyle, motion, shape, text};
use monet_media::now_playing::{Command, Status};
use monet_ui::{Align, Emphasis, Icon, Info, Point, Rect, Role, Sense, Ui, id, point, rect};
use windows::Win32::{Foundation::SYSTEMTIME, UI::Input::KeyboardAndMouse::VK_RETURN};

use crate::{
    config::{Card, CardKind, Clock, Task},
    cx::{Action, Cx, Panel},
    panels::{self, CalendarState},
    prayer, time, timers, usage, weather,
};

/// Edge of a cell of the grid, and from one cell to the next, in dp.
const CELL: f32 = 84.0;
const PITCH: f32 = 96.0;
/// Room between the edge of the display and the first cell.
pub const EDGE: f32 = 16.0;
pub const RADIUS: f32 = 28.0;
const PAD: f32 = 16.0;
const MOST_TASKS: usize = 50;
/// Samples in the graph of the processor and the memory, one every two seconds.
pub const HISTORY: usize = 90;

pub const KINDS: [CardKind; 11] = [
    CardKind::Clock,
    CardKind::Dial,
    CardKind::Date,
    CardKind::Weather,
    CardKind::Media,
    CardKind::Calendar,
    CardKind::System,
    CardKind::Timer,
    CardKind::Tasks,
    CardKind::Prayer,
    CardKind::Usage,
];

pub fn describe(kind: CardKind) -> (Icon, &'static str) {
    match kind {
        CardKind::Clock => (Icon::SCHEDULE, "Clock"),
        CardKind::Dial => (Icon::SCHEDULE, "Clock with hands"),
        CardKind::Date => (Icon::TODAY, "Date"),
        CardKind::Calendar => (Icon::CALENDAR_MONTH, "Calendar"),
        CardKind::Weather => (Icon::PARTLY_CLOUDY_DAY, "Weather"),
        CardKind::Media => (Icon::MUSIC_NOTE, "Now Playing"),
        CardKind::System => (Icon::MONITORING, "Processor and memory"),
        CardKind::Timer => (Icon::TIMER, "Timers"),
        CardKind::Prayer => (Icon::MOSQUE, "Prayer times"),
        CardKind::Usage => (Icon::SPEED, "Claude and Codex usage"),
        CardKind::Tasks => (Icon::TASK_ALT, "Tasks"),
    }
}

/// The smallest, the largest and the usual size in cells.
pub fn sizes(kind: CardKind) -> [(u8, u8); 3] {
    match kind {
        CardKind::Clock => [(2, 1), (8, 4), (4, 2)],
        CardKind::Dial => [(2, 2), (5, 5), (2, 2)],
        CardKind::Date => [(1, 1), (4, 2), (2, 2)],
        CardKind::Calendar => [(3, 4), (6, 6), (4, 4)],
        CardKind::Weather => [(2, 1), (6, 5), (4, 2)],
        CardKind::Media => [(3, 1), (6, 3), (4, 2)],
        CardKind::System => [(2, 1), (6, 3), (4, 2)],
        CardKind::Timer => [(3, 1), (5, 5), (4, 2)],
        CardKind::Prayer => [(2, 1), (4, 5), (3, 2)],
        CardKind::Usage => [(3, 1), (6, 5), (4, 3)],
        CardKind::Tasks => [(2, 2), (6, 8), (3, 4)],
    }
}

pub fn clamp(kind: CardKind, (w, h): (u8, u8)) -> (u8, u8) {
    let [low, high, _] = sizes(kind);
    let (w, h) = (w.clamp(low.0, high.0), h.clamp(low.1, high.1));
    // A round one has one size.
    if kind == CardKind::Dial { (w.min(h), w.min(h)) } else { (w, h) }
}

/// Size in dp.
pub fn extent((w, h): (u8, u8)) -> (f32, f32) {
    (f32::from(w) * PITCH - (PITCH - CELL), f32::from(h) * PITCH - (PITCH - CELL))
}

/// The number of cells that comes closest to a size in dp.
pub fn cells(w: f32, h: f32) -> (u8, u8) {
    let count = |v: f32| ((v + PITCH - CELL) / PITCH).round().clamp(1.0, 20.0) as u8;
    (count(w), count(h))
}

/// The free place of the grid that is nearest to `at`. `others` are the areas that are taken, and `room` is the size of the display.
pub fn find_place(others: &[Rect], (w, h): (f32, f32), at: Point, room: (f32, f32)) -> Point {
    let steps = |room: f32, size: f32| ((room - 2.0 * EDGE - size) / PITCH).floor().max(0.0) as usize;
    let mut best: Option<(f32, Point)> = None;
    for row in 0..=steps(room.1, h) {
        for column in 0..=steps(room.0, w) {
            let p = point(EDGE + column as f32 * PITCH, EDGE + row as f32 * PITCH);
            let r = rect(p.x, p.y, w, h);
            let free = others.iter().all(|o| r.x >= o.right() || r.right() <= o.x || r.y >= o.bottom() || r.bottom() <= o.y);
            let far = (p.x - at.x).hypot(p.y - at.y);
            if free && best.is_none_or(|b| far < b.0) {
                best = Some((far, p));
            }
        }
    }
    // Everything is taken, so it lies above something.
    best.map_or_else(|| point(at.x.min(room.0 - w).max(0.0), at.y.min(room.1 - h).max(0.0)), |b| b.1)
}

/// What a card remembers while it is shown.
#[derive(Default)]
pub struct CardState {
    calendar: CalendarState,
    /// A task that is being typed.
    typed: String,
}

/// What the mouse does to a card while the widgets are arranged. Places are in dp of its window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Handle {
    Move(Point),
    Resize(Point),
    LetGo,
    Remove,
}

fn colors(s: &Scheme, kind: CardKind) -> (Color, Color) {
    match kind {
        CardKind::Clock | CardKind::Dial => (s.primary_container, s.on_primary_container),
        CardKind::Date => (s.tertiary_container, s.on_tertiary_container),
        CardKind::Weather => (s.secondary_container, s.on_secondary_container),
        _ => (s.surface_container, s.on_surface),
    }
}

/// Draws a card with everything in it.
pub fn draw(ui: &mut Ui, cx: &mut Cx, card: &mut Card, st: &mut CardState, r: Rect) {
    let s = ui.s;
    let (back, ink) = colors(s, card.kind);
    let back = back.alpha(cx.config.desktop.opacity);
    match card.kind {
        CardKind::Dial => return dial(ui, cx, r, back),
        CardKind::Media => {
            let scheme = cx.art.as_ref().and_then(|a| a.scheme.clone()).filter(|_| cx.track.is_some());
            let back = scheme.as_ref().map_or(back, |s| s.surface_container.alpha(cx.config.desktop.opacity));
            ui.fill(r, RADIUS, back);
            return media(ui, cx, scheme.as_ref().unwrap_or(s), r);
        }
        _ => ui.fill(r, RADIUS, back),
    }
    match card.kind {
        CardKind::Clock => clock(ui, cx, r, ink),
        CardKind::Date => date(ui, cx, r, ink),
        CardKind::Calendar => calendar(ui, st, r),
        CardKind::Weather => weather::desk_card(ui, cx, r.inset(PAD), ink),
        CardKind::System => system(ui, cx, r),
        CardKind::Timer => timers::card(ui, cx, r.inset(PAD)),
        CardKind::Prayer => prayer::card(ui, cx, r.inset(PAD)),
        CardKind::Usage => usage::card(ui, cx, r.inset(PAD)),
        CardKind::Tasks => tasks(ui, &mut card.tasks, &mut st.typed, r.inset(PAD)),
        CardKind::Dial | CardKind::Media => {}
    }
}

/// The frame around a card that is being arranged. Returns what the mouse does to it.
pub fn arrange(ui: &mut Ui, kind: CardKind, r: Rect) -> Option<Handle> {
    let s = ui.s;
    let name = describe(kind).1;
    let mut asked = None;
    let whole = ui.interact(id("arrange"), r, Sense::DRAG, Info::button(&format!("Move: {name}")));
    ui.fill(r, RADIUS, s.scrim.alpha(if whole.pressed { 0.12 } else { 0.24 }));
    ui.stroke(r, RADIUS, 2.0, s.primary);
    if let Some(p) = whole.drag {
        asked = Some(Handle::Move(p));
    }
    let corner = rect(r.right() - 40.0, r.bottom() - 40.0, 32.0, 32.0);
    let size = ui.interact(id("resize"), corner.inset(-8.0), Sense::DRAG, Info::button(&format!("Change the size: {name}")));
    ui.fill(corner, shape::FULL, s.primary);
    ui.state_layer(&size, corner, shape::FULL, s.on_primary);
    // It points along the diagonal that the hand takes.
    ui.with_turn(0.25, corner.center(), |ui| ui.icon(corner, Icon::OPEN_IN_FULL, 18.0, 1.0, s.on_primary));
    if let Some(p) = size.drag {
        asked = Some(Handle::Resize(p));
    }
    if whole.released || size.released {
        asked = Some(Handle::LetGo);
    }
    let close = rect(r.x + 8.0, r.y + 8.0, 32.0, 32.0);
    let resp = ui.interact(id("remove"), close, Sense::CLICK, Info::button(&format!("Remove: {name}")));
    ui.fill(close, shape::FULL, s.error_container);
    ui.state_layer(&resp, close, shape::FULL, s.on_error_container);
    ui.icon(close, Icon::CLOSE, 18.0, 1.0, s.on_error_container);
    if resp.clicked {
        asked = Some(Handle::Remove);
    }
    asked
}

/// The largest style in which a text fits, up to a height.
fn fitting(ui: &Ui, words: &str, weight: f32, room: Rect) -> TextStyle {
    let style = |size: f32| TextStyle { size, line: size * 1.08, weight, tracking: -size * 0.01 };
    let width = ui.gfx.measure(words, style(100.0)).max(1.0);
    style((room.w / width * 100.0).min(room.h / 1.08).max(8.0))
}

/// The view sleeps until the clock shows something else.
fn wake_with(ui: &mut Ui, t: &SYSTEMTIME, seconds: bool) {
    let ms = u64::from(t.wMilliseconds);
    ui.wake_after(Duration::from_millis(if seconds { 1005 - ms } else { 60_005 - u64::from(t.wSecond) * 1000 - ms }));
}

/// The whole card opens something. Lies under everything else on it.
fn open_all(ui: &mut Ui, r: Rect, label: &str, ink: Color) -> bool {
    let resp = ui.interact(id("open"), r, Sense::CLICK, Info::button(label));
    ui.state_layer(&resp, r, RADIUS, ink);
    resp.clicked
}

fn clock(ui: &mut Ui, cx: &mut Cx, r: Rect, ink: Color) {
    let t = time::now();
    let c = cx.config.clock.clone();
    let words = time::time_text(&t, &c);
    let long = time::date_text(&t, "dddd, d MMMM");
    if open_all(ui, r, &format!("{words}, {long}"), ink) {
        cx.act(Action::Toggle(Panel::Calendar, r));
    }
    let mut inner = r.inset(PAD);
    let dated = r.h > 1.5 * CELL && c.date;
    if dated {
        let line = inner.cut_bottom(28.0);
        ui.text(line, &long, text::TITLE_MEDIUM, ink.alpha(0.8), Align::Center);
    }
    // The figures all have the same width, so the text keeps its size all day.
    let widest: String = words.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
    let style = fitting(ui, &widest, 700.0, inner);
    ui.text(inner, &words, style, ink, Align::Center);
    wake_with(ui, &t, c.seconds);
}

/// A round shape with twelve bumps, one for each hour, as clocks of Material You have it.
fn dial(ui: &mut Ui, cx: &mut Cx, r: Rect, back: Color) {
    let s = ui.s;
    let t = time::now();
    let seconds = cx.config.clock.seconds;
    let label = time::time_text(&t, &Clock { seconds: false, ..cx.config.clock.clone() });
    let resp = ui.interact(id("open"), r, Sense::CLICK, Info::button(&label));
    let (c, size) = (r.center(), r.w.min(r.h) / 2.0);
    let edge = |i: u32| {
        let a = i as f32 / 240.0 * TAU;
        let far = size * (0.955 + 0.045 * (a * 12.0).cos());
        point(c.x + a.sin() * far, c.y - a.cos() * far)
    };
    let outline: Vec<Point> = (0..240).map(edge).collect();
    ui.shape(&outline, back);
    if resp.hovered {
        ui.shape(&outline, s.on_primary_container.alpha(0.06));
    }
    for i in 0..12u32 {
        let a = i as f32 / 12.0 * TAU;
        let at = point(c.x + a.sin() * size * 0.8, c.y - a.cos() * size * 0.8);
        ui.circle(at, size * if i % 3 == 0 { 0.028 } else { 0.014 }, s.on_primary_container.alpha(0.55));
    }
    let second = if seconds { f32::from(t.wSecond) } else { 0.0 };
    let minute = (f32::from(t.wMinute) + second / 60.0) / 60.0;
    let hour = (f32::from(t.wHour % 12) + minute) / 12.0;
    let hand = |ui: &mut Ui, turn: f32, long: f32, wide: f32, color: Color| {
        let (wide, long) = (size * wide, size * long);
        ui.with_turn(turn, c, |ui| ui.fill(rect(c.x - wide / 2.0, c.y - long, wide, long + wide / 2.0), wide / 2.0, color));
    };
    hand(ui, hour, 0.46, 0.16, s.primary);
    hand(ui, minute, 0.68, 0.1, s.on_primary_container);
    if seconds {
        let a = second / 60.0 * TAU;
        ui.circle(point(c.x + a.sin() * size * 0.8, c.y - a.cos() * size * 0.8), size * 0.055, s.tertiary);
    }
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Calendar, r));
    }
    wake_with(ui, &t, seconds);
}

fn date(ui: &mut Ui, cx: &mut Cx, r: Rect, ink: Color) {
    let t = time::now();
    if open_all(ui, r, &time::date_text(&t, "dddd, d MMMM yyyy"), ink) {
        cx.act(Action::Toggle(Panel::Calendar, r));
    }
    let day = t.wDay.to_string();
    let mut inner = r.inset(if r.h < 100.0 { 10.0 } else { PAD });
    if r.w > 2.4 * r.h {
        // Flat: the number at the left, the words beside it.
        let number = inner.cut_left(inner.h * 1.15);
        let style = fitting(ui, "30", 700.0, number);
        ui.text(number, &day, style, ink, Align::Center);
        inner.cut_left(12.0);
        let b = inner.centered(inner.w, 50.0);
        ui.text(rect(b.x, b.y, b.w, 28.0), &time::date_text(&t, "dddd"), text::TITLE_LARGE, ink, Align::Start);
        ui.text(rect(b.x, b.y + 28.0, b.w, 22.0), &time::date_text(&t, "MMMM yyyy"), text::BODY_MEDIUM, ink.alpha(0.8), Align::Start);
    } else {
        let small = r.h < 100.0;
        let line = if small { 16.0 } else { 26.0 };
        let style = if small { text::LABEL_MEDIUM } else { text::TITLE_MEDIUM };
        ui.text(inner.cut_top(line), &time::date_text(&t, if small { "ddd" } else { "dddd" }), style, ink.alpha(0.85), Align::Center);
        if !small {
            ui.text(inner.cut_bottom(line), &time::date_text(&t, "MMMM"), style, ink.alpha(0.85), Align::Center);
        }
        let style = fitting(ui, "30", 700.0, inner);
        ui.text(inner, &day, style, ink, Align::Center);
    }
    // At midnight, and a look each hour in case the clock was changed.
    ui.wake_after(Duration::from_secs(60 * u64::from(60 - t.wMinute) + 1));
}

fn calendar(ui: &mut Ui, st: &mut CardState, r: Rect) {
    let now = time::now();
    panels::month(ui, &mut st.calendar, r.inset(12.0), &now);
    ui.wake_after(Duration::from_secs(60 * u64::from(60 - now.wMinute) + 1));
}

fn media(ui: &mut Ui, cx: &mut Cx, s: &Scheme, r: Rect) {
    if open_all(ui, r, "Now Playing", s.on_surface) {
        cx.act(Action::Toggle(Panel::NowPlaying, r));
    }
    let flat = r.h < 1.5 * CELL;
    let mut inner = r.inset(if flat { 10.0 } else { PAD });
    let cover = inner.cut_left(inner.h);
    inner.cut_left(if flat { 12.0 } else { 16.0 });
    match cx.cover() {
        Some(picture) if cx.track.is_some() => ui.image(picture, cover, shape::L, 1.0),
        _ => {
            ui.fill(cover, shape::L, s.secondary_container);
            ui.icon(cover, Icon::MUSIC_NOTE, cover.h * 0.4, 1.0, s.on_secondary_container);
        }
    }
    let Some(track) = cx.track.clone() else {
        let b = inner.centered(inner.w, 44.0);
        ui.text(rect(b.x, b.y, b.w, 24.0), "Nothing playing", text::TITLE_MEDIUM, s.on_surface, Align::Start);
        ui.text(rect(b.x, b.y + 24.0, b.w, 20.0), "Start music in any app", text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
        return;
    };
    let playing = track.status == Status::Playing;
    let button = |ui: &mut Ui, r: Rect, icon: Icon, label: &str, on: bool, main: bool, command: Command| {
        let resp = ui.interact(id(("card-player", label)), r, if on { Sense::CLICK } else { Sense::HOVER }, Info::button(label));
        let radius = ui.press_morph(&resp, if main && playing { shape::L } else { shape::FULL }, shape::S);
        let (back, front) = if main { (s.primary, s.on_primary) } else { (s.secondary_container, s.on_secondary_container) };
        ui.fill(r, radius, back);
        ui.state_layer(&resp, r, radius, front);
        ui.icon(r, icon, if main { 26.0 } else { 22.0 }, 1.0, if on { front } else { front.alpha(0.38) });
        if resp.clicked {
            cx.media.command(command);
        }
    };
    let (icon, label) = if playing { (Icon::PAUSE, "Pause") } else { (Icon::PLAY_ARROW, "Play") };
    if flat {
        let next = inner.cut_right(40.0).centered(40.0, 40.0);
        inner.cut_right(6.0);
        let play = inner.cut_right(48.0).centered(48.0, 48.0);
        inner.cut_right(10.0);
        button(ui, play, icon, label, track.can_toggle, true, Command::TogglePlay);
        button(ui, next, Icon::SKIP_NEXT, "Next", track.can_next, false, Command::Next);
    } else {
        let row = inner.cut_bottom(48.0);
        let wide = ((row.w - 16.0) / 3.0).min(88.0);
        for (i, (icon, label, on, command)) in [
            (Icon::SKIP_PREVIOUS, "Previous", track.can_prev, Command::Previous),
            (icon, label, track.can_toggle, Command::TogglePlay),
            (Icon::SKIP_NEXT, "Next", track.can_next, Command::Next),
        ]
        .into_iter()
        .enumerate()
        {
            button(ui, rect(row.x + i as f32 * (wide + 8.0), row.y, wide, 48.0), icon, label, on, i == 1, command);
        }
        inner.cut_bottom(12.0);
        if let Some(total) = track.duration.filter(|d| !d.is_zero()) {
            let line = inner.cut_bottom(6.0);
            let done = (track.position_now().as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0);
            ui.fill(line, 3.0, s.primary.alpha(0.24));
            ui.fill(rect(line.x, line.y, (line.w * done).max(6.0), 6.0), 3.0, s.primary);
            if playing {
                ui.wake_after(Duration::from_secs(1));
            }
        }
    }
    let b = if flat { inner.centered(inner.w, 44.0) } else { inner };
    ui.text(rect(b.x, b.y, b.w, 24.0), &track.title, text::TITLE_MEDIUM.emphasized(), s.on_surface, Align::Start);
    ui.text(rect(b.x, b.y + 24.0, b.w, 20.0), &track.artist, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
}

fn system(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let s = ui.s;
    let st = cx.stats;
    if open_all(ui, r, &format!("Processor {:.0}%, memory {:.0}%", st.cpu * 100.0, st.memory * 100.0), s.on_surface) {
        cx.act(Action::Program(&crate::programs::TASKS));
    }
    let mut inner = r.inset(PAD);
    let tall = r.h > 1.5 * CELL;
    if tall && cx.history.len() > 1 {
        let graph = inner.cut_bottom((inner.h - 52.0).max(40.0));
        inner.cut_bottom(8.0);
        ui.fill(graph, shape::M, s.surface_container_high);
        let count = HISTORY as f32 - 1.0;
        for (pick, color) in [(1, s.tertiary), (0, s.primary)] {
            let value = |v: &(f32, f32)| if pick == 0 { v.0 } else { v.1 };
            // The newest is at the right edge.
            let start = cx.history.len();
            let at = |(i, v): (usize, &(f32, f32))| {
                let x = graph.right() - (start - 1 - i) as f32 / count * graph.w;
                point(x, graph.bottom() - value(v).clamp(0.0, 1.0) * (graph.h - 3.0))
            };
            let line: Vec<Point> = cx.history.iter().enumerate().map(at).collect();
            let (first, last) = (line[0], line[line.len() - 1]);
            let area: Vec<Point> = line.iter().copied().chain([point(last.x, graph.bottom()), point(first.x, graph.bottom())]).collect();
            let edge: Vec<Point> = line.iter().copied().chain(line.iter().rev().map(|p| point(p.x, p.y + 2.0))).collect();
            ui.with_shape(graph, shape::M, |ui| {
                ui.shape(&area, color.alpha(0.18));
                ui.shape(&edge, color);
            });
        }
    }
    let half = (inner.w - 12.0) / 2.0;
    let rows = [(Icon::MEMORY, "Processor", st.cpu, s.primary), (Icon::MEMORY_ALT, "Memory", st.memory, s.tertiary)];
    for (i, (icon, name, value, color)) in rows.into_iter().enumerate() {
        let mut cell = rect(inner.x + i as f32 * (half + 12.0), inner.y, half, inner.h).centered(half, 48.0);
        let ring = cell.cut_left(48.0).center();
        cell.cut_left(10.0);
        let color = if value > 0.9 { s.error } else { color };
        ui.arc(ring, 21.0, 0.0, 0.999, 5.0, s.surface_container_highest);
        ui.arc(ring, 21.0, 0.0, value.clamp(0.01, 0.999), 5.0, color);
        ui.icon(rect(ring.x - 10.0, ring.y - 10.0, 20.0, 20.0), icon, 20.0, 1.0, s.on_surface_variant);
        ui.text(rect(cell.x, cell.y + 1.0, cell.w, 26.0), &format!("{:.0}%", value * 100.0), text::TITLE_LARGE, s.on_surface, Align::Start);
        ui.text(rect(cell.x, cell.y + 28.0, cell.w, 18.0), name, text::BODY_SMALL, s.on_surface_variant, Align::Start);
    }
}

fn tasks(ui: &mut Ui, all: &mut Vec<Task>, typed: &mut String, mut r: Rect) {
    let s = ui.s;
    let head = r.cut_top(32.0);
    let open = all.iter().filter(|t| !t.done).count();
    ui.text(head, "Tasks", text::TITLE_MEDIUM, s.on_surface, Align::Start);
    let count = if open == 0 { String::new() } else { open.to_string() };
    ui.text(head, &count, text::LABEL_LARGE, s.primary, Align::End);
    let new = r.cut_bottom(44.0);
    r.cut_bottom(8.0);
    const ROW: f32 = 40.0;
    let mut gone = None;
    ui.scroll(id("tasks"), r, all.len() as f32 * ROW, |ui, mut c| {
        for (i, task) in all.iter_mut().enumerate() {
            let mut row = c.cut_top(ROW);
            let mark = row.cut_left(36.0).centered(36.0, 36.0);
            let resp = ui.interact(id(("task", i)), mark, Sense::CLICK, Info::toggle(Role::CheckBox, &task.text, task.done));
            let t = ui.spring(resp.id, 0, f32::from(u8::from(task.done)), motion::FAST_EFFECTS);
            let round = mark.centered(22.0, 22.0);
            ui.stroke(round, shape::FULL, 2.0, s.outline.lerp(s.primary, t));
            ui.fill(round, shape::FULL, s.primary.alpha(t));
            ui.icon(round, Icon::CHECK, 16.0, 1.0, s.on_primary.alpha(t));
            ui.state_layer(&resp, mark, shape::FULL, s.on_surface);
            if resp.clicked {
                task.done = !task.done;
            }
            let remove = row.cut_right(32.0).centered(32.0, 32.0);
            if task.done
                && ui.icon_button(id(("task-x", i)), remove, Icon::CLOSE, &format!("Delete: {}", task.text), Emphasis::Plain, None).clicked
            {
                gone = Some(i);
            }
            row.cut_left(6.0);
            ui.with_alpha(1.0 - 0.5 * t, |ui| _ = ui.edit(id(("task-text", i)), row, &mut task.text, "Task", text::BODY_LARGE));
        }
    });
    if let Some(i) = gone {
        all.remove(i);
        ui.redraw();
    }
    ui.fill(new, shape::FULL, s.surface_container_highest);
    let mut line = new;
    let add = line.cut_right(44.0).centered(36.0, 36.0);
    let field = id("task-new");
    ui.edit(field, rect(line.x + 16.0, line.y, line.w - 20.0, line.h), typed, "Add a task", text::BODY_LARGE);
    let entered = ui.is_focused(field) && ui.take_key(VK_RETURN);
    let pressed = ui.icon_button(id("task-add"), add, Icon::ADD, "Add the task", Emphasis::Tonal, None).clicked;
    if (entered || pressed) && !typed.trim().is_empty() && all.len() < MOST_TASKS {
        // The open ones first, and the new one where one looks.
        all.insert(0, Task { text: typed.trim().chars().take(200).collect(), done: false });
        typed.clear();
        ui.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_in_cells_and_back() {
        for kind in KINDS {
            let [low, high, usual] = sizes(kind);
            assert!(low.0 <= usual.0 && usual.0 <= high.0 && low.1 <= usual.1 && usual.1 <= high.1, "{kind:?}");
            assert_eq!((clamp(kind, usual), clamp(kind, (0, 0)), clamp(kind, (99, 99))), (usual, low, high));
            let (w, h) = extent(usual);
            assert_eq!(cells(w + 20.0, h - 20.0), usual);
        }
        assert_eq!((extent((1, 1)), extent((4, 2))), ((84.0, 84.0), (372.0, 180.0)));
        assert_eq!(clamp(CardKind::Dial, (4, 3)), (3, 3));
    }

    #[test]
    fn a_card_goes_to_the_nearest_free_place() {
        let size = extent((2, 2));
        let room = (1000.0, 600.0);
        assert_eq!(find_place(&[], size, point(100.0, 20.0), room), point(112.0, 16.0));
        // Beyond the edge, it comes back.
        assert_eq!(find_place(&[], size, point(5000.0, -300.0), room), point(784.0, 16.0));
        let taken = rect(16.0, 16.0, size.0, size.1);
        assert_eq!(find_place(&[taken], size, point(20.0, 20.0), room), point(208.0, 16.0));
        // Nothing is free.
        let all = rect(0.0, 0.0, 1000.0, 600.0);
        assert_eq!(find_place(&[all], size, point(900.0, 50.0), room), point(820.0, 50.0));
    }
}
