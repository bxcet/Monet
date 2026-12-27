//! The wallpaper page of the settings.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use monet_material::{Scheme, SchemeSpec, shape, text};
use monet_platform::desktop::Fit;
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, id, rect};

use super::{clock, draw_moving, paint, resolved, scene, slot_time, theme};
use crate::{
    app::spec,
    config::{ClockColor, Config, DEFAULT_SEED, DepthClock, FrontOf, Slot, Source, Style, Wallpaper, hex},
    cx::{Action, Cx},
    settings::{ACCENTS, ROW, group, heading, row, slider_row, swatch, switch_row},
    time,
};

/// Which source the page changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Edit {
    /// 0 for all displays, otherwise the number of one.
    pub display: usize,
    pub slot: usize,
}

/// What a dialog is to pick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pick {
    Picture,
    Video,
    Folder,
    Mask,
}

/// What the preview shows that has to be read from files.
#[derive(Clone, Debug, PartialEq)]
pub struct Key {
    pub still: PathBuf,
    pub fit: Fit,
    pub clock: DepthClock,
}

/// Size of the preview, and of the display that it stands for.
pub const PREVIEW: (f32, f32) = (640.0, 360.0);

impl Edit {
    /// The source that the page changes. A display of its own goes before the time of the day, and shows what all show until it
    /// has got its own.
    pub fn source<'a>(&self, w: &'a Wallpaper, monitors: &[String]) -> &'a Source {
        let own = self.display.checked_sub(1).and_then(|i| w.displays.get(monitors.get(i)?));
        let slot = w.schedule.get(self.slot.min(w.schedule.len().saturating_sub(1)));
        own.or(slot.map(|s| &s.source)).unwrap_or(&w.source)
    }

    pub fn set(&self, w: &mut Wallpaper, monitors: &[String], source: Source) {
        if let Some(id) = self.display.checked_sub(1).and_then(|i| monitors.get(i)) {
            w.displays.insert(id.clone(), source);
            return;
        }
        let slot = self.slot.min(w.schedule.len().saturating_sub(1));
        match w.schedule.get_mut(slot) {
            Some(slot) => slot.source = source,
            None => w.source = source,
        }
    }
}

const KINDS: [&str; 7] = ["Picture", "Folder", "Video", "Colour", "Gradient", "Generated", "Weather"];

fn kind_of(source: &Source) -> usize {
    match source {
        Source::Picture { .. } => 0,
        Source::Folder { .. } => 1,
        Source::Video { .. } => 2,
        Source::Color { .. } => 3,
        Source::Gradient { .. } => 4,
        Source::Scene { .. } => 5,
        Source::Weather { .. } | Source::Sky { .. } => 6,
    }
}

/// The colour that is kept when another kind is chosen.
fn color_of(source: &Source, usual: &str) -> String {
    match source {
        Source::Color { color } | Source::Scene { color, .. } | Source::Gradient { from: color, .. } => color.clone(),
        _ => usual.to_owned(),
    }
}

fn name_of(path: &Path, nothing: &str) -> String {
    path.file_name().map_or_else(|| nothing.to_owned(), |n| n.to_string_lossy().into_owned())
}

fn describe(source: &Source) -> String {
    match source {
        Source::Picture { path } => name_of(path, "No picture chosen"),
        Source::Video { path } => name_of(path, "No video chosen"),
        Source::Folder { path, .. } => format!("Everything in {}", name_of(path, "a folder")),
        Source::Color { color } => format!("Colour {color}"),
        Source::Gradient { from, to, .. } => format!("From {from} to {to}"),
        Source::Weather { .. } | Source::Sky { .. } => "The weather outside".into(),
        Source::Scene { style, .. } => Style::ALL.iter().find(|s| s.0 == *style).map_or("", |s| s.1).to_owned(),
    }
}

/// Returns the height that the page needs.
pub fn draw(ui: &mut Ui, cx: &mut Cx, area: Rect) -> f32 {
    if cx.wallpapers.paint.is_some() {
        return paint::draw(ui, cx, area);
    }
    let mut c = area;
    let ids: Vec<String> = cx.wallpapers.monitors.iter().map(|m| m.id.clone()).collect();
    cx.wallpapers.edit.display = cx.wallpapers.edit.display.min(ids.len());

    let mut rows = group(&mut c, 1, ROW);
    let about = "Turning this off brings back the wallpaper that you had before";
    switch_row(ui, &mut rows, Icon::WALLPAPER, "Let Monet choose the wallpaper", about, &mut cx.config.wallpaper.enabled);
    if let Some(error) = cx.wallpapers.error.clone().filter(|_| cx.config.wallpaper.enabled) {
        c.cut_top(8.0);
        let r = c.cut_top(48.0);
        ui.fill(r, shape::L, ui.s.error_container);
        ui.text(r.inset_xy(20.0, 0.0), &format!("Not shown: {error}"), text::BODY_MEDIUM, ui.s.on_error_container, Align::Start);
    }
    if !cx.config.wallpaper.enabled {
        return c.y - area.y + 24.0;
    }

    c.cut_top(16.0);
    let (w, h) = PREVIEW;
    let frame = c.cut_top(h);
    preview(ui, cx, frame.centered(w.min(frame.w), h), &ids);

    if ids.len() > 1 {
        heading(ui, &mut c, "Display");
        let numbers: Vec<String> = (1..=ids.len()).map(|n| format!("Display {n}")).collect();
        let names: Vec<&str> = std::iter::once("All").chain(numbers.iter().map(String::as_str)).collect();
        if let Some(i) = ui.choice(id("wall-display"), c.cut_top(48.0), &names, cx.wallpapers.edit.display) {
            cx.wallpapers.edit.display = i;
        }
        if let Some(own) = cx.wallpapers.edit.display.checked_sub(1).and_then(|i| ids.get(i)) {
            c.cut_top(8.0);
            let label = "Show the same as on the others";
            let width = ui.button_width(label, false);
            if ui.button(id("wall-same"), rect(c.x, c.y, width, 40.0), label, None, Emphasis::Tonal).clicked {
                cx.config.wallpaper.displays.remove(own);
                cx.wallpapers.edit.display = 0;
            }
            c.cut_top(40.0);
        }
    }

    if cx.wallpapers.edit.display == 0 {
        schedule(ui, cx, &mut c);
    }

    heading(ui, &mut c, "Show");
    let edit = cx.wallpapers.edit;
    let accent = cx.config.appearance.accent.clone();
    let mut fit = cx.config.wallpaper.fit;
    let mut asked = None;
    // Only what was changed is taken over. Looking at a display must not give it a wallpaper of its own.
    let before = edit.source(&cx.config.wallpaper, &ids);
    let mut after = before.clone();
    source(ui, &mut after, &mut fit, &accent, &mut asked, &mut cx.wallpapers.typed, &mut c);
    if after != *before {
        edit.set(&mut cx.config.wallpaper, &ids, after);
    }
    cx.config.wallpaper.fit = fit;
    if matches!(edit.source(&cx.config.wallpaper, &ids), Source::Weather { .. })
        && !(cx.config.weather.enabled && cx.config.location.is_some())
    {
        c.cut_top(12.0);
        let mut rows = group(&mut c, 1, ROW);
        let about = "Until it is on and has a place, in Weather on the left, Monet draws a clear sky";
        let r = row(ui, &mut rows, ROW);
        ui.row_content(r, Some(Icon::PARTLY_CLOUDY_DAY), "The weather is off", Some(about), ui.s.on_surface, ui.s.on_surface_variant);
    }
    if let Some(pick) = asked {
        cx.act(Action::PickForWallpaper(pick));
    }

    let kind = edit.source(&cx.config.wallpaper, &ids);
    let turn = cx.wallpapers.still_of(kind).filter(|_| matches!(kind, Source::Folder { .. }));
    let still = !matches!(kind, Source::Video { .. }) && !turn.as_ref().is_some_and(|t| t.1);
    let picture = match kind {
        Source::Picture { path } => Some(path.clone()),
        _ => turn.filter(|t| !t.1).map(|t| t.0),
    };
    desktop(ui, cx, &mut c, still, picture);
    c.y - area.y + 24.0
}

fn preview(ui: &mut Ui, cx: &mut Cx, r: Rect, ids: &[String]) {
    let now = time::now();
    let minute = i32::from(now.wHour) * 60 + i32::from(now.wMinute);
    let state = &cx.wallpapers;
    let source = resolved(state.edit.source(&cx.config.wallpaper, ids), minute, state.sun, state.outside);
    let (still, is_video) = match &source {
        Source::Picture { path } => (path.clone(), false),
        // Whichever has its turn, or the first picture.
        Source::Folder { .. } | Source::Video { .. } => cx.wallpapers.still_of(&source).unwrap_or_default(),
        _ => Default::default(),
    };
    let clock = cx.config.wallpaper.clock.clone();
    let clock_config = cx.config.clock.clone();
    ui.fill(r, shape::XL, ui.s.surface_container_highest);
    if still.as_os_str().is_empty() {
        let made = Scheme::new(theme(&source, spec(&cx.config, Some(DEFAULT_SEED))));
        ui.with_shape(r, shape::XL, |ui| {
            let mut on_it = |ui: &mut Ui| {
                if clock.enabled {
                    clock::draw(ui, r, &made, &clock, &clock_config, &now, None);
                }
            };
            draw_moving(ui, r, &made, &source, 0.0, Some(scene::Clock { draw: &mut on_it, behind: clock.depth }));
        });
        if clock.enabled {
            // The minutes go on.
            ui.wake_after(std::time::Duration::from_millis(60_050 - u64::from(now.wSecond) * 1000 - u64::from(now.wMilliseconds)));
        }
        return;
    }
    let mut wanted = DepthClock { x: 0.0, y: 0.0, size: 0.0, weight: 0.0, ..clock.clone() };
    if is_video {
        (wanted.depth, wanted.blur) = (false, 0.0);
    }
    let key = Key { still, fit: cx.config.wallpaper.fit, clock: wanted };
    if cx.wallpapers.asked.as_ref() != Some(&key) {
        cx.wallpapers.asked = Some(key.clone());
        cx.act(Action::PreviewWallpaper(key));
    }
    // The old one stays until the new one is there.
    let Some(layers) = &cx.wallpapers.preview else { return };
    ui.with_shape(r, shape::XL, |ui| {
        if let Some(back) = &layers.back {
            back.draw(ui, r);
        }
        if clock.enabled {
            clock::draw(ui, r, &layers.scheme, &clock, &clock_config, &now, layers.front.as_ref().map(|f| (f, r)));
        }
    });
}

fn sun_text(at: &str, sun: (i32, i32)) -> String {
    let time = slot_time(at, sun).map_or_else(|| "?".into(), |m| format!("{:02}:{:02}", m.rem_euclid(1440) / 60, m.rem_euclid(1440) % 60));
    match at {
        "sunrise" => format!("From sunrise, {time}"),
        "sunset" => format!("From sunset, {time}"),
        _ => format!("From {time}"),
    }
}

fn schedule(ui: &mut Ui, cx: &mut Cx, c: &mut Rect) {
    let sun = cx.wallpapers.sun;
    let known = cx.config.location.is_some();
    let Cx { config: Config { wallpaper: w, .. }, wallpapers, .. } = cx;
    heading(ui, c, "Time of the day");
    let count = w.schedule.len();
    let mut rows = group(c, 1 + count, ROW * (1 + count) as f32);
    let mut on = count > 0;
    let about = if known {
        "Sunrise and sunset are those of your place"
    } else {
        "Without a place in the weather settings, the sun rises at 7 and sets at 19"
    };
    if switch_row(ui, &mut rows, Icon::SCHEDULE, "Change during the day", about, &mut on) {
        if on {
            let night = Source::Scene { style: Style::Waves, color: color_of(&w.source, "#4c6fd8"), number: 3 };
            w.schedule = vec![Slot { at: "sunrise".into(), source: w.source.clone() }, Slot { at: "sunset".into(), source: night }];
        } else {
            // What was edited last is what one sees.
            w.source = wallpapers.edit.source(w, &[]).clone();
            w.schedule.clear();
        }
        wallpapers.edit.slot = 0;
        return;
    }
    if count == 0 {
        return;
    }
    wallpapers.edit.slot = wallpapers.edit.slot.min(count - 1);
    let mut gone = None;
    for (i, slot) in w.schedule.iter().enumerate() {
        let chosen = wallpapers.edit.slot == i;
        let r = row(ui, &mut rows, ROW);
        let title = sun_text(&slot.at, sun);
        let resp = ui.interact(id(("wall-slot", i)), r, Sense::CLICK, Info::toggle(Role::RadioButton, &title, chosen));
        if chosen {
            ui.fill(r.inset(4.0), shape::M, ui.s.secondary_container);
        }
        ui.state_layer(&resp, r, shape::M, ui.s.on_surface);
        let icon = match &*slot.at {
            "sunrise" => Icon::SUNNY,
            "sunset" => Icon::DARK_MODE,
            _ => Icon::SCHEDULE,
        };
        let mut inner = r;
        let remove = inner.cut_right(64.0).centered(40.0, 40.0);
        ui.row_content(inner, Some(icon), &title, Some(&describe(&slot.source)), ui.s.on_surface, ui.s.on_surface_variant);
        if count > 1
            && ui.icon_button(id(("wall-slot-x", i)), remove, Icon::CLOSE, &format!("Remove: {title}"), Emphasis::Plain, None).clicked
        {
            gone = Some(i);
        } else if resp.clicked {
            wallpapers.edit.slot = i;
            ui.redraw();
        }
    }
    if let Some(i) = gone {
        w.schedule.remove(i);
        wallpapers.edit.slot = 0;
        // The next row is under the mouse now.
        ui.ignore_presses(std::time::Duration::from_millis(crate::app::double_click_time()));
        return;
    }
    c.cut_top(8.0);
    let label = "Add a time";
    let width = ui.button_width(label, true);
    if ui.button(id("wall-slot-add"), rect(c.x, c.y, width, 40.0), label, Some(Icon::ADD), Emphasis::Tonal).clicked && count < 8 {
        w.schedule.push(Slot { at: "12:00".into(), source: w.schedule[wallpapers.edit.slot].source.clone() });
        wallpapers.edit.slot = count;
    }
    c.cut_top(48.0);
    let Some(slot) = w.schedule.get_mut(wallpapers.edit.slot) else { return };
    let chosen = ["sunrise", "sunset"].iter().position(|s| *s == slot.at).unwrap_or(2);
    if let Some(i) = ui.choice(id("wall-slot-at"), c.cut_top(48.0), &["Sunrise", "Sunset", "A time"], chosen) {
        slot.at = ["sunrise", "sunset", "12:00"][i].into();
    }
    if chosen == 2 {
        c.cut_top(8.0);
        let mut minutes = slot_time(&slot.at, sun).unwrap_or(720) as f32;
        let mut rows = group(c, 1, 84.0);
        let show = |v: f32| format!("{:02}:{:02}", v as i32 / 60, v as i32 % 60);
        if slider_row(ui, &mut rows, Icon::SCHEDULE, "Begins at", &mut minutes, (0.0, 1425.0), 15.0, show) {
            slot.at = show(minutes);
        }
    }
}

/// A row of colours, and a field for any other.
fn colors(ui: &mut Ui, typed: &mut HashMap<&'static str, String>, title: &'static str, value: &mut String, c: &mut Rect) {
    c.cut_top(8.0);
    ui.text(c.cut_top(28.0), title, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start);
    let mut line = c.cut_top(56.0);
    let field = line.cut_right(124.0).centered(112.0, 44.0);
    let cell = (line.w / ACCENTS.len() as f32).min(52.0);
    let field_id = id(("wall-hex", title));
    // The words in the field are taken over when they are a colour.
    let words = typed.entry(title).or_default();
    if !ui.is_focused(field_id) {
        words.clone_from(value);
    }
    let now = hex(words);
    for (color, name) in ACCENTS {
        if swatch(ui, title, line.cut_left(cell), color, name, now == Some(color)) {
            *value = format!("#{color:06x}");
            words.clone_from(value);
        }
    }
    ui.fill(field, shape::FULL, ui.s.surface_container_highest);
    if now.is_none() {
        ui.stroke(field, shape::FULL, 2.0, ui.s.error);
    }
    if ui.edit(field_id, field.inset_xy(16.0, 0.0), words, "#rrggbb", text::BODY_LARGE)
        && let Some(color) = hex(words)
    {
        *value = format!("#{color:06x}");
    }
}

/// A row with a file and a button to choose another one.
fn file_row(ui: &mut Ui, rows: &mut crate::settings::Rows, icon: Icon, title: &str, about: &str, button: &str) -> bool {
    let mut r = row(ui, rows, ROW);
    let width = ui.button_width(button, false);
    let at = r.cut_right(width + 16.0);
    let at = rect(at.x, at.center().y - 20.0, width, 40.0);
    ui.row_content(r, Some(icon), title, Some(about), ui.s.on_surface, ui.s.on_surface_variant);
    ui.button(id(("wall-file", title)), at, button, None, Emphasis::Tonal).clicked
}

fn another(ui: &mut Ui, number: &mut u32, c: &mut Rect) {
    let label = "Make another one";
    let width = ui.button_width(label, true);
    if ui.button(id("wall-again"), rect(c.x, c.y, width, 40.0), label, Some(Icon::AUTO_AWESOME), Emphasis::Tonal).clicked {
        *number = number.wrapping_add(1);
    }
    c.cut_top(40.0);
}

fn source(
    ui: &mut Ui,
    source: &mut Source,
    fit: &mut Fit,
    accent: &str,
    asked: &mut Option<Pick>,
    typed: &mut HashMap<&'static str, String>,
    c: &mut Rect,
) {
    let kind = kind_of(source);
    if let Some(i) = ui.choice(id("wall-kind"), c.cut_top(48.0), &KINDS, kind) {
        let color = color_of(source, accent);
        let path = match source {
            Source::Picture { path } => path.clone(),
            _ => PathBuf::new(),
        };
        match i {
            // Nothing to show before one is chosen, so the old one stays until then.
            0 if path.as_os_str().is_empty() => *asked = Some(Pick::Picture),
            1 => *asked = Some(Pick::Folder),
            2 => *asked = Some(Pick::Video),
            3 => *source = Source::Color { color },
            4 => *source = Source::Gradient { from: color, to: "#101828".into(), turns: 0.0 },
            5 => *source = Source::Scene { style: Style::Shapes, color, number: 1 },
            _ => *source = Source::Weather { number: 1 },
        }
        return;
    }
    c.cut_top(12.0);
    match source {
        Source::Picture { path } => {
            let mut rows = group(c, 1, ROW);
            if file_row(ui, &mut rows, Icon::IMAGE, "Picture", &path.to_string_lossy(), "Choose") {
                *asked = Some(Pick::Picture);
            }
        }
        Source::Video { path } => {
            let mut rows = group(c, 1, ROW);
            if file_row(ui, &mut rows, Icon::MOVIE, "Video", &path.to_string_lossy(), "Choose") {
                *asked = Some(Pick::Video);
            }
            c.cut_top(8.0);
            let about = "Plays without sound, and only while the desktop can be seen. Uses more power";
            ui.text(c.cut_top(24.0), about, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start);
        }
        Source::Weather { number } | Source::Sky { number, .. } => {
            let about = "A landscape under the sky that is outside now, by day, at dusk and at night";
            ui.text(c.cut_top(24.0), about, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start);
            c.cut_top(8.0);
            another(ui, number, c);
        }
        Source::Folder { path, minutes, shuffle, skip } => {
            let mut rows = group(c, 3, 2.0 * ROW + 84.0);
            if file_row(ui, &mut rows, Icon::FOLDER, "Folder", &path.to_string_lossy(), "Choose") {
                *asked = Some(Pick::Folder);
            }
            // The steps get longer, because nobody needs to choose between 200 and 201 minutes.
            const STEPS: [u32; 12] = [1, 5, 10, 15, 30, 60, 120, 180, 360, 720, 1440, 10_080];
            let mut step = STEPS.iter().position(|s| *s >= *minutes).unwrap_or(STEPS.len() - 1) as f32;
            let show = |v: f32| match STEPS[(v as usize).min(STEPS.len() - 1)] {
                1 => "Every minute".into(),
                m @ 2..60 => format!("Every {m} minutes"),
                60 => "Every hour".into(),
                m @ 61..1440 => format!("Every {} hours", m / 60),
                1440 => "Every day".into(),
                _ => "Every week".to_owned(),
            };
            if slider_row(ui, &mut rows, Icon::SCHEDULE, "Change", &mut step, (0.0, 11.0), 1.0, show) {
                *minutes = STEPS[step as usize];
            }
            switch_row(ui, &mut rows, Icon::SHUFFLE, "Shuffle", "Everything once before something comes again", shuffle);
            c.cut_top(8.0);
            let label = "Next one now";
            let width = ui.button_width(label, true);
            if ui.button(id("wall-next"), rect(c.x, c.y, width, 40.0), label, Some(Icon::SKIP_NEXT), Emphasis::Tonal).clicked {
                *skip = skip.wrapping_add(1);
            }
            c.cut_top(40.0);
        }
        Source::Color { color } => colors(ui, typed, "Colour", color, c),
        Source::Gradient { from, to, turns } => {
            colors(ui, typed, "From", from, c);
            colors(ui, typed, "To", to, c);
            c.cut_top(8.0);
            let mut rows = group(c, 1, 84.0);
            let mut degrees = turns.rem_euclid(1.0) * 360.0;
            if slider_row(ui, &mut rows, Icon::REFRESH, "Direction", &mut degrees, (0.0, 345.0), 15.0, |v| format!("{v:.0}°")) {
                *turns = degrees / 360.0;
            }
        }
        Source::Scene { style, color, number } => {
            let cards = c.cut_top(104.0);
            let width = (cards.w - 8.0 * (Style::ALL.len() - 1) as f32) / Style::ALL.len() as f32;
            let look = Scheme::new(SchemeSpec {
                seed: hex(color).unwrap_or(DEFAULT_SEED),
                variant: monet_material::Variant::TonalSpot,
                dark: ui.s.dark,
                contrast: 0.0,
                oled: false,
            });
            for (i, (other, name)) in Style::ALL.into_iter().enumerate() {
                let r = rect(cards.x + i as f32 * (width + 8.0), cards.y, width, 100.0);
                let on = other == *style;
                let resp = ui.interact(id(("wall-style", name)), r, Sense::CLICK, Info::toggle(Role::RadioButton, name, on));
                let picture = rect(r.x + 4.0, r.y + 4.0, r.w - 8.0, 68.0);
                ui.fill(r, shape::L, if on { ui.s.primary } else { ui.s.surface_container_highest });
                ui.with_shape(picture, shape::M, |ui| scene::draw(ui, picture, &look, other, *number, 0.0, None));
                ui.state_layer(&resp, r, shape::L, ui.s.on_surface);
                let ink = if on { ui.s.on_primary } else { ui.s.on_surface };
                ui.text(rect(r.x, r.y + 74.0, r.w, 24.0), name, text::LABEL_MEDIUM, ink, Align::Center);
                if resp.clicked {
                    *style = other;
                }
            }
            colors(ui, typed, "Colour", color, c);
            c.cut_top(8.0);
            another(ui, number, c);
        }
    }
    if matches!(source, Source::Picture { .. } | Source::Video { .. } | Source::Folder { .. }) {
        c.cut_top(12.0);
        const FITS: [(Fit, &str); 6] = [
            (Fit::Fill, "Fill"),
            (Fit::Fit, "Fit"),
            (Fit::Stretch, "Stretch"),
            (Fit::Center, "Centre"),
            (Fit::Tile, "Tile"),
            (Fit::Span, "Span"),
        ];
        let chosen = FITS.iter().position(|f| f.0 == *fit).unwrap_or(0);
        if let Some(i) = ui.choice(id("wall-fit"), c.cut_top(48.0), &FITS.map(|f| f.1), chosen) {
            *fit = FITS[i].0;
        }
    }
}

/// What a process of its own draws: movement and the clock. Only what stands still can have a front, and only
/// that of a `picture` can be painted.
fn desktop(ui: &mut Ui, cx: &mut Cx, c: &mut Rect, still: bool, picture: Option<PathBuf>) {
    heading(ui, c, "On the desktop");
    let w = &mut cx.config.wallpaper;
    let clock = &mut w.clock;
    let mut rows = group(c, 3, 3.0 * ROW);
    let about = "Slowly, and only while the desktop can be seen. Uses more power";
    switch_row(ui, &mut rows, Icon::ANIMATION, "Generated pictures move", about, &mut w.motion);
    let about = "Pictures move a little with the mouse while it is on the desktop";
    switch_row(ui, &mut rows, Icon::SWAP_HORIZ, "Follow the mouse", about, &mut w.parallax);
    switch_row(ui, &mut rows, Icon::SCHEDULE, "Large clock", "On Windows 11 24H2 and later", &mut clock.enabled);
    let percent = |v: f32| format!("{:.0} %", v * 100.0);
    if clock.enabled {
        clock_rows(ui, clock, c);
    }
    let on_clock = clock.enabled;
    if !still || !(on_clock || cx.config.desktop.depth) {
        return;
    }
    heading(ui, c, "Depth");
    let own = !clock.mask.as_os_str().is_empty();
    let picture = picture.filter(|p| !p.as_os_str().is_empty());
    const FRONTS: [(FrontOf, &str); 2] = [(FrontOf::Sky, "All but the sky"), (FrontOf::Things, "People and things")];
    let chosen = usize::from(clock.front == FrontOf::Things);
    if let Some(i) = ui.choice(id("wall-front"), c.cut_top(48.0), &FRONTS.map(|f| f.1), chosen) {
        clock.front = FRONTS[i].0;
    }
    c.cut_top(8.0);
    let by_sky = clock.front == FrontOf::Sky;
    let (low, high) = (1 + usize::from(on_clock) + usize::from(picture.is_some()), 2 * usize::from(on_clock) + usize::from(by_sky));
    let mut rows = group(c, low + high, low as f32 * ROW + high as f32 * 84.0);
    if on_clock {
        let about = "What is found hides a part of the clock";
        switch_row(ui, &mut rows, Icon::VIEW_AGENDA, "Behind the front of the picture", about, &mut clock.depth);
    }
    if by_sky {
        slider_row(ui, &mut rows, Icon::CONTRAST, "How different the sky may be", &mut clock.tolerance, (0.0, 1.0), 0.05, percent);
    }
    if let Some(picture) = picture {
        let about = "Where Monet is wrong. It is kept for this picture";
        if file_row(ui, &mut rows, Icon::EDIT, "Paint the front yourself", about, "Paint") {
            cx.actions.push(Action::PaintMask(picture, false));
        }
    }
    let about = if own {
        clock.mask.to_string_lossy().into_owned()
    } else {
        "A picture in which only the front is not transparent, or white".into()
    };
    if file_row(ui, &mut rows, Icon::FORMAT_PAINT, "Own mask from a file", &about, if own { "Remove" } else { "Choose" }) {
        if own {
            clock.mask = PathBuf::new();
        } else {
            cx.actions.push(Action::PickForWallpaper(Pick::Mask));
        }
    }
    if on_clock {
        slider_row(ui, &mut rows, Icon::HUMIDITY_PERCENTAGE, "Soften the picture", &mut clock.blur, (0.0, 1.0), 0.05, percent);
        slider_row(ui, &mut rows, Icon::CONTRAST, "Shadow on the clock", &mut clock.separation, (0.0, 1.0), 0.05, percent);
    }
}

fn clock_rows(ui: &mut Ui, clock: &mut DepthClock, c: &mut Rect) {
    let percent = |v: f32| format!("{:.0} %", v * 100.0);
    c.cut_top(12.0);
    if let Some(i) = ui.choice(id("wall-clock-lines"), c.cut_top(48.0), &["One line", "Hours above minutes"], usize::from(clock.stacked)) {
        clock.stacked = i == 1;
    }
    c.cut_top(8.0);
    const COLORS: [(ClockColor, &str); 5] = [
        (ClockColor::Primary, "Primary"),
        (ClockColor::Secondary, "Secondary"),
        (ClockColor::Tertiary, "Tertiary"),
        (ClockColor::Light, "Light"),
        (ClockColor::Dark, "Dark"),
    ];
    let chosen = COLORS.iter().position(|f| f.0 == clock.color).unwrap_or(0);
    if let Some(i) = ui.choice(id("wall-clock-color"), c.cut_top(48.0), &COLORS.map(|f| f.1), chosen) {
        clock.color = COLORS[i].0;
    }
    c.cut_top(8.0);
    let mut rows = group(c, 4, 4.0 * 84.0);
    slider_row(ui, &mut rows, Icon::SWAP_HORIZ, "From left to right", &mut clock.x, (0.1, 0.9), 0.01, percent);
    slider_row(ui, &mut rows, Icon::SORT, "From top to bottom", &mut clock.y, (0.1, 0.9), 0.01, percent);
    slider_row(ui, &mut rows, Icon::OPEN_IN_FULL, "Size", &mut clock.size, (0.05, 0.6), 0.01, percent);
    slider_row(ui, &mut rows, Icon::TEXT_FIELDS, "Weight", &mut clock.weight, (100.0, 800.0), 50.0, |v| format!("{v:.0}"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_changes_the_right_source() {
        let color = |c: &str| Source::Color { color: c.into() };
        let ids = ["one".to_owned(), "two".to_owned()];
        let mut w = Wallpaper { source: color("usual"), ..Default::default() };
        let edit = |display, slot| Edit { display, slot };
        assert_eq!(*edit(0, 3).source(&w, &ids), color("usual"));
        w.schedule = vec![Slot { at: "sunrise".into(), source: color("day") }, Slot { at: "sunset".into(), source: color("night") }];
        assert_eq!((edit(0, 1).source(&w, &ids), edit(0, 9).source(&w, &ids)), (&color("night"), &color("night")));
        // Looking at a display gives it nothing. Changing does.
        assert_eq!((edit(2, 0).source(&w, &ids), w.displays.len()), (&color("day"), 0));
        edit(2, 0).set(&mut w, &ids, color("own"));
        edit(0, 1).set(&mut w, &ids, color("late"));
        assert_eq!((edit(2, 0).source(&w, &ids), edit(1, 1).source(&w, &ids)), (&color("own"), &color("late")));
        assert_eq!((w.source.clone(), w.displays.keys().collect::<Vec<_>>()), (color("usual"), vec![&ids[1]]));
        assert_eq!((sun_text("sunset", (420, 1145)), sun_text("9:05", (0, 0))), ("From sunset, 19:05".into(), "From 09:05".into()));
    }
}
