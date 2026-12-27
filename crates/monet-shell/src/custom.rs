//! The text widget: words of the user, with names in braces that stand for live values.

use std::time::Duration;

use monet_material::{Color, text};
use monet_ui::{Align, Info, Rect, Sense, Ui, id};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use crate::{
    bar::pill,
    cx::{Action, Cx},
    prayer,
    settings::Page,
    time, weather,
};

pub const NAMES: &str = "{time} {date} {username} {hostname} {battery} {cpu} {ram} {weather} {next_prayer} {now_playing}";
const WIDEST: f32 = 360.0;

/// Replaces each known name once. What a value contains is never looked at again, so a song title in
/// braces stays a title.
fn expand(content: &str, value: impl Fn(&str) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = content;
    while let Some(start) = rest.find('{') {
        out += &rest[..start];
        rest = &rest[start..];
        let known = rest.find('}').and_then(|end| Some((end, value(&rest[1..end])?)));
        if let Some((end, value)) = known {
            out += &value;
            rest = &rest[end + 1..];
        } else {
            out.push('{');
            rest = &rest[1..];
        }
    }
    out + rest
}

/// The computer runs without a plug.
pub fn is_on_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: plain query.
    unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.ACLineStatus == 0
}

pub fn battery() -> Option<u8> {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: plain query.
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    // 255 means unknown, which is also the answer without a battery.
    (status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent)
}

fn value(cx: &Cx, name: &str) -> Option<String> {
    let none = || "–".to_owned();
    Some(match name {
        "time" => time::time_text(&time::now(), &cx.config.clock),
        "date" => time::date_text(&time::now(), "ddd, d MMM"),
        "username" => cx.user.name.clone(),
        "hostname" => std::env::var("COMPUTERNAME").unwrap_or_else(|_| none()),
        "battery" => battery().map_or_else(none, |b| format!("{b}%")),
        "cpu" => format!("{:.0}%", cx.stats.cpu * 100.0),
        "ram" => format!("{:.0}%", cx.stats.memory * 100.0),
        "weather" => weather::short(cx).unwrap_or_else(none),
        "next_prayer" => {
            prayer::moment(cx, &cx.zone.now()).map_or_else(none, |m| format!("{} {}", m.next.name(), prayer::clock_text(cx, m.next_at)))
        }
        "now_playing" => cx
            .track
            .as_ref()
            .map_or_else(none, |t| if t.artist.is_empty() { t.title.clone() } else { format!("{} – {}", t.title, t.artist) }),
        _ => return None,
    })
}

fn shown(cx: &Cx, content: &str) -> String {
    expand(content, |name| value(cx, name))
}

/// The processor and memory sampler has to run for these.
pub fn needs_stats(content: &str) -> bool {
    content.contains("{cpu}") || content.contains("{ram}")
}

pub fn widget_width(ui: &Ui, cx: &Cx) -> f32 {
    let t = &cx.config.text;
    (ui.gfx.measure(&shown(cx, &t.content), style(t.bold)).ceil() + 28.0).clamp(44.0, WIDEST)
}

fn style(bold: bool) -> monet_material::TextStyle {
    if bold { text::TITLE_SMALL.emphasized() } else { text::BODY_MEDIUM }
}

pub fn widget(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let t = cx.config.text.clone();
    let words = shown(cx, &t.content);
    let resp = ui.interact(id("text"), r, Sense::CLICK, Info::button(&words));
    pill(ui, cx, &resp, r, "text", Color::TRANSPARENT);
    let color = if t.accent { ui.s.primary } else { ui.s.on_surface };
    ui.text(r.inset_xy(13.0, 0.0), &words, style(t.bold), color, Align::Center);
    cx.tip(resp.id, if t.tooltip.is_empty() { words } else { shown(cx, &t.tooltip) });
    if resp.clicked {
        cx.act(if t.open.trim().is_empty() { Action::Settings(Page::Taskbar) } else { Action::Open(t.open.trim().to_owned()) });
    }
    // Everything else reports its changes. The time and what depends on it does not.
    if ["{time}", "{date}", "{battery}", "{next_prayer}"].iter().any(|n| t.content.contains(n)) {
        let now = time::now();
        let ms = u64::from(now.wMilliseconds);
        let seconds = cx.config.clock.seconds && t.content.contains("{time}");
        let left = if seconds { 1000 - ms } else { 60_000 - u64::from(now.wSecond) * 1000 - ms };
        ui.wake_after(Duration::from_millis(left + 5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_names_are_replaced_once() {
        let value = |n: &str| match n {
            "a" => Some("{b}".to_owned()),
            "b" => Some("B".to_owned()),
            _ => None,
        };
        assert_eq!(expand("x {a} {b}!", value), "x {b} B!");
        assert_eq!(expand("{c} {{b}} { {b", value), "{c} {B} { {b");
        assert_eq!(expand("é{b}😀", value), "éB😀");
        assert_eq!(expand("", value), "");
    }
}
