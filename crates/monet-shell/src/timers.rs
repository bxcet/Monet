//! Timers and a stopwatch: the taskbar widget, the panel, and the file that keeps them over a restart.
//!
//! Running times are kept as a tick count of Windows. It goes on during sleep and does not jump when somebody sets the
//! clock. The file holds the same moments as UTC, because the count starts again with Windows.

use std::{fs, time::Duration};

use monet_material::{Color, shape, text};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Sense, Ui, clipboard, id, rect};
use serde::{Deserialize, Serialize};
use windows::Win32::{System::SystemInformation::GetTickCount64, UI::Input::KeyboardAndMouse::VK_RETURN};

use crate::{
    app::double_click_time,
    bar::{WIDE, lines, pill, wide},
    config::write_atomic,
    cx::{Action, Cx, Panel},
    panels::empty,
};

const FILE: &str = "timers.toml";
const LONGEST: u32 = 99 * 3600;
const MOST: usize = 20;

/// Milliseconds since Windows started.
pub fn ticks() -> i64 {
    // SAFETY: no arguments.
    unsafe { GetTickCount64() as i64 }
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Run {
    #[default]
    Ready,
    /// The moment a timer ends, or a stopwatch would have begun without pauses.
    Going(i64),
    /// Milliseconds left on a timer, or passed on a stopwatch.
    Paused(i64),
}

impl Run {
    fn shifted(self, by: i64) -> Self {
        if let Run::Going(at) = self { Run::Going(at.saturating_add(by)) } else { self }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Timer {
    label: String,
    seconds: u32,
    #[serde(default)]
    repeat: bool,
    #[serde(default)]
    run: Run,
}

impl Timer {
    fn length(&self) -> i64 {
        i64::from(self.seconds) * 1000
    }

    fn left(&self, now: i64) -> i64 {
        match self.run {
            Run::Ready => self.length(),
            Run::Going(end) => (end - now).max(0),
            Run::Paused(left) => left,
        }
    }

    fn name(&self) -> String {
        if self.label.is_empty() { format!("{} timer", words(self.seconds)) } else { self.label.clone() }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timers {
    timers: Vec<Timer>,
    stopwatch: Run,
    /// Stopwatch readings.
    laps: Vec<i64>,
}

impl Timers {
    pub fn load() -> Self {
        let file = fs::read_to_string(monet_recovery::state_dir().join(FILE));
        let mut all: Self = file.ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default();
        all.timers.truncate(MOST);
        all.timers.iter_mut().for_each(|t| t.seconds = t.seconds.clamp(1, LONGEST));
        all.shifted(ticks() - unix_ms())
    }

    pub fn save(&self) {
        let text = toml::to_string(&self.clone().shifted(unix_ms() - ticks())).unwrap_or_default();
        if let Err(error) = write_atomic(FILE, &text) {
            monet_recovery::log(&format!("could not save {FILE}: {error}"));
        }
    }

    /// Between ticks and UTC.
    fn shifted(mut self, by: i64) -> Self {
        self.timers.iter_mut().for_each(|t| t.run = t.run.shifted(by));
        self.stopwatch = self.stopwatch.shifted(by);
        self
    }

    /// Milliseconds until the next timer ends.
    pub fn next(&self, now: i64) -> Option<i64> {
        self.timers.iter().filter(|t| matches!(t.run, Run::Going(_))).map(|t| t.left(now)).min()
    }

    /// Ends the timers whose time has come. Returns their names and how many milliseconds ago each one ended.
    pub fn take_ended(&mut self, now: i64) -> Vec<(String, i64)> {
        let mut ended = vec![];
        for t in &mut self.timers {
            let Run::Going(end) = t.run else { continue };
            let late = now - end;
            if late < 0 {
                continue;
            }
            ended.push((t.name(), if t.repeat { late % t.length() } else { late }));
            // Rounds that passed during sleep are not made up for.
            t.run = if t.repeat { Run::Going(end + (late / t.length() + 1) * t.length()) } else { Run::Ready };
        }
        ended
    }

    fn watch(&self, now: i64) -> i64 {
        match self.stopwatch {
            Run::Ready => 0,
            Run::Going(from) => (now - from).max(0),
            Run::Paused(passed) => passed,
        }
    }

    /// What the taskbar shows: the time in seconds, how much of it is over, and when it changes.
    fn shown(&self, now: i64) -> Option<(i64, Option<f32>, i64)> {
        let going = self.timers.iter().filter(|t| matches!(t.run, Run::Going(_))).min_by_key(|t| t.left(now));
        if let Some(t) = going {
            let left = t.left(now);
            return Some((seconds_left(left), Some(1.0 - left as f32 / t.length() as f32), next_second(left)));
        }
        let passed = self.watch(now);
        matches!(self.stopwatch, Run::Going(_)).then_some((passed / 1000, None, 1000 - passed % 1000))
    }
}

/// A countdown shows 0:01 until the very end.
fn seconds_left(ms: i64) -> i64 {
    (ms + 999) / 1000
}

fn next_second(ms_left: i64) -> i64 {
    (ms_left - 1).rem_euclid(1000) + 1
}

fn digits(seconds: i64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

fn tenths(ms: i64) -> String {
    format!("{}.{}", digits(ms / 1000), ms % 1000 / 100)
}

fn words(seconds: u32) -> String {
    let parts = [(seconds / 3600, "h"), (seconds / 60 % 60, "min"), (seconds % 60, "s")];
    parts.iter().filter(|p| p.0 > 0).map(|(n, unit)| format!("{n} {unit}")).collect::<Vec<_>>().join(" ")
}

/// Seconds in `5` (minutes), `1:30`, `1:30:00`, `90s`, `1h 20m` or `1h20`.
fn parse(input: &str) -> Option<u32> {
    let input = input.trim().to_lowercase();
    let total = if input.contains(':') {
        let parts = input.split(':').map(|p| p.trim().parse::<u64>().ok()).collect::<Option<Vec<_>>>()?;
        if parts.len() > 3 || parts[1..].iter().any(|p| *p > 59) {
            return None;
        }
        parts.iter().try_fold(0u64, |sum, p| sum.checked_mul(60)?.checked_add(*p))?
    } else {
        let (mut sum, mut number, mut unit) = (0u64, String::new(), 60);
        let mut rest = input.chars().filter(|c| !c.is_whitespace()).peekable();
        while let Some(c) = rest.next() {
            if c.is_ascii_digit() {
                number.push(c);
                continue;
            }
            let mut word = c.to_string();
            while let Some(c) = rest.next_if(|c| !c.is_ascii_digit()) {
                word.push(c);
            }
            let (size, below) = match &word[..] {
                "h" | "hour" | "hours" => (3600, 60),
                "m" | "min" | "minute" | "minutes" => (60, 1),
                "s" | "sec" | "second" | "seconds" => (1, 0),
                _ => return None,
            };
            sum = sum.checked_add(number.parse::<u64>().ok()?.checked_mul(size)?)?;
            number.clear();
            unit = below;
        }
        if !number.is_empty() {
            sum = sum.checked_add(number.parse::<u64>().ok()?.checked_mul(unit)?)?;
        }
        sum
    };
    u32::try_from(total).ok().filter(|s| (1..=LONGEST).contains(s))
}

// ---- widget --------------------------------------------------------------------------------

pub fn widget_width(ui: &Ui, cx: &Cx) -> f32 {
    match cx.timers.shown(ticks()) {
        // All digits as wide as a zero, or the neighbours move every second.
        Some((seconds, ..)) => 58.0 + steady_width(ui, &digits(seconds), text::TITLE_SMALL),
        None => 44.0,
    }
}

fn steady_width(ui: &Ui, digits: &str, style: monet_material::TextStyle) -> f32 {
    ui.gfx.measure(&digits.replace(|c: char| c.is_ascii_digit(), "0"), style).ceil()
}

pub fn widget(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let shown = cx.timers.shown(ticks());
    let label = match shown {
        Some((seconds, Some(_), _)) => format!("Timer: {} left", digits(seconds)),
        Some((seconds, None, _)) => format!("Stopwatch: {}", digits(seconds)),
        None => "Timers".to_owned(),
    };
    let resp = ui.interact(id("timer"), r, Sense::CLICK, Info::button(&label));
    pill(ui, cx, &resp, r, "timer", Color::TRANSPARENT);
    let s = ui.s;
    match shown {
        Some((seconds, passed, change)) => {
            let mut inner = r.inset_xy(10.0, 0.0);
            let ring = inner.cut_left(28.0);
            if let Some(passed) = passed {
                ui.arc(ring.center(), 13.0, 0.0, 0.999, 2.5, s.secondary_container);
                ui.arc(ring.center(), 13.0, passed.clamp(0.0, 0.99), 0.999, 2.5, s.primary);
            }
            ui.icon(ring, Icon::TIMER, if passed.is_some() { 15.0 } else { 22.0 }, 1.0, s.on_surface);
            inner.cut_left(8.0);
            if r.w >= WIDE {
                lines(ui, inner, &digits(seconds), if passed.is_some() { "Timer" } else { "Stopwatch" });
            } else {
                ui.text(inner, &digits(seconds), text::TITLE_SMALL, s.on_surface, Align::Start);
            }
            ui.wake_after(Duration::from_millis(change as u64 + 5));
        }
        None if r.w >= WIDE => wide(ui, r, Icon::TIMER, 0.0, "Timers", "None running"),
        None => ui.icon(r, Icon::TIMER, 22.0, 0.0, s.on_surface),
    }
    cx.tip(resp.id, label);
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Timers, r));
    }
}

// ---- panel ---------------------------------------------------------------------------------

/// The widget on the desktop: as many timers as fit, or a few lengths to start one.
pub fn card(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let s = ui.s;
    let mut area = r;
    if r.h > 80.0 {
        let mut head = area.cut_top(32.0);
        let more = head.cut_right(36.0).centered(36.0, 36.0);
        ui.text(head, "Timers", text::TITLE_MEDIUM, s.on_surface, Align::Start);
        if ui.icon_button(id("timer-more"), more, Icon::OPEN_IN_NEW, "All timers", Emphasis::Plain, None).clicked {
            cx.act(Action::Toggle(Panel::Timers, r));
        }
        area.cut_top(12.0);
    }
    let before = cx.timers.clone();
    let now = ticks();
    let all = &mut cx.timers.timers;
    const LINE: f32 = 64.0;
    let fits = ((area.h + 2.0) / (LINE + 2.0)) as usize;
    if all.is_empty() || fits == 0 {
        let row = area.cut_top(area.h.min(72.0));
        let width = (row.w - 3.0 * 8.0) / 4.0;
        for (i, minutes) in [5u32, 10, 15, 30].into_iter().enumerate() {
            let chip = rect(row.x + i as f32 * (width + 8.0), row.y, width, row.h);
            let resp = ui.interact(id(("timer-start", minutes)), chip, Sense::CLICK, Info::button(&format!("Start {minutes} min")));
            let radius = ui.press_morph(&resp, shape::L, shape::S);
            ui.fill(chip, radius, s.secondary_container);
            ui.state_layer(&resp, chip, radius, s.on_secondary_container);
            ui.text(chip, &format!("{minutes} min"), text::LABEL_LARGE, s.on_secondary_container, Align::Center);
            if resp.clicked && all.len() < MOST {
                let run = Run::Going(now + i64::from(minutes) * 60_000);
                all.insert(0, Timer { label: String::new(), seconds: minutes * 60, repeat: false, run });
                // A timer with its buttons is there now.
                ui.ignore_presses(Duration::from_millis(double_click_time()));
            }
        }
    } else {
        let count = all.len().min(fits);
        let mut delete = None;
        for (i, t) in all.iter_mut().take(count).enumerate() {
            let row = area.cut_top(LINE);
            area.cut_top(2.0);
            if timer_row(ui, t, i, row, Ui::group_shape(i, count), now) {
                delete = Some(i);
            }
        }
        if let Some(i) = delete {
            all.remove(i);
            ui.ignore_presses(Duration::from_millis(double_click_time()));
        }
    }
    if cx.timers != before {
        cx.act(Action::TimersChanged);
    }
}

#[derive(Default)]
pub struct TimerState {
    stopwatch: bool,
    length: String,
    label: String,
}

const PAD: f32 = 20.0;
const ROW: f32 = 72.0;
const LAP: f32 = 36.0;
const PRESETS: [u32; 6] = [1, 5, 10, 15, 30, 60];

pub fn panel_size(cx: &Cx, st: &TimerState) -> (f32, f32) {
    let t = &cx.timers;
    let body = if st.stopwatch {
        // Always the same, or the button for the next lap would move away from the pointer.
        96.0 + 56.0 + 12.0 + 6.0 * LAP + 48.0
    } else {
        52.0 + 48.0 + if t.timers.is_empty() { 180.0 } else { t.timers.len().min(5) as f32 * (ROW + 2.0) }
    };
    (412.0, 2.0 * PAD + 60.0 + body)
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, st: &mut TimerState, r: Rect) {
    let mut area = r.inset(PAD);
    let tabs = area.cut_top(48.0);
    if let Some(i) = ui.choice(id("timer-tabs"), tabs, &["Timer", "Stopwatch"], usize::from(st.stopwatch)) {
        st.stopwatch = i == 1;
    }
    area.cut_top(12.0);
    let before = cx.timers.clone();
    if st.stopwatch {
        stopwatch(ui, &mut cx.timers, area);
    } else {
        timers(ui, &mut cx.timers, st, area);
    }
    if cx.timers != before {
        cx.act(Action::TimersChanged);
    }
}

fn timers(ui: &mut Ui, all: &mut Timers, st: &mut TimerState, mut area: Rect) {
    let (s, now) = (ui.s, ticks());
    let mut line = area.cut_top(44.0);
    area.cut_top(8.0);
    let add = line.cut_right(44.0);
    line.cut_right(8.0);
    let length = line.cut_left(124.0);
    line.cut_left(8.0);
    ui.fill(length, 22.0, s.surface_container_highest);
    ui.edit(id("timer-length"), length.inset_xy(16.0, 0.0), &mut st.length, "5 or 1:30", text::BODY_LARGE);
    ui.fill(line, 22.0, s.surface_container_highest);
    ui.edit(id("timer-label"), line.inset_xy(16.0, 0.0), &mut st.label, "Name", text::BODY_LARGE);

    let full = all.timers.len() >= MOST;
    let wanted = parse(&st.length).filter(|_| !full);
    let color = if wanted.is_some() { Emphasis::Filled } else { Emphasis::Tonal };
    let pressed = ui.icon_button(id("timer-add"), add, Icon::ADD, "Start timer", color, None).clicked;
    let entered = (ui.is_focused(id("timer-length")) || ui.is_focused(id("timer-label"))) && ui.take_key(VK_RETURN);
    let mut chosen = wanted.filter(|_| pressed || entered);

    let row = area.cut_top(36.0);
    area.cut_top(12.0);
    let width = (row.w - 5.0 * 6.0) / 6.0;
    for (i, minutes) in PRESETS.into_iter().enumerate() {
        let chip = rect(row.x + i as f32 * (width + 6.0), row.y, width, 36.0);
        let label = if minutes < 60 { format!("{minutes} min") } else { "1 h".to_owned() };
        let resp = ui.interact(id(("timer-preset", minutes)), chip, Sense::CLICK, Info::button(&format!("Start {label}")));
        let radius = ui.press_morph(&resp, shape::S, shape::M);
        ui.stroke(chip, radius, 1.0, s.outline_variant);
        ui.state_layer(&resp, chip, radius, s.on_surface);
        ui.text(chip, &label, text::LABEL_LARGE, s.on_surface_variant, Align::Center);
        if resp.clicked && !full {
            chosen = Some(minutes * 60);
        }
    }
    if let Some(seconds) = chosen {
        let label: String = st.label.trim().chars().take(60).collect();
        all.timers.insert(0, Timer { label, seconds, repeat: false, run: Run::Going(now + i64::from(seconds) * 1000) });
        (st.length, st.label) = Default::default();
        // The panel grows, which puts the buttons of a timer where the presets were.
        ui.ignore_presses(Duration::from_millis(double_click_time()));
    }
    if all.timers.is_empty() {
        return empty(ui, area, Icon::TIMER, "No timers", "Choose a length, or type one such as 1:30 or 2h 15m.");
    }
    let count = all.timers.len();
    let mut delete = None;
    ui.scroll(id("timer-list"), area, count as f32 * (ROW + 2.0), |ui, mut c| {
        for (i, t) in all.timers.iter_mut().enumerate() {
            let r = c.cut_top(ROW);
            c.cut_top(2.0);
            if timer_row(ui, t, i, r, Ui::group_shape(i, count), now) {
                delete = Some(i);
            }
        }
    });
    if let Some(i) = delete {
        all.timers.remove(i);
        // Another row lies under the pointer now.
        ui.ignore_presses(Duration::from_millis(double_click_time()));
    }
}

/// Returns whether the timer is to be deleted.
fn timer_row(ui: &mut Ui, t: &mut Timer, i: usize, r: Rect, corners: monet_ui::Corners, now: i64) -> bool {
    let s = ui.s;
    ui.fill(r, corners, s.surface_container_highest.alpha(0.55));
    let mut inner = r.inset_xy(12.0, 0.0);
    let ring = inner.cut_left(48.0);
    inner.cut_left(12.0);
    let left = t.left(now);
    let going = matches!(t.run, Run::Going(_));
    let share = (left as f32 / t.length() as f32).clamp(0.0, 0.999);
    ui.arc(ring.center(), 22.0, 0.0, 0.999, 3.5, s.secondary_container);
    ui.arc(ring.center(), 22.0, 0.999 - share, 0.999, 3.5, if going { s.primary } else { s.outline });
    let (icon, what) = if going { (Icon::PAUSE, "Pause") } else { (Icon::PLAY_ARROW, "Start") };
    let name = t.name();
    if ui.icon_button(id(("timer-run", i)), ring.centered(36.0, 36.0), icon, &format!("{what} {name}"), Emphasis::Plain, None).clicked {
        t.run = if going { Run::Paused(left) } else { Run::Going(now + left) };
    }
    let mut button = |ui: &mut Ui, icon: Icon, label: &str, on: Option<bool>| {
        let at = inner.cut_right(36.0).centered(36.0, 36.0);
        ui.icon_button(id((label, i)), at, icon, &format!("{label} {name}"), Emphasis::Plain, on).clicked
    };
    let delete = button(ui, Icon::DELETE, "Delete", None);
    if button(ui, Icon::RESTART_ALT, "Reset", None) {
        t.run = Run::Ready;
    }
    if button(ui, Icon::REPEAT, "Repeat", Some(t.repeat)) {
        t.repeat = !t.repeat;
    }
    let b = inner.centered(inner.w, 46.0);
    ui.text(rect(b.x, b.y, b.w, 28.0), &digits(seconds_left(left)), text::TITLE_LARGE, s.on_surface, Align::Start);
    ui.text(rect(b.x, b.y + 28.0, b.w, 18.0), &name, text::BODY_SMALL, s.on_surface_variant, Align::Start);
    if going {
        ui.wake_after(Duration::from_millis(next_second(left) as u64 + 5));
    }
    delete
}

fn stopwatch(ui: &mut Ui, all: &mut Timers, mut area: Rect) {
    let (s, now) = (ui.s, ticks());
    let passed = all.watch(now);
    let going = matches!(all.stopwatch, Run::Going(_));
    let face = area.cut_top(96.0);
    let shown = tenths(passed);
    let width = steady_width(ui, &shown, text::DISPLAY_MEDIUM);
    ui.text(face.centered(width + 4.0, 60.0), &shown, text::DISPLAY_MEDIUM, s.on_surface, Align::Start);
    if going {
        ui.wake_after(Duration::from_millis((100 - passed % 100) as u64));
    }
    let row = area.cut_top(48.0);
    area.cut_top(8.0);
    let third = (row.w - 16.0) / 3.0;
    let place = |i: f32| rect(row.x + i * (third + 8.0), row.y, third, 48.0);
    let (icon, label) = if going { (Icon::PAUSE, "Stop") } else { (Icon::PLAY_ARROW, "Start") };
    if ui.button(id("watch-run"), place(1.0), label, Some(icon), Emphasis::Filled).clicked {
        all.stopwatch = if going { Run::Paused(passed) } else { Run::Going(now - passed) };
    }
    if ui.button(id("watch-reset"), place(0.0), "Reset", Some(Icon::RESTART_ALT), Emphasis::Tonal).clicked {
        (all.stopwatch, all.laps) = (Run::Ready, vec![]);
    }
    if ui.button(id("watch-lap"), place(2.0), "Lap", Some(Icon::FLAG), Emphasis::Tonal).clicked && going && all.laps.len() < 999 {
        all.laps.push(passed);
    }
    area.cut_top(12.0);
    if all.laps.is_empty() {
        return empty(ui, area, Icon::FLAG, "No laps", "Press Lap while the stopwatch runs.");
    }
    let foot = area.cut_bottom(40.0);
    area.cut_bottom(8.0);
    let lap = |i: usize| all.laps[i] - if i == 0 { 0 } else { all.laps[i - 1] };
    ui.scroll(id("watch-laps"), area, all.laps.len() as f32 * LAP, |ui, mut c| {
        for i in (0..all.laps.len()).rev() {
            let r = c.cut_top(LAP).inset_xy(8.0, 0.0);
            ui.text(r, &format!("Lap {}", i + 1), text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
            ui.text(r, &tenths(lap(i)), text::BODY_LARGE, s.on_surface, Align::Center);
            ui.text(r, &tenths(all.laps[i]), text::BODY_MEDIUM, s.on_surface_variant, Align::End);
        }
    });
    let label = "Copy laps";
    let w = ui.button_width(label, true);
    if ui.button(id("watch-copy"), rect(foot.right() - w, foot.y, w, 40.0), label, Some(Icon::CONTENT_COPY), Emphasis::Plain).clicked {
        // Tabs, so that a spreadsheet puts them into columns.
        let lines = (0..all.laps.len()).map(|i| format!("{}\t{}\t{}\r\n", i + 1, tenths(lap(i)), tenths(all.laps[i])));
        clipboard::set_text(&format!("Lap\tTime\tTotal\r\n{}", lines.collect::<String>()));
    }
}

/// Text of the notice for timers that ended.
pub fn notice(ended: &[(String, i64)]) -> (String, String) {
    let title = ended.iter().map(|e| &e.0[..]).collect::<Vec<_>>().join(", ");
    let late = ended.iter().map(|e| e.1).max().unwrap_or(0) / 60_000;
    let text = if late > 0 { format!("Ended {} ago", words(late.min(9999) as u32 * 60)) } else { "Time is up".to_owned() };
    (title, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn timer(seconds: u32, repeat: bool, run: Run) -> Timer {
        Timer { label: String::new(), seconds, repeat, run }
    }

    #[test]
    fn lengths_as_people_write_them() {
        for (text, seconds) in [
            ("5", 300),
            (" 1:30 ", 90),
            ("1:30:00", 5400),
            ("90s", 90),
            ("1h 20m", 4800),
            ("1h20", 4800),
            ("2 min 5", 125),
            ("1 Hour", 3600),
        ] {
            assert_eq!(parse(text), Some(seconds), "{text}");
        }
        for text in ["", "0", "x", "5x", "h", "1:2:3:4", "1:75", ":", "-5", "99999999999999999999", "9999999999999999h", "100h"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn timers_end_once_and_repeat_in_step() {
        let mut all = Timers { timers: vec![timer(60, false, Run::Going(1000)), timer(60, true, Run::Going(1000))], ..Default::default() };
        assert_eq!(all.next(0), Some(1000));
        assert!(all.take_ended(999).is_empty());
        // Three and a half minutes late, for example after sleep.
        let ended = all.take_ended(211_000);
        assert_eq!(ended, [("1 min timer".to_owned(), 210_000), ("1 min timer".to_owned(), 30_000)]);
        assert_eq!(all.timers[0].run, Run::Ready);
        assert_eq!(all.timers[1].run, Run::Going(241_000));
        assert!(all.take_ended(211_000).is_empty());
    }

    #[test]
    fn moments_survive_the_file() {
        let all = Timers {
            timers: vec![timer(60, false, Run::Going(5000)), timer(90, true, Run::Paused(777)), timer(5, false, Run::Ready)],
            stopwatch: Run::Going(-40),
            laps: vec![1, 2],
        };
        let text = toml::to_string(&all.clone().shifted(1_000_000)).unwrap();
        let back: Timers = toml::from_str(&text).unwrap();
        assert_eq!(back.timers[0].run, Run::Going(1_005_000));
        assert_eq!(back.shifted(-1_000_000), all);
    }

    #[test]
    fn a_countdown_starts_full_and_ends_at_zero() {
        assert_eq!((seconds_left(60_000), seconds_left(59_001), seconds_left(1), seconds_left(0)), (60, 60, 1, 0));
        // It wakes when the shown second changes, not later.
        assert_eq!((next_second(60_000), next_second(59_001), next_second(59_000)), (1000, 1, 1000));
        assert_eq!((digits(59), digits(3600), tenths(61_250)), ("0:59".into(), "1:00:00".into(), "1:01.2".into()));
        assert_eq!(notice(&[("Tea".into(), 0)]).1, "Time is up");
        assert_eq!(notice(&[("Tea".into(), 3_700_000)]).1, "Ended 1 h 1 min ago");
    }
}
