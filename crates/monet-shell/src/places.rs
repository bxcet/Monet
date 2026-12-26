//! Settings pages that depend on a place: weather and prayer times.

use monet_material::{motion, shape, text};
use monet_prayer::{Asr, HighLatitude, Method, Prayer};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, id, rect};
use monet_weather::{City, cities};

use crate::{
    config::{Location, Widget},
    cx::{Action, Cx},
    settings::{ROW, Rows, SettingsState, group, heading, row, slider_row, switch_row},
};

const CITY_ROW: f32 = 60.0;
const OPTION_ROW: f32 = 48.0;
const STEP_ROW: f32 = 56.0;

/// Reads "51.5, -0.12" and the like.
fn coordinates(input: &str) -> Option<(f64, f64)> {
    let mut parts = input.split([',', ' ', ';']).filter(|p| !p.is_empty()).map(|p| p.trim_end_matches('°').parse::<f64>());
    let (Some(Ok(latitude)), Some(Ok(longitude)), None) = (parts.next(), parts.next(), parts.next()) else { return None };
    ((-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude)).then_some((latitude, longitude))
}

fn position_text(latitude: f64, longitude: f64) -> String {
    let side = |v: f64, plus: char, minus: char| format!("{:.2}° {}", v.abs(), if v < 0.0 { minus } else { plus });
    format!("{}, {}", side(latitude, 'N', 'S'), side(longitude, 'E', 'W'))
}

fn place_height(st: &SettingsState) -> f32 {
    48.0 + ROW + 2.0 + 12.0 + 56.0 + 8.0 + st.hits.len() as f32 * (CITY_ROW + 2.0)
}

fn place(ui: &mut Ui, cx: &mut Cx, st: &mut SettingsState, c: &mut Rect) {
    heading(ui, c, "Place");
    let mut rows = group(c, 1, ROW);
    let mut r = row(ui, &mut rows, ROW);
    let (title, sub) = match &cx.config.location {
        Some(l) => (l.name.clone(), position_text(l.latitude, l.longitude)),
        None => ("No place chosen".to_owned(), "Search for a city below. Monet does not look up where you are".to_owned()),
    };
    if cx.config.location.is_some() {
        let at = r.cut_right(64.0).centered(40.0, 40.0);
        if ui.icon_button(id("place-clear"), at, Icon::CLOSE, "Forget the place", Emphasis::Plain, None).clicked {
            cx.config.location = None;
        }
    }
    ui.row_content(r, Some(Icon::LOCATION_ON), &title, Some(&sub), ui.s.on_surface, ui.s.on_surface_variant);
    c.cut_top(12.0);
    if ui.search_bar(id("city"), c.cut_top(56.0), &mut st.query, "City, or latitude and longitude") {
        let query = st.query.trim();
        st.hits = match coordinates(query) {
            Some((latitude, longitude)) => {
                vec![City {
                    name: position_text(latitude, longitude),
                    region: "Coordinates, with the time zone of this computer".into(),
                    latitude,
                    longitude,
                    timezone: String::new(),
                }]
            }
            None => cities(query, 5),
        };
        ui.redraw();
    }
    c.cut_top(8.0);
    let hits = st.hits.clone();
    let mut rows = group(c, hits.len(), hits.len() as f32 * CITY_ROW);
    for (i, city) in hits.iter().enumerate() {
        let r = row(ui, &mut rows, CITY_ROW);
        let resp = ui.interact(id(("city", i)), r, Sense::CLICK, Info::button(&city.name));
        ui.state_layer(&resp, r, Ui::group_shape(i, hits.len()), ui.s.on_surface);
        ui.row_content(r, Some(Icon::LOCATION_ON), &city.name, Some(&city.region), ui.s.on_surface, ui.s.on_surface_variant);
        if resp.clicked {
            cx.config.location = Some(Location {
                name: city.name.clone(),
                latitude: city.latitude,
                longitude: city.longitude,
                timezone: city.timezone.clone(),
            });
            st.query.clear();
            st.hits.clear();
            ui.redraw();
        }
    }
}

// ---- weather -------------------------------------------------------------------------------

pub fn weather_height(st: &SettingsState) -> f32 {
    place_height(st) + 48.0 + ROW + 2.0 + 48.0 + 108.0 + 48.0 + 90.0 + 48.0
}

pub fn weather(ui: &mut Ui, cx: &mut Cx, st: &mut SettingsState, mut c: Rect) {
    heading(ui, &mut c, "Forecast");
    let mut rows = group(&mut c, 1, ROW);
    let about = "Sends the place, rounded to about 1 km, to Open-Meteo";
    if switch_row(ui, &mut rows, Icon::PARTLY_CLOUDY_DAY, "Weather", about, &mut cx.config.weather.enabled) {
        let on = cx.config.weather.enabled;
        cx.config.taskbar.set_shown(Widget::Weather, on);
    }
    place(ui, cx, st, &mut c);

    heading(ui, &mut c, "Units");
    let w = &mut cx.config.weather;
    if let Some(i) = ui.choice(id("temperature"), c.cut_top(48.0), &["Celsius", "Fahrenheit"], usize::from(w.fahrenheit)) {
        w.fahrenheit = i == 1;
    }
    c.cut_top(12.0);
    if let Some(i) = ui.choice(id("distance"), c.cut_top(48.0), &["Kilometres", "Miles"], usize::from(w.miles)) {
        w.miles = i == 1;
    }
    heading(ui, &mut c, "Updates");
    let mut rows = group(&mut c, 1, 84.0);
    let mut every = w.refresh_minutes as f32;
    if slider_row(ui, &mut rows, Icon::REFRESH, "Refresh every", &mut every, (10.0, 180.0), 10.0, |v| format!("{v:.0} min")) {
        w.refresh_minutes = every as u32;
    }
    ui.text(
        c.cut_top(44.0).inset_xy(4.0, 0.0),
        "Weather data by Open-Meteo.com (CC BY 4.0). City list by GeoNames (CC BY 4.0).",
        text::BODY_MEDIUM,
        ui.s.on_surface_variant,
        Align::Start,
    );
}

// ---- prayer times --------------------------------------------------------------------------

pub fn prayer_height(st: &SettingsState) -> f32 {
    let methods = Method::ALL.len() as f32 * (OPTION_ROW + 2.0);
    place_height(st)
        + 48.0
        + 2.0 * (ROW + 2.0)
        + 48.0
        + methods
        + 48.0
        + 108.0
        + 48.0
        + 7.0 * (STEP_ROW + 2.0)
        + 48.0
        + ROW
        + 2.0
        + 52.0
        + 24.0
}

/// A value between two buttons. Returns the change.
fn step_row(ui: &mut Ui, rows: &mut Rows, icon: Icon, title: &str, value: &str) -> i32 {
    let r = row(ui, rows, STEP_ROW);
    let mut inner = r;
    let more = inner.cut_right(56.0).centered(36.0, 36.0);
    let shown = inner.cut_right(64.0);
    let less = inner.cut_right(48.0).centered(36.0, 36.0);
    ui.row_content(inner, Some(icon), title, None, ui.s.on_surface, ui.s.on_surface_variant);
    ui.text(shown, value, text::LABEL_LARGE, ui.s.primary, Align::Center);
    let mut change = 0;
    if ui.icon_button(id(("less", title)), less, Icon::REMOVE, &format!("{title} earlier"), Emphasis::Tonal, None).clicked {
        change = -1;
    }
    if ui.icon_button(id(("more", title)), more, Icon::ADD, &format!("{title} later"), Emphasis::Tonal, None).clicked {
        change = 1;
    }
    change
}

pub fn prayers(ui: &mut Ui, cx: &mut Cx, st: &mut SettingsState, mut c: Rect) {
    heading(ui, &mut c, "Prayer times");
    let mut rows = group(&mut c, 2, 2.0 * ROW);
    let mut shown = cx.config.taskbar.shows(Widget::Prayer);
    if switch_row(ui, &mut rows, Icon::MOSQUE, "Show on the taskbar", "Calculated on this computer. Nothing is sent", &mut shown) {
        cx.config.taskbar.set_shown(Widget::Prayer, shown);
    }
    switch_row(
        ui,
        &mut rows,
        Icon::NOTIFICATIONS_ACTIVE,
        "Notice at prayer time",
        "A short message above the taskbar, without sound",
        &mut cx.config.prayers.notify,
    );
    place(ui, cx, st, &mut c);

    heading(ui, &mut c, "Calculation method");
    let count = Method::ALL.len();
    let mut rows = group(&mut c, count, count as f32 * OPTION_ROW);
    for (i, (method, name)) in Method::ALL.into_iter().enumerate() {
        let on = cx.config.prayers.method == method;
        let r = row(ui, &mut rows, OPTION_ROW);
        let resp = ui.interact(id(("method", name)), r, Sense::CLICK, Info::toggle(Role::RadioButton, name, on));
        let t = ui.spring(resp.id, 0, f32::from(u8::from(on)), motion::DEFAULT_EFFECTS);
        ui.fill(r, Ui::group_shape(i, count), ui.s.secondary_container.alpha(t));
        ui.state_layer(&resp, r, Ui::group_shape(i, count), ui.s.on_surface);
        let mut inner = r.inset_xy(16.0, 0.0);
        let dot = inner.cut_left(20.0).centered(20.0, 20.0);
        let ring = ui.s.on_surface_variant.lerp(ui.s.primary, t);
        ui.stroke(dot, shape::FULL, 2.0, ring);
        ui.circle(dot.center(), 5.0 * t, ring);
        inner.cut_left(16.0);
        ui.text(inner, name, text::BODY_LARGE, ui.s.on_surface.lerp(ui.s.on_secondary_container, t), Align::Start);
        if resp.clicked {
            cx.config.prayers.method = method;
        }
    }

    heading(ui, &mut c, "Asr and high latitudes");
    let p = &mut cx.config.prayers;
    let asr = [Asr::Standard, Asr::Hanafi];
    let chosen = asr.iter().position(|a| *a == p.asr).unwrap_or(0);
    if let Some(i) = ui.choice(id("asr"), c.cut_top(48.0), &["Asr standard", "Asr Hanafi"], chosen) {
        p.asr = asr[i];
    }
    c.cut_top(12.0);
    let rules = [HighLatitude::MiddleOfNight, HighLatitude::SeventhOfNight, HighLatitude::AngleBased];
    let chosen = rules.iter().position(|a| *a == p.high_latitude).unwrap_or(0);
    if let Some(i) = ui.choice(id("latitude"), c.cut_top(48.0), &["Middle of the night", "Seventh of the night", "By angle"], chosen) {
        p.high_latitude = rules[i];
    }

    heading(ui, &mut c, "Adjustments");
    let mut rows = group(&mut c, 7, 7.0 * STEP_ROW);
    for (i, prayer) in Prayer::ALL.into_iter().enumerate() {
        let change = step_row(ui, &mut rows, Icon::SCHEDULE, prayer.name(), &format!("{:+} min", p.adjust[i]));
        p.adjust[i] = (p.adjust[i] + change).clamp(-60, 60);
    }
    let change = step_row(ui, &mut rows, Icon::CALENDAR_MONTH, "Hijri date", &format!("{:+} d", p.hijri_adjust));
    p.hijri_adjust = (p.hijri_adjust + change).clamp(-2, 2);

    heading(ui, &mut c, "Mosque timetable");
    let mut rows = group(&mut c, 1, ROW);
    let mut r = row(ui, &mut rows, ROW);
    let sub = match &cx.timetable {
        Some(t) => format!("{} days imported. Other dates are calculated", t.len()),
        None => "CSV with a date column and one for each prayer. Needs a place too".to_owned(),
    };
    let label = "Import…";
    let w = ui.button_width(label, true);
    let at = r.cut_right(w + 16.0);
    if ui.button(id("timetable"), rect(at.x, at.y + (at.h - 40.0) / 2.0, w, 40.0), label, Some(Icon::UPLOAD_FILE), Emphasis::Tonal).clicked
    {
        cx.act(Action::ImportTimetable);
    }
    if cx.timetable.is_some() {
        let at = r.cut_right(48.0).centered(40.0, 40.0);
        if ui.icon_button(id("timetable-remove"), at, Icon::DELETE, "Remove the timetable", Emphasis::Plain, None).clicked {
            cx.config.prayers.own_timetable = false;
        }
    }
    ui.row_content(r, Some(Icon::TABLE_VIEW), "Times of your mosque", Some(&sub), ui.s.on_surface, ui.s.on_surface_variant);
    let note = "Compare with your mosque. Methods differ by several minutes, and so do published timetables.";
    ui.text(c.cut_top(52.0).inset_xy(4.0, 0.0), note, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_are_told_from_city_names() {
        assert_eq!(coordinates("51.5, -0.12"), Some((51.5, -0.12)));
        assert_eq!(coordinates("-33.87 151.21"), Some((-33.87, 151.21)));
        for bad in ["Paris", "51.5", "91, 0", "0, 181", "1, 2, 3", "nan, 1", "", "1,x"] {
            assert_eq!(coordinates(bad), None, "{bad}");
        }
        assert_eq!(position_text(-33.868, 151.21), "33.87° S, 151.21° E");
    }
}
