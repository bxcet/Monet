//! Weather: taskbar widget and panel.

use monet_material::{Color, shape, text};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, id, rect};
use monet_weather::{Day, Sky, Status, Weather};
use windows::Win32::Foundation::SYSTEMTIME;

use crate::{
    bar::{WIDE, fits, pill, wide},
    cx::{Action, Cx, Panel},
    panels::empty,
    prayer::{compass, set_up},
    settings::Page,
    time,
};

fn icon(sky: Sky, day: bool) -> Icon {
    match sky {
        Sky::Clear | Sky::MostlyClear => {
            if day {
                Icon::SUNNY
            } else {
                Icon::CLEAR_NIGHT
            }
        }
        Sky::PartlyCloudy => {
            if day {
                Icon::PARTLY_CLOUDY_DAY
            } else {
                Icon::PARTLY_CLOUDY_NIGHT
            }
        }
        Sky::Cloudy => Icon::CLOUD,
        Sky::Fog => Icon::FOGGY,
        Sky::Drizzle => Icon::RAINY_LIGHT,
        Sky::Rain | Sky::Showers => Icon::RAINY,
        Sky::HeavyRain => Icon::RAINY_HEAVY,
        Sky::FreezingRain => Icon::WEATHER_MIX,
        Sky::Snow => Icon::WEATHER_SNOWY,
        Sky::HeavySnow => Icon::SNOWING_HEAVY,
        Sky::Thunderstorm => Icon::THUNDERSTORM,
    }
}

fn degrees(cx: &Cx, celsius: f32) -> String {
    let value = if cx.config.weather.fahrenheit { celsius * 1.8 + 32.0 } else { celsius };
    // Rounding must not show "-0".
    format!("{:.0}°", value.round() + 0.0)
}

fn weather(cx: &Cx) -> Option<std::sync::Arc<Weather>> {
    cx.weather.as_ref().and_then(|w| w.snapshot().weather)
}

/// Temperature and sky in a few words, when there is a forecast.
pub fn short(cx: &Cx) -> Option<String> {
    weather(cx).map(|w| format!("{} {}", degrees(cx, w.current.temperature), w.current.sky.name()))
}

/// The forecast from today on. An old one begins in the past.
fn upcoming(w: &Weather) -> &[Day] {
    let t = time::at_place(time::unix_now(), w.utc_offset);
    let today = (i32::from(t.wYear), u32::from(t.wMonth), u32::from(t.wDay));
    &w.days[w.days.iter().position(|d| d.date >= today).unwrap_or(w.days.len())..]
}

pub fn widget_width(cx: &Cx) -> f32 {
    if weather(cx).is_some() { 78.0 } else { 48.0 }
}

pub fn widget(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let data = weather(cx);
    let label = match &data {
        Some(w) => format!("{}, {}", w.current.sky.name(), degrees(cx, w.current.temperature)),
        None => "Weather".to_owned(),
    };
    let resp = ui.interact(id("weather"), r, Sense::CLICK, Info::button(&label));
    pill(ui, cx, &resp, r, "weather", Color::TRANSPARENT);
    let s = ui.s;
    let place = cx.config.location.as_ref().map(|l| l.name.clone());
    let title = data.as_ref().map_or_else(String::new, |w| format!("{} {}", degrees(cx, w.current.temperature), w.current.sky.name()));
    match &data {
        Some(w) if r.w >= WIDE && fits(ui, r.w - 62.0, &title) => {
            let today = upcoming(w).first().map(|d| format!("{} / {}", degrees(cx, d.high), degrees(cx, d.low)));
            let sub = place.iter().cloned().chain(today).collect::<Vec<_>>().join(" · ");
            wide(ui, r, icon(w.current.sky, w.current.is_day), 1.0, &title, &sub);
        }
        None if r.w >= WIDE => {
            wide(ui, r, Icon::CLOUD, 0.0, "Weather", if cx.config.weather.enabled { "Waiting for the forecast" } else { "Off" });
        }
        Some(w) => {
            let mut inner = r.centered(54.0, r.h);
            ui.icon(inner.cut_left(24.0), icon(w.current.sky, w.current.is_day), 24.0, 1.0, s.primary);
            ui.text(inner, &degrees(cx, w.current.temperature), text::TITLE_SMALL, s.on_surface, Align::End);
        }
        None => ui.icon(r, Icon::CLOUD, 22.0, 0.0, s.on_surface_variant),
    }
    cx.tip(resp.id, place.filter(|_| data.is_some()).map_or(label.clone(), |p| format!("{p}: {label}")));
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Weather, r));
    }
}

/// The widget on the desktop. What does not fit is left out.
pub fn desk_card(ui: &mut Ui, cx: &mut Cx, r: Rect, ink: Color) {
    let soft = ink.alpha(0.8);
    let whole = r.inset(-16.0);
    let data = weather(cx);
    let label = data.as_ref().map_or_else(|| "Weather".to_owned(), |w| format!("Weather: {}", w.current.sky.name()));
    let resp = ui.interact(id("open"), whole, Sense::CLICK, Info::button(&label));
    ui.state_layer(&resp, whole, shape::XL, ink);
    if resp.clicked {
        cx.act(if data.is_some() { Action::Toggle(Panel::Weather, whole) } else { Action::Settings(Page::Weather) });
    }
    let Some(w) = data else {
        ui.icon(rect(r.x, r.y, 40.0, 40.0), Icon::PARTLY_CLOUDY_DAY, 40.0, 1.0, ink);
        let help = if cx.config.weather.enabled { "Waiting for the forecast" } else { "The weather is off. Click to turn it on" };
        ui.paragraph(rect(r.x, r.y + 48.0, r.w, 40.0), help, text::BODY_MEDIUM, soft, Align::Start, 2);
        return;
    };
    let mut area = r;
    let mut head = area.cut_top(if r.h < 80.0 { r.h } else { 64.0 });
    ui.icon(head.cut_left(56.0).centered(52.0, 52.0), icon(w.current.sky, w.current.is_day), 52.0, 1.0, ink);
    head.cut_left(12.0);
    let now = degrees(cx, w.current.temperature);
    let big = text::DISPLAY_MEDIUM;
    let width = ui.gfx.measure(&now, big).ceil() + 4.0;
    ui.text(head.cut_left(width), &now, big, ink, Align::Start);
    head.cut_left(8.0);
    let today = upcoming(&w).first();
    if head.w > 90.0 {
        let b = head.centered(head.w, 42.0);
        ui.text(rect(b.x, b.y, b.w, 22.0), w.current.sky.name(), text::TITLE_SMALL, ink, Align::Start);
        let place = cx.config.location.as_ref().map_or_else(String::new, |l| l.name.clone());
        ui.text(rect(b.x, b.y + 22.0, b.w, 20.0), &place, text::BODY_MEDIUM, soft, Align::Start);
    } else if area.h > 40.0 {
        ui.text(area.cut_top(24.0), w.current.sky.name(), text::TITLE_SMALL, ink, Align::Start);
        if let Some(d) = today {
            let line = format!("{} / {}", degrees(cx, d.high), degrees(cx, d.low));
            ui.text(area.cut_top(20.0), &line, text::BODY_MEDIUM, soft, Align::Start);
        }
    }
    let now = time::unix_now();
    if area.h >= 72.0 && area.w > 240.0 {
        area.cut_top(8.0);
        let strip = area.cut_top(68.0);
        let count = ((strip.w / 56.0) as usize).clamp(3, 9);
        let width = strip.w / count as f32;
        for (i, h) in w.hours.iter().filter(|h| h.time > now).take(count).enumerate() {
            let c = rect(strip.x + i as f32 * width, strip.y, width, strip.h);
            let at = time::at_place(h.time, w.utc_offset);
            ui.text(rect(c.x, c.y, c.w, 16.0), &format!("{:02}", at.wHour), text::LABEL_MEDIUM, soft, Align::Center);
            ui.icon(rect(c.x, c.y + 18.0, c.w, 26.0), icon(h.sky, h.is_day), 24.0, 1.0, ink);
            ui.text(rect(c.x, c.y + 48.0, c.w, 18.0), &degrees(cx, h.temperature), text::LABEL_LARGE, ink, Align::Center);
        }
    }
    const ROW: f32 = 34.0;
    if area.h > ROW + 12.0 {
        area.cut_top(12.0);
        for d in upcoming(&w).iter().skip(1).take((area.h / ROW) as usize) {
            let mut row = area.cut_top(ROW);
            let day = SYSTEMTIME { wYear: d.date.0 as u16, wMonth: d.date.1 as u16, wDay: d.date.2 as u16, ..Default::default() };
            ui.text(row.cut_left(56.0), &time::date_text(&day, "ddd"), text::BODY_LARGE, ink, Align::Start);
            ui.icon(row.cut_left(32.0), icon(d.sky, true), 22.0, 1.0, ink);
            ui.text(row, &format!("{} / {}", degrees(cx, d.high), degrees(cx, d.low)), text::BODY_LARGE, ink, Align::End);
        }
    }
    // The strip of the hours goes on.
    ui.wake_after(std::time::Duration::from_secs((3600 - now.rem_euclid(3600)) as u64 + 1));
}

const PAD: f32 = 20.0;
const CREDITS: [(&str, &str); 2] = [
    ("Weather data by Open-Meteo.com", "https://open-meteo.com/"),
    ("Air quality: CAMS ENSEMBLE data via Open-Meteo.com", "https://open-meteo.com/en/docs/air-quality-api"),
];
const HOURS: usize = 8;
const DAY_ROW: f32 = 38.0;

pub fn panel_size(cx: &Cx) -> (f32, f32) {
    if weather(cx).is_some() { (408.0, 680.0) } else { (376.0, 288.0) }
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let Some(place) = cx.config.location.clone().filter(|_| cx.config.weather.enabled) else {
        let help = "Monet asks Open-Meteo for the forecast once you allow it and choose a place.";
        return set_up(ui, cx, r, Icon::PARTLY_CLOUDY_DAY, "Weather is off", help, Page::Weather);
    };
    let snapshot = cx.weather.as_ref().map(|w| w.snapshot());
    let status = snapshot.as_ref().map_or(Status::Off, |s| s.status);
    let Some(w) = snapshot.and_then(|s| s.weather) else {
        let (icon, title, help) = if status == Status::Offline {
            (Icon::CLOUD_OFF, "No forecast", "Open-Meteo could not be reached. Monet tries again by itself.")
        } else {
            (Icon::CLOUD, "Loading forecast", "This takes a moment.")
        };
        return empty(ui, r.inset(PAD), icon, title, help);
    };
    let s = ui.s;
    const HERO: f32 = 132.0;
    let height = 2.0 * PAD + HERO + 12.0 + 116.0 + 12.0 + upcoming(&w).len() as f32 * DAY_ROW + 20.0 + 12.0 + 5.0 * 62.0 + 36.0;
    ui.scroll(id("weather-scroll"), r, height, |ui, c| {
        let mut c = c.inset(PAD);
        hero(ui, cx, &w, c.cut_top(HERO), &place.name, status);
        c.cut_top(12.0);
        hours(ui, cx, &w, c.cut_top(116.0));
        c.cut_top(12.0);
        days(ui, cx, &w, c.cut_top(upcoming(&w).len() as f32 * DAY_ROW + 20.0));
        c.cut_top(12.0);
        details(ui, cx, &w, c.cut_top(5.0 * 62.0));
        // Required by the licences of the data.
        for (i, (words, link)) in CREDITS.into_iter().enumerate() {
            let line = c.cut_top(18.0);
            let resp =
                ui.interact(id(("credit", i)), line, Sense::CLICK, Info { role: Role::Link, label: words, toggled: None, value: None });
            ui.state_layer(&resp, line, shape::S, s.on_surface);
            ui.text(line, words, text::LABEL_SMALL, s.on_surface_variant, Align::Center);
            if resp.clicked {
                cx.act(Action::Open(link.into()));
            }
        }
    });
}

fn hero(ui: &mut Ui, cx: &mut Cx, w: &Weather, r: Rect, place: &str, status: Status) {
    let s = ui.s;
    let mut left = r;
    let right = left.cut_right(128.0);
    let mut head = left.cut_top(28.0);
    ui.icon(head.cut_left(20.0), Icon::LOCATION_ON, 18.0, 1.0, s.on_surface_variant);
    head.cut_left(4.0);
    ui.text(head, place, text::TITLE_SMALL, s.on_surface_variant, Align::Start);
    ui.text(left.cut_top(64.0), &degrees(cx, w.current.temperature), text::DISPLAY_LARGE, s.on_surface, Align::Start);
    ui.text(left.cut_top(20.0), w.current.sky.name(), text::TITLE_SMALL, s.on_surface, Align::Start);
    let feels = format!("Feels like {}", degrees(cx, w.current.feels_like));
    let line = upcoming(w).first().map_or(feels.clone(), |d| format!("{feels} · {} / {}", degrees(cx, d.high), degrees(cx, d.low)));
    ui.text(left.cut_top(20.0), &line, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);

    let badge = right.centered(112.0, 112.0);
    ui.fill(badge, 40.0, s.primary_container);
    ui.icon(badge, icon(w.current.sky, w.current.is_day), 64.0, 1.0, s.on_primary_container);
    let button = rect(badge.right() - 30.0, badge.bottom() - 30.0, 36.0, 36.0);
    let age = (time::unix_now() - w.fetched).max(0) / 60;
    let label = match (status, age) {
        (Status::Offline, _) => format!("Offline, forecast is {age} min old"),
        (_, 0) => "Updated now".to_owned(),
        _ => format!("Updated {age} min ago"),
    };
    let glyph = if status == Status::Offline { Icon::CLOUD_OFF } else { Icon::REFRESH };
    if ui.icon_button(id("weather-refresh"), button, glyph, &label, Emphasis::Filled, None).clicked
        && let Some(service) = &cx.weather
    {
        service.refresh();
    }
}

fn card(ui: &Ui, r: Rect) {
    ui.fill(r, shape::L_INCREASED, ui.s.surface_container_highest.alpha(0.55));
}

fn hours(ui: &mut Ui, cx: &Cx, w: &Weather, r: Rect) {
    card(ui, r);
    let s = ui.s;
    let now = time::unix_now();
    let row = r.inset_xy(8.0, 12.0);
    let width = row.w / HOURS as f32;
    // Every second hour covers the time until the next morning.
    for (i, h) in w.hours.iter().filter(|h| h.time > now - 3600).step_by(2).take(HOURS).enumerate() {
        let mut c = rect(row.x + i as f32 * width, row.y, width, row.h);
        let t = time::at_place(h.time, w.utc_offset);
        let hour = if cx.config.clock.hours_24 {
            format!("{:02}", t.wHour)
        } else {
            format!("{}{}", (t.wHour + 11) % 12 + 1, if t.wHour < 12 { "a" } else { "p" })
        };
        ui.text(c.cut_top(18.0), if i == 0 { "Now" } else { &hour }, text::LABEL_MEDIUM, s.on_surface_variant, Align::Center);
        ui.icon(c.cut_top(34.0), icon(h.sky, h.is_day), 24.0, 1.0, s.primary);
        ui.text(c.cut_top(20.0), &degrees(cx, h.temperature), text::LABEL_LARGE, s.on_surface, Align::Center);
        if h.rain_chance >= 0.1 {
            ui.text(c.cut_top(18.0), &format!("{:.0}%", h.rain_chance * 100.0), text::LABEL_SMALL, s.tertiary, Align::Center);
        }
    }
}

fn days(ui: &mut Ui, cx: &Cx, w: &Weather, r: Rect) {
    card(ui, r);
    let s = ui.s;
    let list = upcoming(w);
    let low = list.iter().map(|d| d.low).fold(f32::MAX, f32::min);
    let high = list.iter().map(|d| d.high).fold(f32::MIN, f32::max);
    let span = (high - low).max(1.0);
    let mut area = r.inset_xy(16.0, 10.0);
    for (i, d) in list.iter().enumerate() {
        let mut row = area.cut_top(DAY_ROW);
        let date = windows::Win32::Foundation::SYSTEMTIME {
            wYear: d.date.0 as u16,
            wMonth: d.date.1 as u16,
            wDay: d.date.2 as u16,
            ..Default::default()
        };
        let name = if i == 0 { "Today".to_owned() } else { time::date_text(&date, "ddd") };
        ui.text(row.cut_left(52.0), &name, text::LABEL_LARGE, s.on_surface, Align::Start);
        ui.icon(row.cut_left(28.0), icon(d.sky, true), 22.0, 1.0, s.primary);
        let chance = row.cut_left(44.0);
        if d.rain_chance >= 0.1 {
            ui.text(chance, &format!("{:.0}%", d.rain_chance * 100.0), text::LABEL_MEDIUM, s.tertiary, Align::Center);
        }
        ui.text(row.cut_left(36.0), &degrees(cx, d.low), text::BODY_MEDIUM, s.on_surface_variant, Align::End);
        ui.text(row.cut_right(36.0), &degrees(cx, d.high), text::LABEL_LARGE, s.on_surface, Align::End);
        // Where the day lies between the coldest and the warmest of the week.
        let track = row.inset_xy(12.0, 0.0);
        let track = track.centered(track.w, 6.0);
        ui.fill(track, 3.0, s.secondary_container);
        let from = track.w * (d.low - low) / span;
        let to = track.w * (d.high - low) / span;
        ui.fill(rect(track.x + from, track.y, (to - from).max(6.0).min(track.w - from.min(track.w - 6.0)), 6.0), 3.0, s.primary);
    }
}

fn details(ui: &mut Ui, cx: &Cx, w: &Weather, r: Rect) {
    let s = ui.s;
    let c = &w.current;
    let miles = cx.config.weather.miles;
    let speed = if miles { format!("{:.0} mph", c.wind_speed / 1.609) } else { format!("{:.0} km/h", c.wind_speed) };
    let distance = |km: f32| if miles { format!("{:.0} mi", km / 1.609) } else { format!("{km:.0} km") };
    let amount = |v: f32, unit: &str, inch: f32| if miles { format!("{:.1} in", v / inch) } else { format!("{v:.1} {unit}") };
    let clock =
        |t: i64| time::time_text(&time::at_place(t, w.utc_offset), &crate::config::Clock { seconds: false, ..cx.config.clock.clone() });
    let today = upcoming(w).first();
    let uv_index = today.map_or(0.0, |d| d.uv_index);
    let uv = match uv_index {
        v if v < 3.0 => "low",
        v if v < 6.0 => "moderate",
        v if v < 8.0 => "high",
        _ => "very high",
    };
    // Bands of the European air quality index.
    let air = w.air_quality.map_or_else(
        || "–".to_owned(),
        |v| {
            let band = ["good", "fair", "moderate", "poor", "very poor", "extremely poor"][(v / 20.0).clamp(0.0, 5.0) as usize];
            format!("{v:.0}, {band}")
        },
    );
    let sun = upcoming(w).first().map_or_else(|| "–".to_owned(), |d| format!("{} – {}", clock(d.sunrise), clock(d.sunset)));
    let cells = [
        (Icon::AIR, "Wind", format!("{speed} {}", compass(f64::from(c.wind_direction)))),
        (Icon::HUMIDITY_PERCENTAGE, "Humidity", format!("{:.0}%", c.humidity * 100.0)),
        (Icon::SUNNY, "UV index", format!("{uv_index:.0}, {uv}")),
        (Icon::COMPRESS, "Pressure", format!("{:.0} hPa", c.pressure)),
        (Icon::VISIBILITY, "Visibility", c.visibility.map_or_else(|| "–".to_owned(), distance)),
        (Icon::DEW_POINT, "Dew point", degrees(cx, c.dew_point)),
        (Icon::AQ, "Air quality", air),
        (Icon::WB_TWILIGHT, "Sun", sun),
        (Icon::RAINY, "Rain today", today.map_or_else(|| "–".to_owned(), |d| amount(d.rain, "mm", 25.4))),
        (Icon::WEATHER_SNOWY, "Snow today", today.map_or_else(|| "–".to_owned(), |d| amount(d.snow, "cm", 2.54))),
    ];
    let width = (r.w - 6.0) / 2.0;
    for (i, (glyph, name, value)) in cells.into_iter().enumerate() {
        let cell = rect(r.x + (i % 2) as f32 * (width + 6.0), r.y + (i / 2) as f32 * 62.0, width, 56.0);
        ui.fill(cell, shape::L, s.surface_container_highest.alpha(0.55));
        let mut inner = cell.inset_xy(12.0, 0.0);
        ui.icon(inner.cut_left(22.0), glyph, 20.0, 1.0, s.on_surface_variant);
        inner.cut_left(10.0);
        let block = inner.centered(inner.w, 38.0);
        ui.text(rect(block.x, block.y, block.w, 16.0), name, text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
        ui.text(rect(block.x, block.y + 16.0, block.w, 22.0), &value, text::TITLE_SMALL, s.on_surface, Align::Start);
    }
}
