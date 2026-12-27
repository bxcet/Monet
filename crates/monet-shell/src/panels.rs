//! Panels that open from the taskbar, except Start: menu, volume, calendar, now playing.

use std::time::Duration;

use monet_material::{Color, motion, shape, text};
use monet_media::now_playing::{Command, Repeat, Status};
use monet_platform::icons::IconSource;
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, id, rect};
use windows::Win32::{
    Foundation::SYSTEMTIME,
    UI::Input::KeyboardAndMouse::{VK_DOWN, VK_LEFT, VK_RIGHT, VK_SPACE, VK_UP},
};

use crate::{
    bar::volume_icon,
    cx::{Action, Cx, Menu, duration_text},
    equaliser, time,
};

const PAD: f32 = 20.0;
const MENU_ROW: f32 = 40.0;

pub fn menu_size(menu: &Menu) -> (f32, f32) {
    let rows: usize = menu.iter().map(Vec::len).sum();
    (268.0, rows as f32 * MENU_ROW + menu.len().saturating_sub(1) as f32 * 9.0 + 16.0)
}

/// Draws a menu in `r` and returns whether an item was chosen. The caller draws the container.
pub fn menu(ui: &mut Ui, cx: &mut Cx, menu: &Menu, r: Rect) -> bool {
    let mut chosen = false;
    let mut area = r.inset(8.0);
    for (g, group) in menu.iter().enumerate() {
        if g > 0 {
            let line = area.cut_top(9.0);
            ui.fill(line.centered(line.w - 16.0, 1.0), 0.0, ui.s.outline_variant);
        }
        for (i, entry) in group.iter().enumerate() {
            let row = area.cut_top(MENU_ROW);
            let info = Info { role: Role::MenuItem, label: &entry.label, toggled: None, value: None };
            let resp = ui.interact(id(("menu", g, i)), row, Sense::CLICK, info);
            ui.state_layer(&resp, row, shape::M, ui.s.on_surface);
            let mut inner = row.inset_xy(12.0, 0.0);
            ui.icon(inner.cut_left(20.0), entry.icon, 20.0, 1.0, ui.s.on_surface_variant);
            inner.cut_left(12.0);
            ui.text(inner, &entry.label, text::LABEL_LARGE, ui.s.on_surface, Align::Start);
            if resp.clicked {
                cx.act(entry.action.clone());
                chosen = true;
            }
        }
    }
    // Arrow keys do what Tab does, as in every menu.
    for (key, back) in [(VK_DOWN, false), (VK_UP, true)] {
        if ui.take_key(key) {
            ui.focus_next(back);
        }
    }
    chosen
}

// ---- volume --------------------------------------------------------------------------------

const APP_ROW: f32 = 56.0;
const OUTPUT_ROW: f32 = 52.0;

pub fn volume_size(cx: &Cx) -> (f32, f32) {
    let s = &cx.sound;
    if s.device.is_none() {
        return (384.0, 220.0);
    }
    let apps = if s.apps.is_empty() { 0.0 } else { 40.0 + s.apps.len().min(6) as f32 * APP_ROW };
    let outputs = if s.outputs.len() > 1 { 40.0 + s.outputs.len().min(5) as f32 * (OUTPUT_ROW + 2.0) } else { 0.0 };
    let lists = if cx.equaliser.open { 0.0 } else { apps + outputs };
    (384.0, 2.0 * PAD + 44.0 + 72.0 + lists + equaliser::height(cx) + 52.0)
}

pub fn volume(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let s = ui.s;
    let sound = cx.sound.clone();
    let mut area = r.inset(PAD);
    let Some(device) = &sound.device else {
        empty(ui, area, Icon::NO_SOUND, "No audio device", "Connect speakers or headphones to control sound here.");
        return;
    };
    let mut head = area.cut_top(44.0);
    let mute = head.cut_right(40.0);
    let button = ui.icon_button(
        id("mute"),
        mute.centered(40.0, 40.0),
        Icon::VOLUME_OFF,
        if sound.muted { "Unmute" } else { "Mute" },
        Emphasis::Tonal,
        Some(sound.muted),
    );
    if button.clicked {
        cx.audio.set_muted(!sound.muted);
    }
    ui.text(rect(head.x, head.y - 2.0, head.w - 8.0, 26.0), "Sound", text::TITLE_LARGE, s.on_surface, Align::Start);
    ui.text(rect(head.x, head.y + 24.0, head.w - 8.0, 20.0), &device.name, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);

    let mut row = area.cut_top(72.0);
    row.cut_top(18.0);
    let mut track = rect(row.x, row.y, row.w, 44.0);
    let number = track.cut_right(48.0);
    let icon = volume_icon(sound.volume, sound.muted);
    if let Some(v) = ui.slider(id("master"), track, sound.volume, "Volume", Some(icon)) {
        cx.audio.set_volume(v);
    }
    ui.text(number, &format!("{:.0}", sound.volume * 100.0), text::TITLE_MEDIUM, s.on_surface, Align::End);

    // It takes the place of the lists, which a low display would have no room for.
    let lists = !cx.equaliser.open;
    if lists && !sound.apps.is_empty() {
        heading(ui, area.cut_top(40.0), "Apps");
        for app in sound.apps.iter().take(6) {
            let mut row = area.cut_top(APP_ROW);
            let icon = row.cut_left(40.0).centered(28.0, 28.0);
            match &app.exe {
                Some(exe) if !app.is_system_sounds => cx.draw_icon(ui, &IconSource::Path(exe.clone()), icon),
                _ => ui.icon(icon, Icon::NOTIFICATIONS, 24.0, 1.0, s.on_surface_variant),
            }
            row.cut_left(8.0);
            let mute = row.cut_right(40.0).centered(36.0, 36.0);
            let label = format!("Mute {}", app.name);
            let icon = volume_icon(app.volume, app.muted);
            if ui.icon_button(id(("mute", &app.id)), mute, icon, &label, Emphasis::Plain, None).clicked {
                cx.audio.set_app_muted(&app.id, !app.muted);
            }
            row.cut_right(8.0);
            ui.text(rect(row.x, row.y + 4.0, row.w, 20.0), &app.name, text::LABEL_LARGE, s.on_surface, Align::Start);
            let track = rect(row.x, row.y + 30.0, row.w, 12.0);
            let dim = if app.muted { 0.5 } else { 1.0 };
            let change = ui.with_alpha(dim, |ui| ui.slider(id(("app", &app.id)), track, app.volume, &app.name, None));
            if let Some(v) = change {
                cx.audio.set_app_volume(&app.id, v);
            }
        }
    }
    if lists && sound.outputs.len() > 1 {
        heading(ui, area.cut_top(40.0), "Output");
        let outputs = &sound.outputs[..sound.outputs.len().min(5)];
        for (i, out) in outputs.iter().enumerate() {
            let row = area.cut_top(OUTPUT_ROW);
            area.cut_top(2.0);
            let resp = ui.interact(id(("output", &out.id)), row, Sense::CLICK, Info::toggle(Role::RadioButton, &out.name, out.is_default));
            let corners = Ui::group_shape(i, outputs.len());
            let on = ui.spring(resp.id, 0, f32::from(u8::from(out.is_default)), motion::DEFAULT_EFFECTS);
            ui.fill(row, corners, s.surface_container_highest.lerp(s.secondary_container, on));
            let color = s.on_surface.lerp(s.on_secondary_container, on);
            ui.state_layer(&resp, row, corners, color);
            let mut inner = row.inset_xy(16.0, 0.0);
            let kind = if out.name.to_lowercase().contains("headphone") || out.name.to_lowercase().contains("headset") {
                Icon::HEADPHONES
            } else {
                Icon::SPEAKER
            };
            ui.icon(inner.cut_left(22.0), kind, 22.0, on, color);
            inner.cut_left(14.0);
            if out.is_default {
                ui.icon(inner.cut_right(22.0), Icon::CHECK, 20.0, 1.0, color);
                inner.cut_right(8.0);
            }
            ui.text(inner, &out.name, text::BODY_MEDIUM, color, Align::Start);
            if resp.clicked && !out.is_default {
                cx.audio.set_default_output(&out.id);
            }
        }
    }
    equaliser::draw(ui, cx, &mut area, &device.id);
    let foot = area.cut_bottom(40.0);
    let label = "Sound settings";
    let w = ui.button_width(label, true);
    if ui.button(id("sound-settings"), rect(foot.right() - w, foot.y, w, 40.0), label, Some(Icon::SETTINGS), Emphasis::Tonal).clicked {
        cx.act(Action::Open("ms-settings:sound".into()));
        cx.act(Action::ClosePanel);
    }
}

fn heading(ui: &mut Ui, r: Rect, label: &str) {
    ui.text(rect(r.x + 4.0, r.y + 8.0, r.w, r.h - 8.0), label, text::TITLE_SMALL, ui.s.primary, Align::Start);
}

/// Material empty state: a shape with an icon, a title and one line of help.
pub fn empty(ui: &mut Ui, r: Rect, icon: Icon, title: &str, help: &str) {
    let block = r.centered(r.w, 156.0);
    let badge = rect(block.x, block.y, block.w, 72.0).centered(72.0, 72.0);
    ui.fill(badge, 28.0, ui.s.secondary_container);
    ui.icon(badge, icon, 32.0, 1.0, ui.s.on_secondary_container);
    ui.text(rect(block.x, block.y + 88.0, block.w, 28.0), title, text::TITLE_MEDIUM, ui.s.on_surface, Align::Center);
    ui.paragraph(rect(block.x, block.y + 116.0, block.w, 40.0), help, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Center, 2);
}

// ---- tray ----------------------------------------------------------------------------------

const TRAY_COLUMNS: usize = 6;
const TRAY_CELL: f32 = 48.0;

/// Tray icon that is dragged between the two groups.
#[derive(Default)]
pub struct TrayState {
    drag: Option<u64>,
}

pub fn tray_size(cx: &Cx) -> (f32, f32) {
    let pinned = cx.tray.iter().filter(|i| cx.is_tray_pinned(i)).count();
    let rows = |n: usize| n.div_ceil(TRAY_COLUMNS).max(1) as f32 * TRAY_CELL;
    let width = TRAY_COLUMNS as f32 * TRAY_CELL + 2.0 * PAD;
    (width, 2.0 * PAD + 28.0 + 2.0 * 36.0 + rows(cx.tray.len() - pinned) + rows(pinned) + 24.0)
}

pub fn tray(ui: &mut Ui, cx: &mut Cx, state: &mut TrayState, r: Rect) {
    let s = ui.s;
    let mut area = r.inset(PAD);
    let title = area.cut_top(28.0);
    let icons = cx.tray.clone();
    let (pinned, hidden): (Vec<_>, Vec<_>) = icons.iter().cloned().partition(|i| cx.is_tray_pinned(i));
    let pointer = ui.pointer();
    let mut hovered = None;
    let mut groups = Vec::new();
    for (label, list) in [("In this panel", &hidden), ("Always on the taskbar", &pinned)] {
        let head = area.cut_top(36.0);
        ui.text(rect(head.x + 4.0, head.y + 10.0, head.w, 24.0), label, text::TITLE_SMALL, s.primary, Align::Start);
        let block = area.cut_top(list.len().div_ceil(TRAY_COLUMNS).max(1) as f32 * TRAY_CELL + 6.0);
        area.cut_top(4.0);
        let over = state.drag.is_some() && pointer.is_some_and(|p| block.contains(p));
        let t = ui.spring(id(("tray-group", label)), 0, f32::from(u8::from(over)), motion::DEFAULT_EFFECTS);
        ui.fill(block, shape::L_INCREASED, s.surface_container_highest.alpha(0.55).lerp(s.primary_container, t));
        if list.is_empty() {
            ui.text(block, "Drag icons here", text::BODY_MEDIUM, s.on_surface_variant, Align::Center);
        }
        for (i, icon) in list.iter().enumerate() {
            if state.drag == Some(icon.id) {
                continue;
            }
            let slot = rect(
                block.x + (i % TRAY_COLUMNS) as f32 * TRAY_CELL,
                block.y + 3.0 + (i / TRAY_COLUMNS) as f32 * TRAY_CELL,
                TRAY_CELL,
                TRAY_CELL,
            );
            let cell = slot.inset(4.0);
            let resp = cx.tray_icon(ui, icon, cell);
            if resp.hovered || resp.focus_visible {
                hovered = Some(icon.clone());
            }
            // A drag starts once the pointer leaves the icon, so that a click stays a click.
            if let Some(p) = resp.drag
                && !cell.contains(p)
            {
                state.drag = Some(icon.id);
                ui.redraw();
            }
        }
        groups.push(block);
    }
    let name =
        hovered.map_or_else(|| "Tray icons".to_owned(), |i| if i.tooltip.is_empty() { i.app } else { i.tooltip.replace('\n', " · ") });
    ui.text(title, &name, text::TITLE_MEDIUM, s.on_surface, Align::Start);

    if let Some(id) = state.drag {
        let dragged = icons.iter().find(|i| i.id == id);
        if let (Some(icon), Some(p), true) = (dragged, pointer, ui.is_holding()) {
            let size = TRAY_CELL - 8.0;
            let cell = rect(p.x - size / 2.0, p.y - size / 2.0, size, size);
            ui.shadow(cell, shape::M, 0.8);
            ui.fill(cell, shape::M, s.secondary_container);
            let resp = cx.tray_icon(ui, icon, cell);
            if resp.released {
                // The release over the dragged icon counts as a click on it, which is not meant.
                cx.actions.retain(|a| !matches!(a, Action::Tray(..)));
                let pins = &mut cx.config.taskbar.tray_pinned;
                let to = groups.iter().position(|g| g.contains(p));
                if let Some(to) = to {
                    pins.retain(|a| *a != icon.app);
                    if to == 1 {
                        pins.push(icon.app.clone());
                    }
                    cx.act(Action::ConfigChanged);
                }
                state.drag = None;
                ui.redraw();
            }
        } else {
            state.drag = None;
            ui.redraw();
        }
    }
}

// ---- calendar ------------------------------------------------------------------------------

/// Months away from today.
#[derive(Default)]
pub struct CalendarState {
    offset: i32,
}

pub const CALENDAR_SIZE: (f32, f32) = (360.0, 456.0);

pub fn calendar(ui: &mut Ui, cx: &mut Cx, state: &mut CalendarState, r: Rect) {
    let s = ui.s;
    let now = time::now();
    let mut area = r.inset(PAD);
    let big = time::time_text(&now, &cx.config.clock);
    ui.text(area.cut_top(56.0), &big, text::DISPLAY_MEDIUM.emphasized(), s.primary, Align::Start);
    ui.text(area.cut_top(24.0), &time::date_text(&now, "dddd, d MMMM"), text::TITLE_MEDIUM, s.on_surface_variant, Align::Start);
    area.cut_top(16.0);
    ui.fill(area, shape::XL, s.surface_container_highest);
    month(ui, state, area.inset(12.0), &now);
    let ms = if cx.config.clock.seconds { 1000 - u64::from(now.wMilliseconds) } else { (60 - u64::from(now.wSecond)) * 1000 };
    ui.wake_after(Duration::from_millis(ms + 5));
}

/// One month, with buttons to the others.
pub fn month(ui: &mut Ui, state: &mut CalendarState, mut area: Rect, now: &SYSTEMTIME) {
    let s = ui.s;
    let now = *now;
    let mut head = area.cut_top(44.0);
    let next = head.cut_right(40.0).centered(40.0, 40.0);
    let previous = head.cut_right(44.0).centered(40.0, 40.0);
    let backdrop = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    let wheel = ui.interact(id("calendar"), area, Sense::WHEEL, backdrop).wheel;
    let mut step = -wheel.signum() as i32 * i32::from(wheel != 0.0);
    if ui.icon_button(id("month-back"), previous, Icon::CHEVRON_LEFT, "Previous month", Emphasis::Plain, None).clicked {
        step = -1;
    }
    if ui.icon_button(id("month-next"), next, Icon::CHEVRON_RIGHT, "Next month", Emphasis::Plain, None).clicked {
        step = 1;
    }
    state.offset = (state.offset + step).clamp(-1200, 1200);
    let months = i32::from(now.wYear) * 12 + i32::from(now.wMonth) - 1 + state.offset;
    let (year, month) = (months.div_euclid(12), months.rem_euclid(12) as u32 + 1);
    let mut shown = now;
    (shown.wYear, shown.wMonth, shown.wDay) = (year as u16, month as u16, 1);
    let title = rect(head.x, head.y + 4.0, head.w, 36.0);
    let resp = ui.interact(id("month"), title, Sense::CLICK, Info::button("Back to today"));
    ui.state_layer(&resp, title, shape::FULL, s.on_surface);
    ui.text(title.inset_xy(12.0, 0.0), &time::date_text(&shown, "MMMM yyyy"), text::TITLE_MEDIUM, s.on_surface, Align::Start);
    if resp.clicked {
        state.offset = 0;
    }

    // Shared axis: the new month comes from the side it lies on.
    let slide = id("month-slide");
    if step != 0 {
        ui.snap(slide, 0, step as f32 * 32.0);
        ui.redraw();
    }
    let dx = ui.spring(slide, 0, 0.0, motion::SLOW_EFFECTS);
    let first = time::first_weekday();
    let names = area.cut_top(32.0);
    let cell = (area.w / 7.0, (area.h / 6.0).floor().clamp(24.0, 64.0));
    for i in 0..7 {
        // 4 January 1970 was a Sunday.
        let mut day = now;
        (day.wYear, day.wMonth, day.wDay) = (1970, 1, 4 + ((first + i) % 7) as u16);
        let name: String = time::date_text(&day, "ddd").chars().take(2).collect();
        let at = rect(names.x + i as f32 * cell.0, names.y, cell.0, names.h);
        ui.text(at, &name, text::LABEL_MEDIUM, s.on_surface_variant, Align::Center);
    }
    let lead = (time::weekday(year, month, 1) + 7 - first) % 7;
    ui.with_alpha(1.0 - dx.abs() / 48.0, |ui| {
        for day in 1..=time::days_in_month(year, month) {
            let slot = lead + day - 1;
            let at = rect(area.x + (slot % 7) as f32 * cell.0 + dx, area.y + (slot / 7) as f32 * cell.1, cell.0, cell.1);
            let today = state.offset == 0 && day == u32::from(now.wDay);
            if today {
                ui.circle(at.center(), (cell.1 / 2.0 - 1.0).min(20.0), s.primary);
            }
            let style = if today { text::LABEL_LARGE.emphasized() } else { text::BODY_MEDIUM };
            ui.text(at, &day.to_string(), style, if today { s.on_primary } else { s.on_surface }, Align::Center);
        }
    });
}

// ---- now playing ---------------------------------------------------------------------------

const PLAYER: f32 = 380.0;
/// The column with the lyrics, which is there only when some were found.
const LYRICS: f32 = 420.0;
/// The widest that it gets.
pub const NOW_PLAYING: f32 = PLAYER + LYRICS;

pub fn now_playing_size(cx: &Cx) -> (f32, f32) {
    let lyrics = if cx.lyrics_open && cx.lyrics.1.is_some() { LYRICS } else { 0.0 };
    if cx.track.is_some() { (PLAYER + lyrics, 560.0) } else { (360.0, 240.0) }
}

/// Background of the player, taken from the artwork.
pub fn now_playing_color(cx: &Cx) -> Color {
    let s = cx.art.as_ref().and_then(|a| a.scheme.as_ref()).unwrap_or(&cx.scheme);
    if cx.track.is_some() { s.surface_container } else { cx.scheme.surface_container }
}

pub fn now_playing(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let Some(track) = cx.track.clone() else {
        empty(ui, r.inset(PAD), Icon::MUSIC_NOTE, "Nothing playing", "Start music or a video in any app and control it here.");
        return;
    };
    let s = cx.art.as_ref().and_then(|a| a.scheme.clone()).unwrap_or_else(|| ui.s.clone());
    let playing = track.status == Status::Playing;
    let words = cx.lyrics.1.clone();
    if let Some(words) = words.as_ref().filter(|_| r.w > PLAYER + 1.0) {
        let mut side = rect(r.x + PLAYER, r.y, LYRICS, r.h);
        // It comes in while the panel grows.
        let shown = ((r.w - PLAYER) / LYRICS).clamp(0.0, 1.0);
        side.cut_right(PAD);
        let at = crate::lyrics::At { position: track.position_now(), playing, can_seek: track.can_seek };
        let looks = cx.config.lyrics.looks;
        let place = side.inset_xy(0.0, PAD);
        let to = ui.with_alpha(shown * shown, |ui| crate::lyrics::view(ui, &track.title, words, &at, looks, &s, place));
        if let Some(to) = to {
            cx.media.command(Command::Seek(to));
        }
    }
    let mut area = rect(r.x, r.y, PLAYER.min(r.w), r.h).inset(PAD);
    let art = area.cut_top(area.w.min(area.h - 200.0));
    // The cover breathes in while music plays.
    let grow = ui.spring(id("cover"), 0, if playing { 1.0 } else { 0.92 }, motion::SLOW_SPATIAL);
    let cover = art.centered(art.h * grow, art.h * grow);
    match cx.cover() {
        Some(picture) => ui.image(picture, cover, shape::XL, 1.0),
        None => {
            ui.fill(cover, shape::XL, s.primary_container);
            ui.icon(cover, Icon::MUSIC_NOTE, 96.0, 1.0, s.on_primary_container);
        }
    }
    let asks = !cx.config.lyrics.asked && !(cx.config.lyrics.online && cx.config.lyrics.covers);
    if words.is_some() && !asks {
        let at = rect(art.right() - 44.0, art.bottom() - 44.0, 36.0, 36.0);
        let open = cx.lyrics_open;
        if ui.icon_button(id("lyrics"), at, Icon::LYRICS, "Lyrics", Emphasis::Tonal, Some(open)).clicked {
            cx.lyrics_open = !open;
            ui.redraw();
        }
    }
    let l = &mut cx.config.lyrics;
    if asks {
        let card = rect(art.x + 10.0, art.bottom() - 130.0, art.w - 20.0, 120.0);
        ui.fill(card, shape::L, s.surface_container_high);
        let mut inner = card.inset_xy(16.0, 12.0);
        let mut foot = inner.cut_bottom(36.0);
        ui.text(inner.cut_top(22.0), "Look for lyrics and better covers?", text::TITLE_SMALL, s.on_surface, Align::Start);
        let about = "Sends title and artist to LRCLIB and MusicBrainz, two open libraries.";
        ui.paragraph(inner, about, text::BODY_SMALL, s.on_surface_variant, Align::Start, 2);
        let allow = ui.button(id("lyrics-allow"), foot.cut_right(80.0), "Allow", None, Emphasis::Filled).clicked;
        foot.cut_right(6.0);
        if allow || ui.button(id("lyrics-deny"), foot.cut_right(72.0), "No", None, Emphasis::Plain).clicked {
            l.asked = true;
            l.online |= allow;
            l.covers |= allow;
            cx.act(Action::ConfigChanged);
            ui.redraw();
        }
    }
    area.cut_top(14.0);
    ui.text(area.cut_top(28.0), &track.title, text::TITLE_LARGE.emphasized(), s.on_surface, Align::Start);
    let by = if track.album.is_empty() { track.artist.clone() } else { format!("{} · {}", track.artist, track.album) };
    ui.text(area.cut_top(22.0), by.trim_start_matches(" · "), text::BODY_MEDIUM, s.on_surface_variant, Align::Start);

    // Progress
    let line = area.cut_top(34.0);
    let times = area.cut_top(16.0);
    if let Some(total) = track.duration.filter(|d| !d.is_zero()) {
        let position = track.position_now();
        let key = id("seek");
        let sense = if track.can_seek { Sense::DRAG } else { Sense::HOVER };
        let done = position.as_secs_f32() / total.as_secs_f32();
        let info = Info { role: Role::Slider, label: "Position", toggled: None, value: Some(done) };
        let resp = ui.interact(key, line, sense, info);
        // While dragging, the handle shows the target. The app gets one seek, on release.
        let mut at = done.clamp(0.0, 1.0);
        if let Some(p) = resp.drag {
            at = ((p.x - line.x) / line.w).clamp(0.0, 1.0);
            ui.snap(key, 5, at);
        } else if resp.released && track.can_seek {
            at = ui.spring(key, 5, at, motion::FAST_EFFECTS);
            if let Some(p) = ui.pointer() {
                at = ((p.x - line.x) / line.w).clamp(0.0, 1.0);
            }
            cx.media.command(Command::Seek(total.mul_f32(at)));
        }
        if resp.focus_visible && track.can_seek {
            for (code, back) in [(VK_LEFT, true), (VK_RIGHT, false)] {
                if ui.take_key(code) {
                    let step = Duration::from_secs(5);
                    let to = if back { position.saturating_sub(step) } else { (position + step).min(total) };
                    cx.media.command(Command::Seek(to));
                }
            }
        }
        let x = line.x + line.w * at;
        let mid = line.center().y;
        let calm = ui.spring(key, 6, if playing && resp.drag.is_none() { 1.0 } else { 0.0 }, motion::DEFAULT_EFFECTS);
        let phase = if playing { position.as_secs_f32() * -std::f32::consts::TAU / 2.0 } else { 0.0 };
        ui.wave(rect(line.x, line.y, (x - line.x - 6.0).max(0.0), line.h), 3.0 * calm, 32.0, phase, 4.0, s.primary);
        let rest = rect(x + 6.0, mid - 2.0, (line.right() - x - 6.0).max(0.0), 4.0);
        ui.fill(rest, 2.0, s.primary.alpha(0.24));
        let handle = rect(x - 2.0, mid - 9.0, 4.0, 18.0);
        ui.fill(handle, 2.0, s.primary);
        if resp.focus_visible {
            ui.stroke(handle.inset(-4.0), 6.0, 2.0, s.secondary);
        }
        let shown = if resp.drag.is_some() { total.mul_f32(at) } else { position };
        ui.text(times, &duration_text(shown), text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
        ui.text(times, &duration_text(total), text::LABEL_MEDIUM, s.on_surface_variant, Align::End);
        if playing {
            if ui.motion.reduced {
                ui.wake_after(Duration::from_millis(500));
            } else {
                // The wave travels at half the usual rate of 60 updates; it is a slow movement.
                ui.wake_after(Duration::from_millis(33));
            }
        }
    }

    // Controls
    area.cut_top(8.0);
    let row = area.centered(area.w, 64.0);
    let c = row.center();
    let control = |ui: &mut Ui, x: f32, w: f32, icon: Icon, label: &str, on: Option<bool>, enabled: bool, command: Option<Command>| {
        let main = w > 60.0;
        let h = if main { 64.0 } else { 48.0 };
        let b = rect(c.x + x - w / 2.0, c.y - h / 2.0, w, h);
        let sense = if enabled { Sense::CLICK } else { Sense::HOVER };
        let info = on.map_or(Info::button(label), |on| Info::toggle(Role::Button, label, on));
        let resp = ui.interact(id(("player", label)), b, sense, info);
        let rest = if main && playing || on == Some(true) { shape::L_INCREASED } else { shape::FULL };
        let radius = ui.press_morph(&resp, rest, shape::M);
        let (back, front) = match on {
            _ if main => (s.primary, s.on_primary),
            Some(true) => (s.secondary, s.on_secondary),
            _ => (s.secondary_container, s.on_secondary_container),
        };
        ui.fill(b, radius, back);
        ui.state_layer(&resp, b, radius, front);
        ui.icon(b, icon, if main { 32.0 } else { 24.0 }, 1.0, if enabled { front } else { front.alpha(0.38) });
        if resp.clicked
            && let Some(command) = command
        {
            cx.media.command(command);
        }
    };
    let (icon, label) = if playing { (Icon::PAUSE, "Pause") } else { (Icon::PLAY_ARROW, "Play") };
    control(ui, 0.0, 88.0, icon, label, None, track.can_toggle, Some(Command::TogglePlay));
    control(ui, -78.0, 52.0, Icon::SKIP_PREVIOUS, "Previous", None, track.can_prev, Some(Command::Previous));
    control(ui, 78.0, 52.0, Icon::SKIP_NEXT, "Next", None, track.can_next, Some(Command::Next));
    let shuffle = track.shuffle.map(|on| Command::SetShuffle(!on));
    control(ui, -136.0, 48.0, Icon::SHUFFLE, "Shuffle", track.shuffle, shuffle.is_some(), shuffle);
    let repeat = track.repeat.map(|r| {
        Command::SetRepeat(match r {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        })
    });
    let icon = if track.repeat == Some(Repeat::One) { Icon::REPEAT_ONE } else { Icon::REPEAT };
    control(ui, 136.0, 48.0, icon, "Repeat", track.repeat.map(|r| r != Repeat::Off), repeat.is_some(), repeat);
    if ui.take_key(VK_SPACE) && track.can_toggle {
        cx.media.command(Command::TogglePlay);
    }
}
