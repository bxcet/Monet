//! Notifications: the bell on the taskbar, the panel with all of them, and Monet's own banners.
//!
//! Windows has no way for other programs to stop its banners. So Monet shows its own only while Do Not Disturb keeps
//! those of Windows away, and only when the user has asked for it.

use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use monet_material::{Color, motion, shape, text};
use monet_platform::{
    icons::IconSource,
    notifications::{Access, Notification, NotificationState},
};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, Window, id, rect};
use windows::Win32::{Foundation::POINT, UI::WindowsAndMessaging::GetCursorPos};

use crate::{
    app::double_click_time,
    bar::{WIDE, fits, lines, pill},
    clip::ago,
    cx::{Action, Cx, Panel},
    panels::empty,
    settings::Page,
    time,
};

fn state(cx: &Cx) -> Arc<NotificationState> {
    cx.notifications.as_ref().map(|n| n.state()).unwrap_or_default()
}

fn unseen(cx: &Cx, s: &NotificationState) -> usize {
    cx.seen_notifications.as_ref().map_or(0, |seen| s.items.iter().filter(|n| !seen.contains(&n.id)).count())
}

/// Programs without a proper registration have no name in Windows.
fn sender(n: &Notification) -> &str {
    if n.app_name.is_empty() { "Other programs" } else { &n.app_name }
}

/// What the list of programs without banners holds.
fn mute_key(n: &Notification) -> &str {
    if n.app.is_empty() { sender(n) } else { &n.app }
}

fn draw_sender(ui: &mut Ui, cx: &mut Cx, n: &Notification, r: Rect) {
    if n.app.is_empty() {
        ui.icon(r, Icon::NOTIFICATIONS, r.w * 0.85, 1.0, ui.s.on_surface_variant);
    } else {
        cx.draw_icon(ui, &IconSource::App(n.app.clone()), r);
    }
}

// ---- widget --------------------------------------------------------------------------------

pub fn widget(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let all = state(cx);
    let new = unseen(cx, &all);
    let label = match (all.access, new) {
        (Access::Denied, _) => "Notifications: not allowed yet".to_owned(),
        (_, 0) => "Notifications".to_owned(),
        (_, n) => format!("Notifications: {n} new"),
    };
    let resp = ui.interact(id("notifications"), r, Sense::CLICK, Info::button(&label));
    pill(ui, cx, &resp, r, "notifications", Color::TRANSPARENT);
    let s = ui.s;
    let r = if r.w >= WIDE && fits(ui, r.w - 66.0, "Notifications") {
        let mut inner = r.inset_xy(14.0, 0.0);
        let icon = inner.cut_left(22.0);
        inner.cut_left(16.0);
        let sub = match (all.access, new) {
            (Access::Denied, _) => "Not allowed yet".to_owned(),
            (_, 0) if all.quiet => "Do not disturb".to_owned(),
            (_, 0) => "Nothing new".to_owned(),
            (_, n) => format!("{n} new"),
        };
        lines(ui, inner, "Notifications", &sub);
        icon
    } else {
        r
    };
    ui.icon(r, if all.quiet { Icon::DO_NOT_DISTURB_ON } else { Icon::NOTIFICATIONS }, 22.0, f32::from(u8::from(new > 0)), s.on_surface);
    let shown = ui.spring(resp.id, 20, f32::from(u8::from(new > 0)), motion::FAST_SPATIAL).max(0.0);
    if shown > 0.01 {
        let c = r.center();
        let words = if new > 99 { "99".to_owned() } else { new.max(1).to_string() };
        let w = (ui.gfx.measure(&words, text::LABEL_SMALL) + 8.0).max(16.0) * shown;
        let badge = rect(c.x + 9.0 - w / 2.0 + (w - 16.0 * shown) / 2.0, c.y - 9.0 - 8.0 * shown, w, 16.0 * shown);
        ui.fill(badge, badge.h / 2.0, s.error);
        if shown > 0.8 {
            ui.text(badge, &words, text::LABEL_SMALL, s.on_error, Align::Center);
        }
    }
    cx.tip(resp.id, label);
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Notifications, r));
    }
}

// ---- panel ---------------------------------------------------------------------------------

#[derive(Default)]
pub struct NotifyState {
    /// Notifications that are shown in full.
    open: HashSet<u32>,
    sure: bool,
}

const PAD: f32 = 16.0;
const HEAD: f32 = 48.0;
const GROUP: f32 = 44.0;
const INSET: f32 = 14.0;

pub fn panel_size(cx: &Cx) -> (f32, f32) {
    let count = state(cx).items.len();
    (424.0, if count == 0 { 300.0 } else { (200.0 + count as f32 * 100.0).min(680.0) })
}

/// By program, the one with the newest notification first.
fn groups(items: &[Notification]) -> Vec<Vec<&Notification>> {
    let mut all: Vec<Vec<&Notification>> = vec![];
    for n in items {
        match all.iter_mut().find(|g| (&g[0].app, &g[0].app_name) == (&n.app, &n.app_name)) {
            Some(g) => g.push(n),
            None => all.push(vec![n]),
        }
    }
    all
}

/// Height of title and text of a notification, and whether the text is longer than what is shown.
fn measure(ui: &Ui, n: &Notification, w: f32, open: bool) -> (f32, bool) {
    let full = ui.paragraph_height(w, &n.body, text::BODY_MEDIUM, 12);
    let short = full.min(2.0 * text::BODY_MEDIUM.line);
    let long = full > short + 1.0;
    (
        22.0 + if n.body.is_empty() {
            0.0
        } else if open {
            full
        } else {
            short
        },
        long,
    )
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, st: &mut NotifyState, r: Rect) {
    let s = ui.s;
    let all = state(cx);
    let mut area = r.inset(PAD);
    let mut head = area.cut_top(HEAD);
    head.h -= 8.0;
    head.cut_left(4.0);
    let label = if all.quiet { "Do Not Disturb is on" } else { "Do Not Disturb is off" };
    let quiet = head.cut_right(40.0);
    if ui.icon_button(id("notify-quiet"), quiet, Icon::DO_NOT_DISTURB_ON, label, Emphasis::Tonal, Some(all.quiet)).clicked {
        cx.act(Action::Open("ms-settings:notifications".into()));
        cx.act(Action::ClosePanel);
    }
    head.cut_right(4.0);
    let label = "Notification settings";
    if ui.icon_button(id("notify-settings"), head.cut_right(40.0), Icon::SETTINGS, label, Emphasis::Plain, None).clicked {
        cx.act(Action::Settings(Page::Notifications));
        cx.act(Action::ClosePanel);
    }
    head.cut_right(4.0);
    ui.text(head, "Notifications", text::TITLE_LARGE, s.on_surface, Align::Start);
    match all.access {
        Access::Denied => {
            let mut foot = area.cut_bottom(48.0);
            let label = "Open the privacy settings";
            let w = ui.button_width(label, true);
            foot = foot.centered(w, 40.0);
            if ui.button(id("notify-access"), foot, label, Some(Icon::SETTINGS), Emphasis::Filled).clicked {
                cx.act(Action::Open("ms-settings:privacy-notifications".into()));
                cx.act(Action::ClosePanel);
            }
            let help = "Windows has to let desktop programs read them. It is a switch in its privacy settings.";
            return empty(ui, area, Icon::NOTIFICATIONS, "Not allowed yet", help);
        }
        Access::Unknown => return empty(ui, area, Icon::NOTIFICATIONS, "Notifications", "Asking Windows…"),
        Access::Allowed if all.items.is_empty() => {
            return empty(ui, area, Icon::NOTIFICATIONS, "All done", "New notifications show up here.");
        }
        Access::Allowed => {}
    }
    let mut foot = area.cut_bottom(48.0);
    foot.cut_top(8.0);
    let label = if st.sure { "Clear them in Windows too" } else { "Clear all" };
    let w = ui.button_width(label, true);
    let style = if st.sure { Emphasis::Filled } else { Emphasis::Plain };
    if ui.button(id("notify-clear"), foot.cut_right(w), label, Some(Icon::DELETE), style).clicked {
        if let (true, Some(service)) = (st.sure, &cx.notifications) {
            // Exactly those that are shown, not what arrived a moment ago.
            service.remove(all.items.iter().map(|n| n.id).collect());
        }
        st.sure = !st.sure;
        ui.ignore_presses(Duration::from_millis(double_click_time()));
        ui.redraw();
    }

    let groups = groups(&all.items);
    let w = area.w - 2.0 * INSET - 36.0;
    let sizes: Vec<Vec<(f32, bool)>> =
        groups.iter().map(|g| g.iter().map(|n| measure(ui, n, w, st.open.contains(&n.id))).collect()).collect();
    let tall = |g: &Vec<(f32, bool)>| GROUP + g.iter().map(|s| s.0 + 18.0).sum::<f32>() + 6.0;
    let height = sizes.iter().map(|g| tall(g) + 8.0).sum::<f32>();
    let mut gone = vec![];
    ui.scroll(id("notify-list"), area, height, |ui, mut c| {
        for (g, sizes) in groups.iter().zip(&sizes) {
            let card = c.cut_top(tall(sizes));
            c.cut_top(8.0);
            // Long lists would be drawn in full otherwise.
            if card.bottom() >= area.y && card.y <= area.bottom() {
                group(ui, cx, st, g, sizes, card, &mut gone);
            }
        }
    });
    if !gone.is_empty()
        && let Some(service) = &cx.notifications
    {
        service.remove(gone);
        // Another notification lies under the pointer now.
        ui.ignore_presses(Duration::from_millis(double_click_time()));
        ui.redraw();
    }
}

fn group(ui: &mut Ui, cx: &mut Cx, st: &mut NotifyState, g: &[&Notification], sizes: &[(f32, bool)], card: Rect, gone: &mut Vec<u32>) {
    let s = ui.s;
    let first = g[0];
    let name = sender(first).to_owned();
    let key = (first.app.clone(), first.app_name.clone());
    ui.fill(card, shape::L_INCREASED, s.surface_container_highest.alpha(0.55));
    let mut inner = card.inset_xy(INSET, 0.0);
    let mut head = inner.cut_top(GROUP);
    let label = format!("Remove all of {name}");
    if ui
        .icon_button(id(("notify-group", &key)), head.cut_right(32.0).centered(32.0, 32.0), Icon::CLOSE, &label, Emphasis::Plain, None)
        .clicked
    {
        gone.extend(g.iter().map(|n| n.id));
    }
    let mute = mute_key(first).to_owned();
    let muted = cx.config.notifications.muted.contains(&mute);
    let label = if muted { "Show banners again" } else { "No banners" };
    let at = head.cut_right(32.0).centered(32.0, 32.0);
    if ui
        .icon_button(id(("notify-mute", &key)), at, Icon::VISIBILITY_OFF, &format!("{label}: {name}"), Emphasis::Plain, Some(muted))
        .clicked
    {
        let list = &mut cx.config.notifications.muted;
        list.retain(|m| *m != mute);
        if !muted {
            list.push(mute);
        }
        cx.act(Action::ConfigChanged);
    }
    draw_sender(ui, cx, first, head.cut_left(20.0).centered(20.0, 20.0));
    head.cut_left(10.0);
    let title = if g.len() > 1 { format!("{name} · {}", g.len()) } else { name.clone() };
    ui.text(head, &title, text::LABEL_LARGE, s.on_surface_variant, Align::Start);
    for (n, (tall, long)) in g.iter().zip(sizes) {
        let r = inner.cut_top(tall + 18.0);
        let row = rect(card.x + 4.0, r.y, card.w - 8.0, r.h);
        // Not every sender is a program that can be started. The texts are read out in any case.
        if cx.app(&n.app).is_some() {
            let resp = ui.interact(id(("notify", n.id)), row, Sense::CLICK, Info::button(&format!("Open {name} for {}", n.title)));
            ui.state_layer(&resp, row, shape::M, s.on_surface);
            if resp.clicked {
                cx.act(Action::Launch(n.app.clone()));
                cx.act(Action::ClosePanel);
            }
        }
        let mut words = rect(r.x, r.y + 8.0, r.w, *tall);
        let side = words.cut_right(36.0);
        let close = rect(side.right() - 28.0, r.y + 4.0, 28.0, 28.0);
        if ui.icon_button(id(("notify-x", n.id)), close, Icon::CLOSE, &format!("Remove {}", n.title), Emphasis::Plain, None).clicked {
            gone.push(n.id);
        }
        let open = st.open.contains(&n.id);
        if *long {
            let at = rect(side.right() - 28.0, r.y + 34.0, 28.0, 28.0);
            let (icon, label) = if open { (Icon::EXPAND_LESS, "Show less of") } else { (Icon::EXPAND_MORE, "Show all of") };
            if ui.icon_button(id(("notify-more", n.id)), at, icon, &format!("{label} {}", n.title), Emphasis::Plain, None).clicked {
                if !st.open.remove(&n.id) {
                    st.open.insert(n.id);
                }
                ui.redraw();
            }
        }
        let line = words.cut_top(22.0);
        let when = ago(time::unix_now() - n.at);
        let used = ui.gfx.measure(&when, text::BODY_SMALL) + 8.0;
        ui.text(line, &when, text::BODY_SMALL, s.on_surface_variant, Align::End);
        ui.text(rect(line.x, line.y, line.w - used, line.h), &n.title, text::TITLE_SMALL, s.on_surface, Align::Start);
        ui.paragraph(words, &n.body, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, if open { 12 } else { 2 });
    }
}

// ---- banners -------------------------------------------------------------------------------

pub struct Banners {
    pub window: Window,
    /// The newest first, with the time at which each one goes, and until when the mouse can keep it.
    cards: Vec<(Notification, Instant, Instant)>,
}

const MOST: usize = 3;
/// A finger leaves the pointer where it was, so hovering has an end.
const LONGEST: Duration = Duration::from_secs(60);
const BANNER: f32 = 380.0;

/// Which of these are new and may be shown. `told` holds all that were there before.
pub fn fresh(s: &NotificationState, told: &mut Option<HashSet<u32>>, muted: &[String], enabled: bool) -> Vec<Notification> {
    let now: HashSet<u32> = s.items.iter().map(|n| n.id).collect();
    if s.access != Access::Allowed {
        return vec![];
    }
    // The first list holds what came while Monet did not run.
    let Some(before) = told.replace(now) else { return vec![] };
    let wanted = |n: &&Notification| enabled && s.quiet && !before.contains(&n.id) && !muted.iter().any(|m| m == mute_key(n));
    s.items.iter().filter(wanted).take(MOST).cloned().collect()
}

impl Banners {
    pub fn new(window: Window) -> Self {
        Self { window, cards: vec![] }
    }

    pub fn add(&mut self, new: Vec<Notification>, until: Instant) {
        self.cards.splice(0..0, new.into_iter().map(|n| (n, until, until + LONGEST)));
        self.cards.truncate(MOST);
        self.window.dirty = true;
    }

    /// Takes away what was removed or has been there long enough. While the mouse is on them nothing goes. Returns when to
    /// look again, or `None` when all are gone.
    pub fn next(&mut self, s: &NotificationState, now: Instant) -> Option<Instant> {
        let (area, mut p) = (self.window.area(), POINT::default());
        // SAFETY: plain query.
        let known = unsafe { GetCursorPos(&mut p) }.is_ok();
        let over = known && (area.left..area.right).contains(&p.x) && (area.top..area.bottom).contains(&p.y);
        let count = self.cards.len();
        for (_, until, last) in &mut self.cards {
            if over {
                *until = (*until).max(now + Duration::from_secs(2)).min(*last);
            }
        }
        self.cards.retain(|(n, until, _)| *until > now && s.items.iter().any(|i| i.id == n.id));
        self.window.dirty |= self.cards.len() != count;
        self.cards.iter().map(|c| c.1).min()
    }

    pub fn hide(&mut self, id: u32) {
        self.cards.retain(|c| c.0.id != id);
        self.window.dirty = true;
    }

    /// Size in dp.
    pub fn size(&self) -> (f32, f32) {
        (BANNER, self.cards.iter().map(|c| card_height(&c.0) + 8.0).sum::<f32>() - 8.0)
    }

    pub fn split(&mut self) -> (&mut Window, impl Iterator<Item = &Notification>) {
        (&mut self.window, self.cards.iter().map(|c| &c.0))
    }
}

fn card_height(n: &Notification) -> f32 {
    if n.body.is_empty() { 72.0 } else { 104.0 }
}

pub fn draw_banners<'a>(ui: &mut Ui, cx: &mut Cx, cards: impl Iterator<Item = &'a Notification>) {
    let s = ui.s;
    let mut area = ui.bounds;
    let hidden = cx.config.notifications.hide_text;
    for n in cards {
        let r = area.cut_top(card_height(n));
        area.cut_top(8.0);
        let key = id(("banner", n.id));
        let t = ui.spring_from(key, 0, 0.0, 1.0, motion::DEFAULT_SPATIAL);
        let r = r.translate((1.0 - t) * 40.0, 0.0);
        ui.with_alpha(t.clamp(0.0, 1.0), |ui| {
            let (title, body) = if hidden { ("New notification", "") } else { (&n.title[..], &n.body[..]) };
            let info = Info { role: Role::Alert, label: &format!("{}: {title}. {body}", sender(n)), toggled: None, value: None };
            let resp = ui.interact(key, r, Sense::CLICK, info);
            ui.fill(r, shape::L_INCREASED, s.surface_container_high);
            ui.stroke(r.inset(0.5), shape::L_INCREASED, 1.0, s.outline_variant);
            ui.state_layer(&resp, r, shape::L_INCREASED, s.on_surface);
            let mut inner = r.inset_xy(16.0, 12.0);
            draw_sender(ui, cx, n, inner.cut_left(32.0).cut_top(32.0));
            inner.cut_left(14.0);
            let close = rect(r.right() - 40.0, r.y + 8.0, 32.0, 32.0);
            let hide = ui.icon_button(id(("banner-x", n.id)), close, Icon::CLOSE, "Hide", Emphasis::Plain, None).clicked;
            let mut line = inner.cut_top(18.0);
            line.cut_right(30.0);
            ui.text(line, sender(n), text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
            let mut line = inner.cut_top(22.0);
            line.cut_right(if title.len() > 30 { 30.0 } else { 0.0 });
            ui.text(line, title, text::TITLE_SMALL, s.on_surface, Align::Start);
            ui.paragraph(inner, body, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, 2);
            if hide || resp.clicked {
                cx.act(Action::HideBanner(n.id));
                // The next one moves to this place.
                ui.ignore_presses(Duration::from_millis(double_click_time()));
            }
            if resp.clicked && cx.app(&n.app).is_some() {
                cx.act(Action::Launch(n.app.clone()));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note(id: u32, app: &str) -> Notification {
        Notification { id, app: app.into(), app_name: app.into(), title: "t".into(), body: String::new(), at: i64::from(id) }
    }

    #[test]
    fn programs_are_in_the_order_of_their_newest() {
        let items = [note(5, "b"), note(4, "a"), note(3, "b"), note(2, ""), note(1, "a")];
        let ids: Vec<Vec<u32>> = groups(&items).iter().map(|g| g.iter().map(|n| n.id).collect()).collect();
        assert_eq!(ids, [vec![5, 3], vec![4, 1], vec![2]]);
    }

    #[test]
    fn only_new_ones_bring_a_banner_and_only_while_windows_is_quiet() {
        let list = |ids: &[u32], quiet| NotificationState {
            access: Access::Allowed,
            items: ids.iter().rev().map(|i| note(*i, if *i == 4 { "loud" } else { "a" })).collect(),
            quiet,
        };
        let ids = |v: Vec<Notification>| v.iter().map(|n| n.id).collect::<Vec<_>>();
        let mut told = None;
        assert!(fresh(&list(&[1, 2], true), &mut told, &[], true).is_empty(), "what was there before");
        assert_eq!(ids(fresh(&list(&[1, 2, 3], true), &mut told, &[], true)), [3]);
        assert!(fresh(&list(&[1, 2, 3], true), &mut told, &[], true).is_empty());
        assert!(fresh(&list(&[3, 4], true), &mut told, &["loud".into()], true).is_empty(), "muted");
        assert!(fresh(&list(&[3, 4, 5], false), &mut told, &[], true).is_empty(), "Windows shows it");
        assert!(fresh(&list(&[5, 6], true), &mut told, &[], false).is_empty(), "switched off");
        assert_eq!(ids(fresh(&list(&[6, 7, 8, 9, 10], true), &mut told, &[], true)), [10, 9, 8]);
        // While access is denied the list is empty, which must not make everything new afterwards.
        let denied = NotificationState { access: Access::Denied, ..Default::default() };
        assert!(fresh(&denied, &mut told, &[], true).is_empty());
        assert!(fresh(&list(&[9, 10], true), &mut told, &[], true).is_empty());
    }
}
