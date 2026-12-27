//! The equaliser in the sound panel: five bands for each output device. What makes the sound is in `monet_platform::equaliser`.

use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

use monet_material::{motion, shape, text};
use monet_platform::equaliser::{self, Band, Curve, MOST};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, id, point, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_UP};

use crate::{
    config::{Equaliser, Tone},
    cx::{Action, Cx},
};

const PAGE: &str = "https://sourceforge.net/projects/equalizerapo/";
const PRESETS: [(&str, [f32; 5]); 5] = [
    ("Flat", [0.0; 5]),
    ("Bass", [6.0, 3.0, 0.0, 0.0, 0.0]),
    ("Voice", [-4.0, -1.0, 3.0, 4.0, 0.0]),
    ("Treble", [0.0, 0.0, 0.0, 3.0, 6.0]),
    ("Loud", [5.0, 1.0, -1.0, 2.0, 5.0]),
];
const HEAD: f32 = 60.0;
const CURVE: f32 = 72.0;
const BANDS: f32 = 176.0;
const LINE: f32 = 52.0;

#[derive(Default)]
pub struct EqualiserState {
    pub open: bool,
    /// Frequency, width and loudness are shown.
    fine: bool,
    band: usize,
    installed: Option<bool>,
}

impl EqualiserState {
    #[cfg(test)]
    pub fn for_picture() -> Self {
        Self { open: true, fine: true, band: 0, installed: Some(true) }
    }

    fn is_installed(&mut self) -> bool {
        *self.installed.get_or_insert_with(|| equaliser::folder().is_some())
    }
}

/// What is written for Equalizer APO. `None` when it is off.
pub fn curves(config: &Equaliser) -> Option<Vec<Curve>> {
    let one = |(device, tone): (&String, &Tone)| {
        let room = if config.guard { equaliser::room(&tone.bands) } else { 0.0 };
        Curve { device: device.clone(), before: tone.before + room, bands: tone.bands.clone() }
    };
    config.on.then(|| config.devices.iter().map(one).collect())
}

/// Writes the newest ones, not from the UI thread. One that waited while a newer one came does nothing.
pub fn write(curves: Option<Vec<Curve>>) -> impl FnOnce() -> std::io::Result<()> {
    static NEWEST: AtomicU64 = AtomicU64::new(0);
    static ONE: Mutex<()> = Mutex::new(());
    let number = NEWEST.fetch_add(1, Ordering::Relaxed) + 1;
    move || {
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        if NEWEST.load(Ordering::Relaxed) == number { equaliser::write(curves.as_deref()) } else { Ok(()) }
    }
}

pub fn height(cx: &Cx) -> f32 {
    let st = &cx.equaliser;
    HEAD + match (st.open, st.installed) {
        (false, _) => 0.0,
        (true, Some(true)) => {
            let fine = if st.fine { 44.0 + 3.0 * LINE + 52.0 } else { 0.0 };
            CURVE + 12.0 + 40.0 + 16.0 + BANDS + 8.0 + 40.0 + fine
        }
        (true, _) => 140.0,
    }
}

pub fn draw(ui: &mut Ui, cx: &mut Cx, area: &mut Rect, device: &str) {
    let s = ui.s;
    let installed = cx.equaliser.is_installed();
    let mut head = area.cut_top(HEAD);
    head.cut_top(4.0);
    let on = cx.config.equaliser.on && installed;
    if installed {
        let r = head.cut_right(60.0);
        let resp = ui.interact(id("equaliser-on"), r, Sense::CLICK, Info::toggle(Role::Switch, "Equaliser", on));
        ui.switch_visual(&resp, r.centered(52.0, 32.0), on);
        if resp.clicked {
            cx.config.equaliser.on = !on;
            cx.equaliser.open |= !on;
            // So that there is a curve to look at.
            cx.config.equaliser.devices.entry(device.to_owned()).or_default();
            cx.act(Action::ConfigChanged);
        }
    }
    let open = cx.equaliser.open;
    let resp = ui.interact(id("equaliser"), head, Sense::CLICK, Info::toggle(Role::Button, "Equaliser", open));
    ui.state_layer(&resp, head, shape::M, s.on_surface);
    let mut tone = cx.config.equaliser.devices.get(device).cloned().unwrap_or_default();
    let gains = tone.gains();
    let preset = PRESETS.iter().position(|p| p.1 == gains);
    let about = match (installed, on) {
        (false, _) => "Needs Equalizer APO",
        (_, false) => "Off",
        _ => preset.map_or("Your own curve", |i| PRESETS[i].0),
    };
    let mut inner = head;
    let turn = if open { Icon::EXPAND_LESS } else { Icon::EXPAND_MORE };
    ui.icon(inner.cut_right(36.0), turn, 22.0, 0.0, s.on_surface_variant);
    inner.x -= 8.0;
    ui.row_content(inner, Some(Icon::EQUALIZER), "Equaliser", Some(about), s.on_surface, s.on_surface_variant);
    if resp.clicked {
        cx.equaliser.open = !open;
        // It may have been installed or removed meanwhile.
        cx.equaliser.installed = None;
        cx.equaliser.is_installed();
        ui.redraw();
    }
    if !open {
        return;
    }
    if !installed {
        let words = "Only a driver can change the sound of all programs. Equalizer APO is a free one. Install it, choose your speakers in \
                     it and start the computer again.";
        ui.paragraph(area.cut_top(92.0).inset_xy(4.0, 0.0), words, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, 5);
        let r = area.cut_top(40.0);
        let label = "Its page on SourceForge";
        let w = ui.button_width(label, true);
        if ui.button(id("equaliser-get"), rect(r.x, r.y, w, 40.0), label, Some(Icon::OPEN_IN_NEW), Emphasis::Tonal).clicked {
            cx.act(Action::Open(PAGE.into()));
            cx.act(Action::ClosePanel);
        }
        return;
    }
    let before = tone.clone();
    ui.with_alpha(if on { 1.0 } else { 0.5 }, |ui| {
        curve(ui, area.cut_top(CURVE), &tone.bands);
        area.cut_top(12.0);
        let names = PRESETS.map(|p| p.0);
        if let Some(i) = ui.choice(id("equaliser-preset"), area.cut_top(40.0), &names, preset.unwrap_or(usize::MAX)) {
            tone.bands.iter_mut().zip(PRESETS[i].1).for_each(|(b, gain)| b.gain = gain);
        }
        area.cut_top(16.0);
        let row = area.cut_top(BANDS);
        let w = row.w / tone.bands.len() as f32;
        for (i, b) in tone.bands.iter_mut().enumerate() {
            band(ui, i, b, rect(row.x + i as f32 * w, row.y, w, row.h));
        }
        area.cut_top(8.0);
        fine(ui, cx, area, &mut tone);
    });
    if tone != before {
        cx.config.equaliser.devices.insert(device.to_owned(), tone);
        cx.act(Action::ConfigChanged);
    }
}

/// What happens to each frequency.
fn curve(ui: &mut Ui, r: Rect, bands: &[Band]) {
    let s = ui.s;
    ui.fill(r, shape::M, s.surface_container_highest);
    let inner = r.inset(8.0);
    ui.fill(rect(inner.x, inner.center().y - 0.5, inner.w, 1.0), 0.0, s.outline_variant);
    const POINTS: usize = 80;
    let points: Vec<_> = equaliser::frequencies(POINTS)
        .enumerate()
        .map(|(i, f)| {
            let up = (equaliser::response(bands, f) / (MOST * 1.3)).clamp(-1.0, 1.0);
            point(inner.x + inner.w * i as f32 / (POINTS - 1) as f32, inner.center().y - up * inner.h / 2.0)
        })
        .collect();
    ui.polyline(&points, 2.5, s.primary);
}

fn hertz(f: f32) -> String {
    if f >= 1000.0 { format!("{} kHz", (f / 100.0).round() / 10.0) } else { format!("{f:.0} Hz") }
}

/// A slider that stands. The middle is zero.
fn band(ui: &mut Ui, i: usize, b: &mut Band, r: Rect) {
    let s = ui.s;
    let mut area = r;
    let gain = format!("{}{:.0}", if b.gain > 0.0 { "+" } else { "" }, b.gain);
    ui.text(area.cut_top(22.0), &gain, text::LABEL_MEDIUM, s.on_surface, Align::Center);
    let name = hertz(b.hertz);
    ui.text(area.cut_bottom(22.0), &name, text::LABEL_SMALL, s.on_surface_variant, Align::Center);
    let grip = area.centered(r.w - 8.0, area.h);
    let track = area.centered(16.0, area.h - 8.0);
    let value = (b.gain / MOST + 1.0) / 2.0;
    let info = Info { role: Role::Slider, label: &name, toggled: None, value: Some(value) };
    let key = id(("equaliser-band", i));
    let resp = ui.interact(key, grip, Sense::DRAG | Sense::WHEEL, info);
    let mut new = b.gain;
    if let Some(p) = resp.drag {
        new = ((1.0 - (p.y - track.y) / track.h) * 2.0 - 1.0) * MOST;
    }
    new += resp.wheel;
    if resp.focus_visible {
        for (key, step) in [(VK_UP, 1.0), (VK_DOWN, -1.0)] {
            if ui.take_key(key) {
                new += step;
            }
        }
    }
    b.gain = new.round().clamp(-MOST, MOST) + 0.0;
    let t = ui.spring(key, 0, (b.gain / MOST + 1.0) / 2.0, motion::FAST_EFFECTS).clamp(0.0, 1.0);
    ui.fill(track, 8.0, s.secondary_container);
    let (y, middle) = (track.bottom() - track.h * t, track.center().y);
    ui.fill(rect(track.x, y.min(middle), track.w, (y - middle).abs()), 2.0, s.primary);
    ui.fill(rect(track.x - 8.0, y - 2.0, track.w + 16.0, 4.0), 2.0, s.primary);
    if resp.focus_visible {
        ui.stroke(rect(track.x - 12.0, y - 6.0, track.w + 24.0, 12.0), 6.0, 2.0, s.secondary);
    }
}

fn fine(ui: &mut Ui, cx: &mut Cx, area: &mut Rect, tone: &mut Tone) {
    let s = ui.s;
    let mut row = area.cut_top(40.0);
    let open = cx.equaliser.fine;
    let label = if open { "Less" } else { "Fine tuning" };
    let w = ui.button_width(label, true);
    if ui.button(id("equaliser-fine"), row.cut_left(w), label, Some(Icon::TUNE), Emphasis::Plain).clicked {
        cx.equaliser.fine = !open;
        ui.redraw();
    }
    if !open {
        return;
    }
    area.cut_top(4.0);
    let names: Vec<String> = tone.bands.iter().map(|b| hertz(b.hertz)).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let now = cx.equaliser.band.min(names.len() - 1);
    if let Some(i) = ui.choice(id("equaliser-which"), area.cut_top(36.0), &names, now) {
        cx.equaliser.band = i;
    }
    area.cut_top(4.0);
    let mut line = |ui: &mut Ui, label: &str, shown: &str, t: f32| {
        let mut r = area.cut_top(LINE);
        let top = r.cut_top(24.0);
        ui.text(top, label, text::LABEL_LARGE, s.on_surface, Align::Start);
        ui.text(top, shown, text::LABEL_LARGE, s.primary, Align::End);
        ui.slider(id(("equaliser-fine", label)), rect(r.x, r.y + 4.0, r.w, 12.0), t, label, None)
    };
    let b = &mut tone.bands[now];
    // As far apart as they sound.
    let t = (b.hertz / 20.0).log(1000.0);
    if let Some(t) = line(ui, "Frequency", &hertz(b.hertz), t) {
        b.hertz = (20.0 * 1000f32.powf(t)).round();
    }
    let t = (b.q / 0.3).log(20.0);
    if let Some(t) = line(ui, "Narrowness", &format!("Q {:.2}", b.q), t) {
        b.q = 0.3 * 20f32.powf(t);
    }
    if let Some(t) = line(ui, "Loudness before it", &format!("{:.0} dB", tone.before), tone.before / 20.0 + 1.0) {
        tone.before = ((t - 1.0) * 20.0).round() + 0.0;
    }
    let mut r = area.cut_top(52.0);
    let guard = cx.config.equaliser.guard;
    let resp = ui.interact(id("equaliser-guard"), r, Sense::CLICK, Info::toggle(Role::Switch, "Prevent distortion", guard));
    ui.state_layer(&resp, r, shape::S, s.on_surface);
    ui.switch_visual(&resp, r.cut_right(60.0).centered(52.0, 32.0), guard);
    r.cut_top(6.0);
    ui.text(r.cut_top(20.0), "Prevent distortion", text::LABEL_LARGE, s.on_surface, Align::Start);
    ui.text(r.cut_top(18.0), "Quieter by as much as a band adds", text::BODY_SMALL, s.on_surface_variant, Align::Start);
    if resp.clicked {
        cx.config.equaliser.guard = !guard;
        cx.act(Action::ConfigChanged);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written() {
        let mut config = Equaliser::default();
        let mut tone = Tone { before: -2.0, ..Default::default() };
        tone.bands[0].gain = 6.0;
        config.devices.insert("a.{b}".into(), tone);
        assert!(curves(&config).is_none());
        config.on = true;
        let before = curves(&config).unwrap()[0].before;
        assert!((-8.2..=-8.0).contains(&before), "{before}");
        config.guard = false;
        assert_eq!(curves(&config).unwrap()[0].before, -2.0);
        assert_eq!([60.0, 230.0, 3600.0, 14_000.0].map(hertz), ["60 Hz", "230 Hz", "3.6 kHz", "14 kHz"]);
    }
}
