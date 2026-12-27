//! Prayer times: taskbar widget and panel.

use std::time::Duration;

use monet_material::{Color, motion, shape, text};
use monet_prayer::{Date, HIJRI_MONTHS, Place, Prayer, hijri, qibla, times};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, id, rect};
use windows::Win32::Foundation::SYSTEMTIME;

use crate::{
    bar::pill,
    cx::{Action, Cx, Panel},
    panels::empty,
    settings::Page,
    time,
};

/// Minutes after midnight, in the order of `Prayer::ALL`. None where neither rule nor timetable has a time.
pub type Day = [Option<i32>; 6];

pub fn date_of(t: &SYSTEMTIME) -> Date {
    Date { year: i32::from(t.wYear), month: u32::from(t.wMonth), day: u32::from(t.wDay) }
}

/// The times of a day: from the mosque's timetable where it has them, calculated otherwise.
pub fn day(cx: &Cx, date: Date) -> Option<Day> {
    let place = cx.config.location.as_ref()?;
    let settings = &cx.config.prayers;
    let offset = cx.zone.utc_offset(date.year, date.month, date.day);
    let calculated = times(date, Place { latitude: place.latitude, longitude: place.longitude }, &settings.calculation(), offset);
    let calculated = calculated.map_or([None; 6], |t| t.map(Some));
    let own = cx.timetable.as_ref().and_then(|t| t.get(date)).unwrap_or_default();
    // The adjustments correct the calculation. A mosque's own times are right as they are.
    Some(std::array::from_fn(|i| own[i].or(calculated[i])))
}

/// The prayer that begins in a minute of the day, and whether it belongs to the day before. In summer
/// Isha can come after midnight, and then it is among the times of yesterday.
pub fn beginning(yesterday: Day, today: Day, minute: i32) -> Option<(Prayer, bool)> {
    let find =
        |day: Day, minute: i32| Prayer::ALL.into_iter().zip(day).find(|(p, m)| *p != Prayer::Sunrise && *m == Some(minute)).map(|f| f.0);
    find(today, minute).map(|p| (p, false)).or_else(|| find(yesterday, minute + 1440).map(|p| (p, true)))
}

/// Where a moment lies between the prayers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// The prayer whose time it is. None between sunrise and Dhuhr.
    pub current: Option<Prayer>,
    pub next: Prayer,
    /// Minutes after midnight of its day.
    pub next_at: i32,
    /// Minutes until then.
    pub wait: i32,
    /// Part of the time to the next prayer that has passed, 0 to 1.
    pub passed: f32,
}

/// `days` are yesterday, today and tomorrow, each with its difference to UTC. `now` is in minutes after
/// today's midnight, with the difference to UTC at this moment.
fn locate(days: [(Day, i32); 3], now: (i32, i32)) -> Option<Moment> {
    // In UTC, because the clocks may change between now and the next prayer.
    let mut events: Vec<(i32, Prayer, i32)> = Vec::with_capacity(18);
    for (d, (day, offset)) in days.iter().enumerate() {
        let start = (d as i32 - 1) * 1440 - offset;
        events.extend(day.iter().zip(Prayer::ALL).filter_map(|(m, p)| Some((start + (*m)?, p, (*m)?))));
    }
    let now = now.0 - now.1;
    events.sort_by_key(|e| e.0);
    let last = events.iter().rev().find(|e| e.0 <= now);
    // Sunrise ends the time of Fajr. It is no prayer to wait for.
    let next = events.iter().find(|e| e.0 > now && e.1 != Prayer::Sunrise)?;
    let from = last.map_or(now, |e| e.0);
    Some(Moment {
        current: last.map(|e| e.1).filter(|p| *p != Prayer::Sunrise),
        next: next.1,
        next_at: next.2,
        wait: next.0 - now,
        passed: (now - from) as f32 / (next.0 - from).max(1) as f32,
    })
}

pub fn moment(cx: &Cx, t: &SYSTEMTIME) -> Option<Moment> {
    let today = date_of(t);
    let with_offset = |d: Date| Some((day(cx, d)?, cx.zone.utc_offset(d.year, d.month, d.day)));
    let days = [with_offset(today.previous())?, with_offset(today)?, with_offset(today.next())?];
    locate(days, (minutes(t), cx.zone.offset_now()))
}

pub fn clock_text(cx: &Cx, minutes: i32) -> String {
    let m = minutes.rem_euclid(1440);
    let t = SYSTEMTIME { wHour: (m / 60) as u16, wMinute: (m % 60) as u16, ..Default::default() };
    time::time_text(&t, &crate::config::Clock { seconds: false, ..cx.config.clock.clone() })
}

fn wait_text(minutes: i32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("in {m} min"),
        (h, 0) => format!("in {h} h"),
        (h, m) => format!("in {h} h {m} min"),
    }
}

fn minutes(t: &SYSTEMTIME) -> i32 {
    i32::from(t.wHour) * 60 + i32::from(t.wMinute)
}

fn next_minute(t: &SYSTEMTIME) -> Duration {
    Duration::from_millis(60_005 - u64::from(t.wSecond) * 1000 - u64::from(t.wMilliseconds))
}

// ---- widget --------------------------------------------------------------------------------

pub fn widget_width(cx: &Cx) -> f32 {
    if cx.config.location.is_some() { 148.0 } else { 48.0 }
}

pub fn widget(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let now = cx.zone.now();
    let state = moment(cx, &now);
    let label = state.map_or_else(|| "Prayer times".to_owned(), |m| format!("{} at {}", m.next.name(), clock_text(cx, m.next_at)));
    let resp = ui.interact(id("prayer"), r, Sense::CLICK, Info::button(&label));
    pill(ui, cx, &resp, r, "prayer", Color::TRANSPARENT);
    let s = ui.s;
    let mut inner = r.inset_xy(9.0, 0.0);
    let ring = inner.cut_left(30.0);
    let c = ring.center();
    if let Some(m) = &state {
        ui.arc(c, 14.0, 0.0, 0.999, 2.5, s.secondary_container);
        ui.arc(c, 14.0, 0.0, m.passed.clamp(0.02, 0.999), 2.5, s.primary);
        inner.cut_left(9.0);
        let block = inner.centered(inner.w, 34.0);
        let title = format!("{} {}", m.next.name(), clock_text(cx, m.next_at));
        ui.text(rect(block.x, block.y, block.w, 18.0), &title, text::LABEL_LARGE, s.on_surface, Align::Start);
        let wait = wait_text(m.wait);
        ui.text(rect(block.x, block.y + 18.0, block.w, 16.0), &wait, text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
        ui.wake_after(next_minute(&now));
    }
    ui.icon(ring, Icon::MOSQUE, if state.is_some() { 16.0 } else { 22.0 }, 1.0, s.on_surface_variant);
    cx.tip(resp.id, label);
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Prayer, r));
    }
}

/// The widget on the desktop: the next prayer, and all of the day where there is room.
pub fn card(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let s = ui.s;
    let whole = r.inset(-16.0);
    let now = cx.zone.now();
    let state = moment(cx, &now);
    let label = state.map_or_else(|| "Prayer times".to_owned(), |m| format!("{} at {}", m.next.name(), clock_text(cx, m.next_at)));
    let resp = ui.interact(id("open"), whole, Sense::CLICK, Info::button(&label));
    ui.state_layer(&resp, whole, shape::XL, s.on_surface);
    if resp.clicked {
        cx.act(if cx.config.location.is_some() { Action::Toggle(Panel::Prayer, whole) } else { Action::Settings(Page::Prayer) });
    }
    let Some(m) = state else {
        ui.icon(rect(r.x, r.y, 36.0, 36.0), Icon::MOSQUE, 36.0, 1.0, s.primary);
        let help = if cx.config.location.is_some() { "No times for today" } else { "Click to choose your place" };
        ui.paragraph(rect(r.x, r.y + 44.0, r.w, 40.0), help, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, 2);
        return;
    };
    const LINE: f32 = 32.0;
    let list = r.h > 84.0 + 6.0 * LINE;
    let mut area = r;
    let head = if list { area.cut_top(72.0) } else { area };
    let mut inner = head.centered(head.w, head.h.min(72.0));
    let ring = inner.cut_left(56.0_f32.min(inner.h));
    ui.arc(ring.center(), ring.w / 2.0 - 3.0, 0.0, 0.999, 5.0, s.surface_container_highest);
    ui.arc(ring.center(), ring.w / 2.0 - 3.0, 0.0, m.passed.clamp(0.01, 0.999), 5.0, s.primary);
    ui.icon(ring, Icon::MOSQUE, 24.0, 1.0, s.on_surface_variant);
    inner.cut_left(14.0);
    let b = inner.centered(inner.w, 50.0);
    let title = if b.w > 130.0 { format!("{} {}", m.next.name(), clock_text(cx, m.next_at)) } else { m.next.name().to_owned() };
    ui.text(rect(b.x, b.y, b.w, 28.0), &title, text::TITLE_LARGE, s.on_surface, Align::Start);
    ui.text(rect(b.x, b.y + 28.0, b.w, 22.0), &wait_text(m.wait), text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
    if list {
        area.cut_top(8.0);
        let times = day(cx, date_of(&now)).unwrap_or_default();
        let row = (area.h / 6.0).min(44.0);
        for (prayer, at) in Prayer::ALL.into_iter().zip(times) {
            let line = area.cut_top(row);
            let on = m.current == Some(prayer);
            let color = if on { s.primary } else { s.on_surface };
            let style = if on { text::TITLE_SMALL.emphasized() } else { text::BODY_LARGE };
            ui.text(line, prayer.name(), style, color, Align::Start);
            ui.text(line, &at.map_or_else(|| "–".to_owned(), |m| clock_text(cx, m)), style, color, Align::End);
        }
    }
    ui.wake_after(next_minute(&now));
}

// ---- panel ---------------------------------------------------------------------------------

#[derive(Default)]
pub struct PrayerState {
    month: bool,
}

const PAD: f32 = 20.0;
const WIDTH: f32 = 400.0;
const ROW: f32 = 46.0;
/// Row of the month table.
const LINE: f32 = 30.0;
const MONTH: &str = "prayer-month-scroll";

pub fn panel_size(cx: &Cx, state: &PrayerState) -> (f32, f32) {
    match (cx.config.location.is_some(), state.month) {
        (false, _) => (WIDTH, 288.0),
        (true, false) => (WIDTH, 2.0 * PAD + 124.0 + 60.0 + 6.0 * (ROW + 2.0) + 12.0 + 64.0),
        (true, true) => (WIDTH, 640.0),
    }
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, st: &mut PrayerState, r: Rect) {
    let now = cx.zone.now();
    let Some(place) = cx.config.location.clone() else {
        return set_up(
            ui,
            cx,
            r,
            Icon::MOSQUE,
            "No place chosen",
            "Times are calculated on this computer for the place you choose.",
            Page::Prayer,
        );
    };
    if st.month {
        return month(ui, cx, st, r, &now);
    }
    let s = ui.s;
    let today = date_of(&now);
    let state = moment(cx, &now);
    let mut area = r.inset(PAD);

    let hero = area.cut_top(124.0);
    ui.fill(hero, shape::XL, s.primary_container);
    let mut inner = hero.inset(20.0);
    if let Some(m) = &state {
        let c = inner.cut_right(84.0).center();
        ui.arc(c, 38.0, 0.0, 0.999, 6.0, s.on_primary_container.alpha(0.16));
        let passed = ui.spring(id("prayer-ring"), 0, m.passed, motion::SLOW_SPATIAL).clamp(0.01, 0.999);
        ui.arc(c, 38.0, 0.0, passed, 6.0, s.primary);
        ui.icon(rect(c.x - 16.0, c.y - 16.0, 32.0, 32.0), Icon::MOSQUE, 32.0, 1.0, s.on_primary_container);
        let soft = s.on_primary_container.alpha(0.8);
        let caption = m.current.map_or_else(|| "Next prayer".to_owned(), |p| format!("Now {}, next", p.name()));
        ui.text(inner.cut_top(20.0), &caption, text::LABEL_LARGE, soft, Align::Start);
        let title = format!("{} {}", m.next.name(), clock_text(cx, m.next_at));
        ui.text(inner.cut_top(40.0), &title, text::HEADLINE_MEDIUM.emphasized(), s.on_primary_container, Align::Start);
        ui.text(inner.cut_top(22.0), &wait_text(m.wait), text::BODY_LARGE, soft, Align::Start);
    } else {
        let help = "The sun does not rise or set here today, and the calculation has no rule for that.";
        ui.paragraph(inner, help, text::BODY_MEDIUM, s.on_primary_container, Align::Start, 3);
    }

    let mut dates = area.cut_top(60.0);
    let table = dates.cut_right(40.0);
    let (year, month, day_number) = hijri(today, cx.config.prayers.hijri_adjust);
    let hijri_text = format!("{day_number} {} {year}", HIJRI_MONTHS[(month as usize - 1).min(11)]);
    let block = dates.centered(dates.w - 4.0, 42.0);
    ui.text(rect(block.x, block.y, block.w, 22.0), &hijri_text, text::TITLE_SMALL, s.on_surface, Align::Start);
    // Without this hint the countdown and the clock of the computer would seem to disagree.
    let elsewhere = if cx.zone.is_elsewhere() { " time" } else { "" };
    let line = format!("{} · {}{elsewhere}", time::date_text(&now, "ddd, d MMMM"), place.name);
    ui.text(rect(block.x, block.y + 22.0, block.w, 20.0), &line, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
    if ui.icon_button(id("prayer-month"), table.centered(40.0, 40.0), Icon::CALENDAR_MONTH, "Whole month", Emphasis::Tonal, None).clicked {
        st.month = true;
        // A few days before today stay visible above it.
        ui.scroll_to(id(MONTH), (f32::from(now.wDay) - 5.0) * LINE);
        ui.redraw();
    }

    let times = day(cx, today).unwrap_or_default();
    let current = state.and_then(|m| m.current);
    let passed_until = minutes(&now);
    for (i, prayer) in Prayer::ALL.into_iter().enumerate() {
        let row = area.cut_top(ROW);
        area.cut_top(2.0);
        let on = current == Some(prayer) && times[i].is_some_and(|m| m <= passed_until);
        let corners = Ui::group_shape(i, 6);
        ui.fill(row, corners, if on { s.secondary_container } else { s.surface_container_highest.alpha(0.55) });
        let color = if on { s.on_secondary_container } else { s.on_surface };
        let dim = if !on && times[i].is_some_and(|m| m <= passed_until) { 0.6 } else { 1.0 };
        let mut inner = row.inset_xy(16.0, 0.0);
        ui.with_alpha(dim, |ui| {
            let icon = match prayer {
                Prayer::Fajr | Prayer::Isha => Icon::CLEAR_NIGHT,
                Prayer::Sunrise | Prayer::Maghrib => Icon::WB_TWILIGHT,
                Prayer::Dhuhr | Prayer::Asr => Icon::SUNNY,
            };
            ui.icon(inner.cut_left(22.0), icon, 20.0, 1.0, if on { color } else { s.on_surface_variant });
            inner.cut_left(14.0);
            let style = if on { text::TITLE_SMALL.emphasized() } else { text::BODY_LARGE };
            ui.text(inner, prayer.name(), style, color, Align::Start);
            let at = times[i].map_or_else(|| "–".to_owned(), |m| clock_text(cx, m));
            ui.text(inner, &at, style, color, Align::End);
        });
    }

    area.cut_top(12.0);
    let foot = area.cut_top(64.0);
    ui.fill(foot, shape::L_INCREASED, s.surface_container_highest.alpha(0.55));
    let mut inner = foot.inset_xy(16.0, 0.0);
    let bearing = qibla(Place { latitude: place.latitude, longitude: place.longitude });
    let dial = inner.cut_left(40.0).centered(40.0, 40.0);
    ui.circle(dial.center(), 20.0, s.tertiary_container);
    ui.with_turn(bearing as f32 / 360.0, dial.center(), |ui| ui.icon(dial, Icon::NAVIGATION, 22.0, 1.0, s.on_tertiary_container));
    inner.cut_left(14.0);
    let block = inner.centered(inner.w, 42.0);
    ui.text(rect(block.x, block.y, block.w, 22.0), "Qibla", text::TITLE_SMALL, s.on_surface, Align::Start);
    let direction = format!("{bearing:.0}° {} from north", compass(bearing));
    ui.text(rect(block.x, block.y + 22.0, block.w, 20.0), &direction, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
    ui.wake_after(next_minute(&now));
}

/// Panel content while something has to be set up first.
pub fn set_up(ui: &mut Ui, cx: &mut Cx, r: Rect, icon: Icon, title: &str, help: &str, page: Page) {
    let mut area = r.inset(PAD);
    let foot = area.cut_bottom(48.0);
    empty(ui, area, icon, title, help);
    let label = "Open settings";
    let w = ui.button_width(label, true);
    if ui.button(id("set-up"), foot.centered(w, 40.0), label, Some(Icon::SETTINGS), Emphasis::Filled).clicked {
        cx.act(Action::Settings(page));
        cx.act(Action::ClosePanel);
    }
}

pub fn compass(degrees: f64) -> &'static str {
    ["N", "NE", "E", "SE", "S", "SW", "W", "NW"][((degrees.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8]
}

fn month(ui: &mut Ui, cx: &mut Cx, st: &mut PrayerState, r: Rect, now: &SYSTEMTIME) {
    let s = ui.s;
    let mut area = r.inset(PAD);
    let mut head = area.cut_top(48.0);
    if ui.icon_button(id("month-close"), head.cut_left(40.0).centered(40.0, 40.0), Icon::ARROW_BACK, "Back", Emphasis::Plain, None).clicked
    {
        st.month = false;
        ui.redraw();
    }
    head.cut_left(8.0);
    ui.text(head, &time::date_text(now, "MMMM yyyy"), text::TITLE_LARGE, s.on_surface, Align::Start);
    let names = area.cut_top(28.0);
    let column = |r: Rect, i: usize| {
        let first = 34.0;
        if i == 0 {
            rect(r.x, r.y, first, r.h)
        } else {
            rect(r.x + first + (i - 1) as f32 * (r.w - first) / 6.0, r.y, (r.w - first) / 6.0, r.h)
        }
    };
    for (i, p) in Prayer::ALL.into_iter().enumerate() {
        ui.text(column(names, i + 1), p.name(), text::LABEL_SMALL, s.primary, Align::Center);
    }
    let days = time::days_in_month(i32::from(now.wYear), u32::from(now.wMonth));
    ui.scroll(id(MONTH), area, days as f32 * LINE, |ui, c| {
        for d in 1..=days {
            let row = rect(c.x, c.y + (d - 1) as f32 * LINE, c.w - 10.0, LINE);
            if row.bottom() < area.y || row.y > area.bottom() {
                continue;
            }
            let today = d == u32::from(now.wDay);
            if today {
                ui.fill(row, shape::S, s.secondary_container);
            }
            let color = if today { s.on_secondary_container } else { s.on_surface };
            let label = d.to_string();
            // One element per row, so that a screen reader can walk the days.
            let blank = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
            ui.interact(id(("prayer-day", d)), row, Sense::HOVER, blank);
            ui.text(column(row, 0), &label, text::LABEL_LARGE, color, Align::Center);
            let date = Date { day: d, ..date_of(now) };
            for (i, m) in day(cx, date).unwrap_or_default().into_iter().enumerate() {
                let at = m.map_or_else(|| "–".to_owned(), |m| clock_text(cx, m));
                ui.text(column(row, i + 1), &at, text::BODY_SMALL, color, Align::Center);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Day = [Some(300), Some(400), Some(720), Some(900), Some(1000), Some(1100)];

    #[test]
    fn finds_the_current_and_the_next_prayer() {
        let at = |now| locate([(DAY, 60); 3], (now, 60)).unwrap();
        // Before Fajr it is still yesterday's Isha.
        assert_eq!((at(10).current, at(10).next, at(10).next_at), (Some(Prayer::Isha), Prayer::Fajr, 300));
        assert_eq!(at(300).current, Some(Prayer::Fajr));
        assert_eq!(at(300).next, Prayer::Dhuhr);
        assert_eq!((at(500).current, at(500).next), (None, Prayer::Dhuhr));
        assert_eq!((at(1200).current, at(1200).next, at(1200).next_at), (Some(Prayer::Isha), Prayer::Fajr, 300));
        assert_eq!(at(1200).wait, 540);
        assert!((at(950).passed - 0.5).abs() < 0.01);
    }

    #[test]
    fn isha_after_midnight_and_missing_times_are_handled() {
        let mut late = DAY;
        late[5] = Some(1450);
        let at = |now| locate([(late, 0); 3], (now, 0)).unwrap();
        assert_eq!((at(5).current, at(5).next, at(5).next_at, at(5).wait), (Some(Prayer::Maghrib), Prayer::Isha, 1450, 5));
        assert_eq!(at(20).current, Some(Prayer::Isha));
        assert_eq!(locate([([None; 6], 0); 3], (100, 0)), None);
        let only = [None, None, Some(720), None, None, None];
        assert_eq!(locate([(only, 0); 3], (800, 0)).unwrap().wait, 1360);
    }

    #[test]
    fn a_notice_also_comes_for_isha_after_midnight() {
        let mut late = DAY;
        late[5] = Some(1475);
        assert_eq!(beginning(late, late, 35), Some((Prayer::Isha, true)));
        assert_eq!(beginning(late, late, 300), Some((Prayer::Fajr, false)));
        assert_eq!(beginning(late, late, 400), None, "sunrise is no prayer");
        assert_eq!(beginning(DAY, DAY, 1100), Some((Prayer::Isha, false)));
        assert_eq!(beginning([None; 6], [None; 6], 5), None);
    }

    #[test]
    fn the_countdown_is_right_in_the_night_when_the_clocks_change() {
        // 23:00 in winter time; Fajr is at 05:00 by the new clock, five hours away and not six.
        let spring = locate([(DAY, 0), (DAY, 0), (DAY, 60)], (1380, 0)).unwrap();
        assert_eq!((spring.next_at, spring.wait), (300, 300));
        let autumn = locate([(DAY, 60), (DAY, 60), (DAY, 0)], (1380, 60)).unwrap();
        assert_eq!((autumn.next_at, autumn.wait), (300, 420));
    }

    #[test]
    fn texts() {
        assert_eq!([wait_text(5), wait_text(60), wait_text(125)], ["in 5 min", "in 1 h", "in 2 h 5 min"]);
        assert_eq!([compass(0.0), compass(118.0), compass(350.0), compass(359.9)], ["N", "SE", "N", "N"]);
    }
}
