//! Usage limits of Claude and Codex: taskbar widget and panel.

use std::{collections::HashSet, sync::Arc, time::Duration};

use monet_material::{Color, motion, shape, text};
use monet_platform::usage::{Limit, Report, UsageState};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Sense, Ui, clipboard, id, rect};

use crate::{
    bar::{WIDE, lines, pill, wide},
    cx::{Action, Cx, Panel},
    time,
};

pub const CLAUDE_FILE: &str = "claude-usage.json";

fn state(cx: &Cx) -> Arc<UsageState> {
    cx.limits.as_ref().map(|u| u.state()).unwrap_or_default()
}

fn providers(s: &UsageState) -> [(&'static str, Icon, Option<&Report>); 2] {
    [("Claude", Icon::AUTO_AWESOME, s.claude.as_ref()), ("Codex", Icon::TERMINAL, s.codex.as_ref())]
}

/// What was reported for a window that is over says nothing about the one that runs now.
fn is_over(l: &Limit, now: i64) -> bool {
    l.resets_at.is_some_and(|r| r <= now)
}

/// The limit that will be reached first, as far as known.
fn tightest(r: &Report, now: i64) -> Option<&Limit> {
    r.limits.iter().filter(|l| !is_over(l, now)).max_by(|a, b| a.used.total_cmp(&b.used))
}

fn span(seconds: i64) -> String {
    match (seconds / 86_400, seconds / 3600 % 24, seconds / 60 % 60) {
        (0, 0, m) => format!("{m} min"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, h, _) => format!("{d} d {h} h"),
    }
}

fn percent(l: &Limit) -> String {
    format!("{:.0}%", l.used * 100.0)
}

// ---- widget --------------------------------------------------------------------------------

pub fn widget_width(cx: &Cx) -> f32 {
    let s = state(cx);
    match providers(&s).iter().filter(|p| p.2.is_some()).count() {
        0 => 44.0,
        n => 12.0 + 34.0 * n as f32,
    }
}

pub fn widget(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let (all, now) = (state(cx), time::unix_now());
    let known: Vec<_> = providers(&all).into_iter().filter_map(|(n, i, r)| Some((n, i, r?))).collect();
    let words = |(name, _, report): &(&str, Icon, &Report)| match tightest(report, now) {
        Some(l) => format!("{name}: {} {}", l.name, percent(l)),
        None => format!("{name}: no new report"),
    };
    let label =
        if known.is_empty() { "Usage of Claude and Codex".to_owned() } else { known.iter().map(words).collect::<Vec<_>>().join(" · ") };
    let resp = ui.interact(id("usage"), r, Sense::CLICK, Info::button(&label));
    pill(ui, cx, &resp, r, "usage", Color::TRANSPARENT);
    let s = ui.s;
    if known.is_empty() && r.w >= WIDE {
        wide(ui, r, Icon::SPEED, 0.0, "Claude and Codex", "No report yet");
    } else if known.is_empty() {
        ui.icon(r, Icon::SPEED, 22.0, 0.0, s.on_surface);
    }
    let mut inner = r.inset_xy(6.0, 0.0);
    let part = inner.w / known.len().max(1) as f32;
    if part < 110.0 {
        inner = r.centered(34.0 * known.len() as f32, r.h);
    }
    for (name, icon, report) in &known {
        let c = inner.cut_left(34.0).center();
        if part >= 110.0 {
            let sub = tightest(report, now).map_or_else(|| "No new report".to_owned(), |l| format!("{} {}", l.name, percent(l)));
            let mut words = inner.cut_left(part - 34.0);
            words.cut_left(6.0);
            lines(ui, words, name, &sub);
        }
        ui.arc(c, 13.0, 0.0, 0.999, 2.5, s.secondary_container);
        if let Some(l) = tightest(report, now) {
            let used = ui.spring(id(("usage-ring", name)), 0, l.used, motion::DEFAULT_EFFECTS).clamp(0.0, 0.999);
            ui.arc(c, 13.0, 0.0, used, 2.5, color(ui, cx, l));
        }
        ui.icon(rect(c.x - 7.0, c.y - 7.0, 14.0, 14.0), *icon, 14.0, 1.0, s.on_surface_variant);
    }
    cx.tip(resp.id, label);
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Usage, r));
    }
    wake_at_reset(ui, &all, now);
}

fn color(ui: &Ui, cx: &Cx, l: &Limit) -> Color {
    let warn = cx.config.usage.warn_at;
    if warn > 0 && l.used * 100.0 >= warn as f32 { ui.s.error } else { ui.s.primary }
}

/// The numbers change by themselves only when a window ends.
fn wake_at_reset(ui: &mut Ui, all: &UsageState, now: i64) {
    let reports = [&all.claude, &all.codex].into_iter().flatten();
    let next = reports.flat_map(|r| &r.limits).filter_map(|l| l.resets_at).filter(|r| *r > now).min();
    if let Some(next) = next {
        ui.wake_after(Duration::from_secs((next - now) as u64 + 1));
    }
}

// ---- panel ---------------------------------------------------------------------------------

const PAD: f32 = 20.0;
const HEAD: f32 = 52.0;
const LIMIT: f32 = 60.0;
const SET_UP: f32 = 136.0;
const NOTHING: f32 = 44.0;

pub fn panel_size(cx: &Cx) -> (f32, f32) {
    let body = |report: Option<&Report>, claude: bool| match report {
        Some(r) => r.limits.len() as f32 * LIMIT,
        None if claude => SET_UP,
        None => NOTHING,
    };
    let s = state(cx);
    (400.0, 2.0 * PAD + 2.0 * HEAD + body(s.claude.as_ref(), true) + body(s.codex.as_ref(), false) + 12.0)
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let (all, now) = (state(cx), time::unix_now());
    let s = ui.s;
    let mut area = r.inset(PAD);
    for (name, icon, report) in providers(&all) {
        let mut head = area.cut_top(HEAD);
        ui.icon(head.cut_left(24.0), icon, 24.0, 1.0, s.primary);
        head.cut_left(12.0);
        let title = report.and_then(|r| r.plan.as_ref()).map_or_else(|| name.to_owned(), |p| format!("{name} {}", capital(p)));
        ui.text(head, &title, text::TITLE_LARGE, s.on_surface, Align::Start);
        if let Some(report) = report {
            // The numbers are as old as the last use of the program, so their age is always shown.
            let age = (now - report.at).max(0);
            let age = if age < 60 { "just now".to_owned() } else { format!("{} ago", span(age)) };
            ui.text(head, &age, text::BODY_SMALL, s.on_surface_variant, Align::End);
            for l in &report.limits {
                limit(ui, cx, name, l, area.cut_top(LIMIT), now);
            }
        } else if name == "Claude" {
            set_up(ui, area.cut_top(SET_UP));
        } else {
            let help = "No limits found. Codex notes them when you use it with a ChatGPT plan.";
            ui.paragraph(area.cut_top(NOTHING), help, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, 2);
        }
        area.cut_top(12.0);
    }
    ui.wake_after(Duration::from_secs(30));
}

/// The widget on the desktop: as many limits as fit.
pub fn card(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let (all, now) = (state(cx), time::unix_now());
    let s = ui.s;
    let whole = r.inset(-16.0);
    let resp = ui.interact(id("open"), whole, Sense::CLICK, Info::button("Usage of Claude and Codex"));
    ui.state_layer(&resp, whole, shape::XL, s.on_surface);
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Usage, whole));
    }
    let mut area = r;
    let mut any = false;
    for (name, icon, report) in providers(&all) {
        let Some(report) = report else { continue };
        for l in &report.limits {
            if area.h < LIMIT - 8.0 {
                break;
            }
            any = true;
            let mut row = area.cut_top(LIMIT);
            ui.icon(row.cut_left(24.0).centered(24.0, 30.0), icon, 22.0, 1.0, s.primary);
            row.cut_left(12.0);
            limit(ui, cx, name, l, row, now);
        }
    }
    if !any {
        ui.icon(rect(r.x, r.y, 36.0, 36.0), Icon::SPEED, 36.0, 1.0, s.primary);
        let help = "No limits reported yet. Click to see how they get here";
        ui.paragraph(rect(r.x, r.y + 44.0, r.w, 40.0), help, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, 2);
    }
    ui.wake_after(Duration::from_secs(60));
}

fn capital(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

fn limit(ui: &mut Ui, cx: &Cx, provider: &str, l: &Limit, r: Rect, now: i64) {
    let s = ui.s;
    let over = is_over(l, now);
    let line = rect(r.x, r.y + 4.0, r.w, 22.0);
    ui.text(line, &l.name, text::BODY_LARGE, s.on_surface, Align::Start);
    ui.text(line, &if over { "–".to_owned() } else { percent(l) }, text::TITLE_MEDIUM, s.on_surface, Align::End);
    let bar = rect(r.x, r.y + 30.0, r.w, 6.0);
    ui.fill(bar, 3.0, s.secondary_container);
    let used = ui.spring(id(("usage-bar", provider, &l.name)), 0, if over { 0.0 } else { l.used }, motion::DEFAULT_EFFECTS);
    if used > 0.001 {
        ui.fill(rect(bar.x, bar.y, (bar.w * used.min(1.0)).max(6.0), 6.0), 3.0, color(ui, cx, l));
    }
    let sub = match l.resets_at {
        Some(_) if over => "Has reset since. No newer report".to_owned(),
        Some(at) => format!("Resets in {}", span(at - now)),
        None => String::new(),
    };
    ui.text(rect(r.x, r.y + 38.0, r.w, 18.0), &sub, text::BODY_SMALL, s.on_surface_variant, Align::Start);
}

/// The status line command for Claude Code. Forward slashes, because it runs in a shell where a backslash is special.
fn command() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    format!("\"{}\" --claude-status", exe.to_string_lossy().replace('\\', "/"))
}

fn set_up(ui: &mut Ui, mut r: Rect) {
    let help = "Claude Code reports its limits to a status line command. Make this one yours, or put it in front of the command \
                that you use already. Monet does not read your login.";
    ui.paragraph(r.cut_top(84.0), help, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start, 4);
    let label = "Copy the command";
    let w = ui.button_width(label, true);
    if ui.button(id("usage-command"), rect(r.x, r.y + 4.0, w, 40.0), label, Some(Icon::CONTENT_COPY), Emphasis::Tonal).clicked {
        clipboard::set_text(&command());
    }
}

// ---- warnings ------------------------------------------------------------------------------

/// A notice for limits that have just passed the mark. `told` remembers them, so that each window warns once.
pub fn warning(all: &UsageState, warn_at: u32, told: &mut HashSet<(String, Option<i64>)>, now: i64) -> Option<(String, String)> {
    if warn_at == 0 {
        return None;
    }
    told.retain(|t| t.1.is_none_or(|r| r > now));
    for (name, _, report) in providers(all) {
        let Some(report) = report.filter(|r| now - r.at < 3600) else { continue };
        for l in report.limits.iter().filter(|l| !is_over(l, now) && l.used * 100.0 >= warn_at as f32) {
            if told.insert((format!("{name} {}", l.name), l.resets_at)) {
                let resets = l.resets_at.map_or_else(String::new, |r| format!("Resets in {}", span(r - now)));
                return Some((format!("{name}: {} used ({})", percent(l), l.name), resets));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(at: i64, limits: &[(&str, f32, Option<i64>)]) -> Option<Report> {
        let limits = limits.iter().map(|(name, used, resets_at)| Limit { name: (*name).into(), used: *used, resets_at: *resets_at });
        Some(Report { limits: limits.collect(), plan: None, at })
    }

    #[test]
    fn a_window_that_is_over_says_nothing() {
        let r = report(0, &[("5 hours", 0.9, Some(100)), ("Week", 0.4, Some(900))]).unwrap();
        assert_eq!(tightest(&r, 99).unwrap().name, "5 hours");
        assert_eq!(tightest(&r, 100).unwrap().name, "Week");
        assert_eq!(tightest(&r, 900), None);
    }

    #[test]
    fn each_window_warns_once() {
        let mut told = HashSet::new();
        let at = |used, resets| UsageState { claude: report(1000, &[("5 hours", used, Some(resets))]), codex: None };
        assert_eq!(warning(&at(0.79, 9000), 80, &mut told, 1000), None);
        let text = warning(&at(0.8, 9000), 80, &mut told, 1000).unwrap();
        assert_eq!(text, ("Claude: 80% used (5 hours)".into(), "Resets in 2 h 13 min".into()));
        assert_eq!(warning(&at(0.95, 9000), 80, &mut told, 1000), None);
        assert!(warning(&at(0.95, 27_000), 80, &mut told, 1000).is_some());
        // Off, and a report from hours ago.
        assert_eq!(warning(&at(1.0, 50_000), 0, &mut told, 1000), None);
        assert_eq!(warning(&at(1.0, 50_000), 80, &mut told, 9000), None);
    }

    #[test]
    fn spans() {
        assert_eq!((span(59), span(7200), span(200_000)), ("0 min".into(), "2 h 0 min".into(), "2 d 7 h".into()));
    }
}
