//! The taskbar view.

use std::time::Duration;

use monet_material::{Color, Scheme, motion, shape, text};
use monet_media::now_playing::{Command, Status};
use monet_platform::tray::TrayIcon;
use monet_ui::{Align, Emphasis, Icon, Id, Info, Rect, Response, Role, Sense, Ui, id, point, rect};

use crate::{
    clip,
    config::Widget,
    custom,
    cx::{Action, Cx, Group, Menu, Panel, item},
    display, notify, prayer, quick,
    settings::Page,
    shelf, time, timers, usage, weather,
};

const GAP: f32 = 8.0;
const APP: f32 = 48.0;
const TRAY: f32 = 32.0;
const MEDIA: f32 = 316.0;
const MEDIA_COMPACT: f32 = 100.0;
/// The button for Monet Music in it.
const MUSIC: f32 = 34.0;

/// Room between the outer edge and the bar in floating mode.
pub const FLOAT: f32 = 8.0;

pub fn draw(ui: &mut Ui, cx: &mut Cx, monitor: isize) {
    let s = ui.s;
    let floating = cx.config.taskbar.floating;
    let bar = if floating { ui.bounds.inset(FLOAT) } else { ui.bounds };
    let radius = if floating { shape::XL } else { 0.0 };
    ui.fill(bar, radius, s.surface_container);

    let blank = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    if ui.interact(id("bar"), bar, Sense::CLICK, blank).right_clicked {
        let at = ui.pointer().map_or(bar.center().x, |p| p.x);
        cx.act(Action::Toggle(Panel::Menu(bar_menu()), rect(at, bar.y, 0.0, bar.h)));
    }

    let inner = bar.inset_xy(GAP, 0.0);
    cx.tray_places.clear();
    let apps = cx.groups.len() as f32 * APP;
    let measured = |compact: bool| -> Zones {
        let shown = |w: &Widget| *w != Widget::Tray || !cx.tray.is_empty();
        cx.config.taskbar.zones().map(|z| z.iter().copied().filter(shown).map(|w| (w, width(w, ui, cx, compact, apps))).collect())
    };
    let mut zones = measured(false);
    if free(&zones, inner.w) < 0.0 {
        zones = measured(true);
    }
    let left_out = fit(&mut zones, inner.w);
    cx.left_out.insert(monitor, left_out);
    // Shown nowhere any more, not even on another display.
    let (places, out) = (&mut cx.places, &cx.left_out);
    places.retain(|w, _| !out.values().all(|o| o.contains(w)));
    let filled = cx.config.taskbar.fill;
    if filled {
        spread(&mut zones, inner.w);
    }
    let [left, center, right] = zones.each_ref().map(|z| total(z));
    let starts = [inner.x, center_start(inner, left, center, right), inner.right() - right];
    for (z, (zone, start)) in zones.iter().zip(starts).enumerate() {
        let mut x = start;
        for (i, (widget, w)) in zone.iter().enumerate() {
            // Neighbours glide when a widget grows, shrinks or moves.
            let key = id(("widget", widget));
            let at = ui.spring(key, 0, x, motion::DEFAULT_SPATIAL);
            if !filled {
                ui.snap(key, 1, *w);
            }
            let wide = ui.spring(key, 1, *w, motion::DEFAULT_SPATIAL);
            // At the end it reaches the edge, where the mouse stops by itself.
            let at_edge = *widget == Widget::ShowDesktop && z == 2 && i + 1 == zone.len();
            let wide = if at_edge { bar.right() - at } else { wide };
            draw_widget(ui, cx, *widget, rect(at, bar.y, wide, bar.h), monitor);
            x += w + GAP;
        }
    }
}

/// The three groups, each widget with its width.
type Zones = [Vec<(Widget, f32)>; 3];

fn total(zone: &[(Widget, f32)]) -> f32 {
    zone.iter().map(|w| w.1).sum::<f32>() + GAP * zone.len().saturating_sub(1) as f32
}

/// Room that is left between the widgets. Negative when they need more than there is.
fn free(zones: &Zones, room: f32) -> f32 {
    let count = zones.iter().map(Vec::len).sum::<usize>();
    room - zones.iter().flatten().map(|w| w.1).sum::<f32>() - GAP * count.saturating_sub(1) as f32
}

/// Makes the widgets fit. The app list gives way first, because it has an overflow menu. If that is not enough, some are left out: always
/// one of the widest group, from the side of the centre. Never Start, which leads to everything else.
fn fit(zones: &mut Zones, room: f32) -> Vec<Widget> {
    let mut out = vec![];
    loop {
        let over = -free(zones, room);
        if over <= 0.0 {
            return out;
        }
        let apps = zones.iter_mut().flatten().find(|w| w.0 == Widget::Apps);
        if let Some(apps) = apps.filter(|a| a.1 - APP >= over) {
            apps.1 -= over;
            return out;
        }
        let can_go = |w: &(Widget, f32)| w.0 != Widget::Start;
        let mut order = [1, 0, 2];
        order.sort_by(|a, b| total(&zones[*b]).total_cmp(&total(&zones[*a])));
        let next = order.into_iter().find_map(|z| {
            let i = if z == 2 { zones[z].iter().position(can_go) } else { zones[z].iter().rposition(can_go) };
            Some((z, i?))
        });
        let Some((z, i)) = next else { return out };
        out.push(zones[z].remove(i).0);
    }
}

/// Gives all the free room to the widgets that can use it, so that they are equally wide. None gets less than it needs.
fn spread(zones: &mut Zones, room: f32) {
    let mut left = free(zones, room);
    let grows = |w: Widget| !matches!(w, Widget::Start | Widget::Apps | Widget::Tray | Widget::ShowDesktop);
    let mut open: Vec<&mut f32> = zones.iter_mut().flatten().filter(|w| grows(w.0)).map(|w| &mut w.1).collect();
    left += open.iter().map(|w| **w).sum::<f32>();
    while !open.is_empty() {
        let part = left / open.len() as f32;
        let Some(i) = open.iter().position(|w| **w > part) else {
            open.into_iter().for_each(|w| *w = part);
            return;
        };
        left -= *open.remove(i);
    }
}

/// The centre group sits in the exact middle, unless a side group needs that space.
fn center_start(bar: Rect, left: f32, center: f32, right: f32) -> f32 {
    let ideal = bar.x + (bar.w - center) / 2.0;
    let low = bar.x + left + if left > 0.0 { GAP } else { 0.0 };
    let high = bar.right() - right - center - if right > 0.0 { GAP } else { 0.0 };
    ideal.min(high).max(low)
}

fn width(widget: Widget, ui: &Ui, cx: &Cx, compact: bool, apps: f32) -> f32 {
    match widget {
        Widget::Start => 48.0,
        Widget::Search if compact => 48.0,
        Widget::Search => 176.0,
        Widget::Apps => apps,
        Widget::NowPlaying if cx.track.is_none() => 44.0,
        Widget::NowPlaying => {
            let button = if cx.config.taskbar.music { MUSIC } else { 0.0 };
            button + if compact { MEDIA_COMPACT } else { MEDIA }
        }
        Widget::Tray => TRAY * tray_split(cx).0.len() as f32 + 36.0,
        Widget::Weather => weather::widget_width(cx),
        Widget::Prayer => prayer::widget_width(cx),
        Widget::QuickSettings => quick::widget_width(cx),
        Widget::Volume | Widget::Brightness => 76.0,
        Widget::System => 80.0,
        Widget::Timer => timers::widget_width(ui, cx),
        Widget::Text => custom::widget_width(ui, cx),
        Widget::Clipboard => clip::widget_width(cx),
        Widget::Shelf => shelf::widget_width(cx),
        Widget::Usage => usage::widget_width(cx),
        Widget::Clock => {
            let t = time::now();
            let time = ui.gfx.measure(&time::time_text(&t, &cx.config.clock), text::TITLE_SMALL.emphasized());
            let date = if cx.config.clock.date { ui.gfx.measure(&time::date_text(&t, DATE), text::LABEL_MEDIUM) } else { 0.0 };
            time.max(date).ceil() + 28.0
        }
        Widget::Notifications => 44.0,
        Widget::ShowDesktop => 20.0,
    }
}

const DATE: &str = "ddd, d MMM";

fn draw_widget(ui: &mut Ui, cx: &mut Cx, widget: Widget, r: Rect, monitor: isize) {
    let cell = r.centered(r.w, r.h - 12.0);
    cx.places.insert(widget, cell);
    match widget {
        Widget::Start => start(ui, cx, cell),
        Widget::Search => search(ui, cx, cell),
        Widget::Apps => app_list(ui, cx, r, monitor),
        Widget::NowPlaying => now_playing(ui, cx, cell),
        Widget::Tray => tray(ui, cx, cell),
        Widget::Weather => weather::widget(ui, cx, cell),
        Widget::Prayer => prayer::widget(ui, cx, cell),
        Widget::Brightness => display::widget(ui, cx, cell),
        Widget::QuickSettings => quick::widget(ui, cx, cell),
        Widget::Volume => volume(ui, cx, cell),
        Widget::System => system(ui, cx, cell),
        Widget::Timer => timers::widget(ui, cx, cell),
        Widget::Text => custom::widget(ui, cx, cell),
        Widget::Clipboard => clip::widget(ui, cx, cell),
        Widget::Shelf => shelf::widget(ui, cx, cell),
        Widget::Usage => usage::widget(ui, cx, cell),
        Widget::Notifications => notify::widget(ui, cx, cell),
        Widget::Clock => clock(ui, cx, cell),
        Widget::ShowDesktop => {
            let resp = ui.interact(id("desktop"), r, Sense::CLICK, Info::button("Show desktop"));
            ui.state_layer(&resp, cell, shape::S, ui.s.on_surface);
            ui.fill(r.centered(4.0, 20.0), 2.0, ui.s.outline);
            cx.tip(resp.id, "Show desktop");
            if resp.clicked {
                cx.act(Action::ShowDesktop);
            }
        }
    }
}

/// From this width on a widget has words beside its icon. Most get that wide only in a filled taskbar.
pub const WIDE: f32 = 136.0;

pub fn fits(ui: &Ui, width: f32, title: &str) -> bool {
    ui.gfx.measure(title, text::LABEL_LARGE) <= width
}

/// The icon and two lines of a widget that has the room, or only the icon.
pub fn wide(ui: &mut Ui, r: Rect, icon: Icon, fill: f32, title: &str, sub: &str) {
    if !fits(ui, r.w - 62.0, title) {
        return ui.icon(r, icon, 22.0, fill, ui.s.on_surface);
    }
    let mut inner = r.inset_xy(14.0, 0.0);
    ui.icon(inner.cut_left(22.0), icon, 22.0, fill, ui.s.on_surface);
    inner.cut_left(12.0);
    lines(ui, inner, title, sub);
}

/// A title with a second line. Without one, or when that would be cut off, it stands alone in the middle.
pub fn lines(ui: &mut Ui, r: Rect, title: &str, sub: &str) {
    let s = ui.s;
    if sub.is_empty() || ui.gfx.measure(sub, text::LABEL_MEDIUM) > r.w {
        ui.text(r, title, text::LABEL_LARGE, s.on_surface, Align::Start);
        return;
    }
    let block = r.centered(r.w, 34.0);
    ui.text(rect(block.x, block.y, block.w, 18.0), title, text::LABEL_LARGE, s.on_surface, Align::Start);
    ui.text(rect(block.x, block.y + 18.0, block.w, 16.0), sub, text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
}

/// Container of a widget that opens a panel. Tinted while its panel is open.
pub fn pill(ui: &mut Ui, cx: &Cx, resp: &Response, r: Rect, panel: &str, rest: Color) -> f32 {
    let open = cx.open == Some(panel);
    let t = ui.spring(resp.id, 10, f32::from(u8::from(open)), motion::DEFAULT_EFFECTS);
    let radius = ui.press_morph(resp, if open { shape::M } else { shape::FULL }, shape::S);
    // In a filled taskbar one sees how far each widget goes.
    let rest = if rest.a == 0.0 && cx.config.taskbar.fill { ui.s.surface_container_highest } else { rest };
    // A transparent rest colour must not fade through black.
    let to = ui.s.secondary_container;
    let from = if rest.a == 0.0 { to.alpha(0.0) } else { rest };
    ui.fill(r, radius, from.lerp(to, t));
    ui.state_layer(resp, r, radius, ui.s.on_surface);
    radius
}

fn start(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let resp = ui.interact(id("start"), r, Sense::CLICK, Info::button("Start"));
    let open = cx.open == Some("start");
    let s = ui.s;
    let t = ui.spring(resp.id, 10, f32::from(u8::from(open)), motion::FAST_SPATIAL);
    let radius = ui.press_morph(&resp, if open { shape::M } else { shape::L }, shape::S);
    let tint = t.clamp(0.0, 1.0);
    ui.fill(r, radius, s.primary_container.lerp(s.primary, tint));
    let content = s.on_primary_container.lerp(s.on_primary, tint);
    ui.state_layer(&resp, r, radius, content);
    // Four panes. They spread and turn into dots while the menu is open.
    let hover = ui.spring(resp.id, 11, f32::from(u8::from(resp.hovered)), motion::FAST_SPATIAL);
    let size = 9.0 - 1.0 * t;
    let gap = 1.5 + 0.5 * hover + 1.0 * t;
    let round = 2.5 + 2.0 * t.max(0.0);
    let c = r.center();
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let at = point(c.x + dx * (gap + size / 2.0), c.y + dy * (gap + size / 2.0));
        ui.fill(rect(at.x - size / 2.0, at.y - size / 2.0, size, size), round, content);
    }
    if !open {
        cx.tip(resp.id, "Start");
    }
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Start, r));
    }
    if resp.right_clicked {
        cx.act(Action::Toggle(Panel::Menu(power_user_menu()), r));
    }
}

fn search(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let resp = ui.interact(id("search"), r, Sense::CLICK, Info::button("Search"));
    let radius = ui.press_morph(&resp, shape::FULL, shape::M);
    ui.fill(r, radius, ui.s.surface_container_highest);
    let color = ui.s.on_surface_variant;
    ui.state_layer(&resp, r, radius, color);
    if r.w < 100.0 {
        ui.icon(r, Icon::SEARCH, 22.0, 0.0, color);
    } else {
        let mut inner = r.inset_xy(14.0, 0.0);
        ui.icon(inner.cut_left(20.0), Icon::SEARCH, 20.0, 0.0, color);
        inner.cut_left(10.0);
        ui.text(inner, "Search", text::BODY_LARGE, color, Align::Start);
    }
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Start, r));
    }
}

fn app_list(ui: &mut Ui, cx: &mut Cx, r: Rect, monitor: isize) {
    let groups = std::mem::take(&mut cx.groups);
    let fits = (r.w / APP).floor() as usize;
    let shown = if groups.len() > fits { fits.saturating_sub(1) } else { groups.len() };
    let foreground = cx.windows.foreground;
    let mut moved = None;
    // The system can take the mouse away in the middle of a drag, for example when it locks.
    if !ui.is_holding() && cx.drag.as_ref().is_some_and(|d| d.2 == monitor) && cx.drag.take().is_some_and(|d| d.1) {
        cx.act(Action::ConfigChanged);
    }
    for (i, g) in groups[..shown].iter().enumerate() {
        let key = id(("app", &g.app, monitor));
        let dragged = cx.drag.as_ref().is_some_and(|(app, moved, at)| *moved && *app == g.app && *at == monitor);
        let home = r.x + i as f32 * APP;
        let x = match ui.pointer() {
            Some(p) if dragged => {
                let x = (p.x - APP / 2.0).clamp(r.x, r.x + (shown as f32 - 1.0) * APP);
                ui.snap(key, 0, x);
                x
            }
            // Buttons slide to their place and appear where they belong.
            _ => ui.spring(key, 0, home, motion::DEFAULT_SPATIAL),
        };
        let cell = rect(x, r.y, APP, r.h).centered(44.0, r.h - 12.0);
        let resp = app_button(ui, cx, g, key, cell, foreground);
        if let Some(p) = resp.drag {
            let far = (p.x - (home + APP / 2.0)).abs() > APP * 0.55;
            if !cx.drag.as_ref().is_some_and(|(app, ..)| *app == g.app) {
                cx.drag = Some((g.app.clone(), false, monitor));
            }
            if far
                && g.pinned
                && let Some(d) = &mut cx.drag
            {
                d.1 = true;
            }
            if dragged {
                let to = (((p.x - r.x) / APP).max(0.0) as usize).min(shown - 1);
                let pins = groups.iter().filter(|g| g.pinned).count();
                if to != i && to < pins {
                    moved = Some((i, to));
                }
            }
        }
        let was_dragged = resp.released && cx.drag.take().is_some_and(|(_, moved, _)| moved);
        if was_dragged {
            cx.act(Action::ConfigChanged);
        } else {
            app_clicks(cx, g, &resp, cell, foreground);
        }
    }
    if shown < groups.len() {
        let cell = rect(r.x + shown as f32 * APP, r.y, APP, r.h).centered(40.0, 40.0);
        let more = &groups[shown..];
        if ui.icon_button(id("apps-more"), cell, Icon::MORE_HORIZ, "More apps", Emphasis::Plain, None).clicked {
            let entries = more
                .iter()
                .map(|g| {
                    let action = g.windows.last().map_or_else(|| Action::Launch(g.app.clone()), |w| Action::Activate(w.hwnd));
                    item(Icon::WEB_ASSET, &g.name, action)
                })
                .collect();
            cx.act(Action::Toggle(Panel::Menu(vec![entries]), cell));
        }
    }
    cx.groups = groups;
    if let Some((from, to)) = moved {
        let pins: Vec<String> = cx.groups.iter().filter(|g| g.pinned).map(|g| g.app.clone()).collect();
        // Pins of apps that are not installed any more have no button. They keep their place at the end.
        let mut all = cx.config.taskbar.pinned.take().unwrap_or_default();
        all.retain(|p| !pins.contains(p));
        let mut pins = pins;
        let app = pins.remove(from);
        pins.insert(to, app);
        pins.append(&mut all);
        cx.config.taskbar.pinned = Some(pins);
        cx.regroup();
        ui.redraw();
    }
}

fn app_button(ui: &mut Ui, cx: &mut Cx, g: &Group, key: u64, cell: Rect, foreground: Option<isize>) -> Response {
    let s = ui.s;
    let resp = ui.interact(key, cell, Sense::CLICK | Sense::DRAG, Info::button(&g.name));
    let active = g.windows.iter().any(|w| Some(w.hwnd) == foreground);
    let attention = g.windows.iter().any(|w| w.attention);
    let on = ui.spring(key, 1, f32::from(u8::from(active)), motion::DEFAULT_EFFECTS);
    let ring = ui.spring(key, 2, f32::from(u8::from(attention)), motion::DEFAULT_EFFECTS);
    let radius = ui.press_morph(&resp, shape::L, shape::M);
    ui.fill(cell, radius, s.surface_container_highest.alpha(on));
    ui.fill(cell, radius, s.tertiary_container.alpha(ring));
    ui.state_layer(&resp, cell, radius, s.on_surface);
    let shrink = ui.spring(key, 3, if resp.pressed { 0.86 } else { 1.0 }, motion::FAST_SPATIAL);
    let icon = rect(cell.x, cell.y - 2.0, cell.w, cell.h).centered(28.0, 28.0);
    ui.with_scale(shrink, icon.center(), |ui| cx.draw_icon(ui, &g.icon, icon));
    let target = if active {
        18.0
    } else if g.windows.is_empty() {
        0.0
    } else {
        5.0
    };
    let bar = ui.spring(key, 4, target, motion::FAST_SPATIAL).max(0.0);
    if bar > 0.3 {
        let color = s.on_surface_variant.lerp(s.primary, on).lerp(s.tertiary, ring);
        let c = cell.center();
        ui.fill(rect(c.x - bar / 2.0, cell.bottom() - 4.0, bar, 3.0), 1.5, color);
    }
    let tip = match &g.windows[..] {
        [w] => w.title.clone(),
        [] | [_, ..] => g.name.clone(),
    };
    if cx.open.is_none() {
        cx.tip(key, tip);
    }
    resp
}

fn app_clicks(cx: &mut Cx, g: &Group, resp: &Response, cell: Rect, foreground: Option<isize>) {
    if resp.middle_clicked {
        cx.act(Action::Launch(g.app.clone()));
    }
    if resp.clicked {
        cx.act(match &g.windows[..] {
            [] => Action::Launch(g.app.clone()),
            [w] if Some(w.hwnd) == foreground && !w.minimized => Action::Minimize(w.hwnd),
            [w] => Action::Activate(w.hwnd),
            many => Action::Toggle(Panel::Menu(vec![window_items(many)]), cell),
        });
    }
    if resp.right_clicked {
        let mut menu: Menu = vec![];
        if !g.windows.is_empty() {
            menu.push(window_items(&g.windows));
        }
        let known = cx.app(&g.app).is_some();
        let mut app = vec![];
        if known {
            app.push(item(Icon::LAUNCH, "New window", Action::Launch(g.app.clone())));
            app.push(item(Icon::ADMIN_PANEL_SETTINGS, "Run as administrator", Action::LaunchAsAdmin(g.app.clone())));
            app.push(if g.pinned {
                item(Icon::KEEP_OFF, "Unpin from taskbar", Action::PinToTaskbar(g.app.clone(), false))
            } else {
                item(Icon::KEEP, "Pin to taskbar", Action::PinToTaskbar(g.app.clone(), true))
            });
            app.push(item(Icon::IMAGE, "Change the icon…", Action::PickIcon(g.app.clone())));
            if cx.config.appearance.own_icons.contains_key(&g.app) {
                app.push(item(Icon::UNDO, "Its own icon", Action::ForgetIcon(g.app.clone())));
            }
        }
        app.extend(
            g.windows.iter().filter(|_| g.windows.len() == 1).map(|w| item(Icon::CLOSE, "Close window", Action::CloseWindow(w.hwnd))),
        );
        menu.push(app);
        cx.act(Action::Toggle(Panel::Menu(menu), cell));
    }
}

fn window_items(windows: &[monet_platform::windows_list::OpenWindow]) -> Vec<crate::cx::MenuItem> {
    windows.iter().map(|w| item(if w.minimized { Icon::MINIMIZE } else { Icon::WEB_ASSET }, &w.title, Action::Activate(w.hwnd))).collect()
}

fn song(track: &monet_media::now_playing::NowPlaying) -> String {
    format!("{} {}", track.artist, track.title).trim().to_owned()
}

/// Words as a part of an address of the web.
fn in_address(words: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    words.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

fn now_playing(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let music = cx.config.taskbar.music;
    let Some(track) = cx.track.clone() else {
        // With nothing to control, the whole widget is the button.
        let label = if music { "Open Monet Music" } else { "Nothing playing" };
        let resp = ui.interact(id("media"), r, Sense::CLICK, Info::button(label));
        pill(ui, cx, &resp, r, "now-playing", Color::TRANSPARENT);
        if r.w < WIDE {
            ui.icon(r, Icon::MUSIC_NOTE, 22.0, 0.0, ui.s.on_surface_variant);
        } else {
            wide(ui, r, Icon::MUSIC_NOTE, 0.0, "Nothing playing", "");
        }
        cx.tip(resp.id, label);
        if resp.clicked {
            cx.act(if music { Action::Program(&crate::programs::MUSIC) } else { Action::Toggle(Panel::NowPlaying, r) });
        }
        return;
    };
    let resp = ui.interact(id("media"), r, Sense::CLICK, Info::button(&track.title));
    let from_art: Option<&Scheme> = cx.art.as_ref().and_then(|a| a.scheme.as_ref());
    let s = from_art.unwrap_or(ui.s);
    let (container, content, soft) = (s.secondary_container, s.on_secondary_container, s.on_secondary_container.alpha(0.78));
    let (accent, on_accent) = (s.primary, s.on_primary);
    let radius = ui.press_morph(&resp, shape::FULL, shape::M);
    ui.fill(r, radius, container);
    ui.state_layer(&resp, r, radius, content);
    if resp.clicked {
        cx.act(Action::Toggle(Panel::NowPlaying, r));
    }
    if resp.right_clicked {
        let find = |label, place: &str| item(Icon::SEARCH, label, Action::Open(format!("{place}{}", in_address(&song(&track)))));
        let menu = vec![vec![
            find("Find on YouTube Music", "https://music.youtube.com/search?q="),
            find("Find on Spotify", "https://open.spotify.com/search/"),
        ]];
        cx.act(Action::Toggle(Panel::Menu(menu), r));
    }

    let mut inner = r.inset(4.0);
    let art = inner.cut_left(inner.h);
    match &cx.art {
        Some(a) => ui.image(&a.bitmap, art, art.h / 2.0, 1.0),
        None => {
            ui.fill(art, art.h / 2.0, accent);
            ui.icon(art, Icon::MUSIC_NOTE, 20.0, 1.0, on_accent);
        }
    }
    if music {
        let b = inner.cut_right(MUSIC).centered(32.0, 32.0);
        let resp = ui.interact(id("open-music"), b, Sense::CLICK, Info::button("Open Monet Music"));
        let radius = ui.press_morph(&resp, shape::FULL, shape::S);
        ui.state_layer(&resp, b, radius, content);
        ui.icon(b, Icon::MUSIC_NOTE, 20.0, 1.0, accent);
        if resp.clicked {
            cx.act(Action::Program(&crate::programs::MUSIC));
        }
    }
    let playing = track.status == Status::Playing;
    let control = |ui: &mut Ui, at: Rect, icon: Icon, label: &str, enabled: bool, main: bool, command: Command| {
        let b = at.centered(if main { 36.0 } else { 32.0 }, 32.0);
        let resp = ui.interact(id(("media", label)), b, if enabled { Sense::CLICK } else { Sense::HOVER }, Info::button(label));
        let round = if main && !playing { shape::FULL } else { shape::M };
        let radius = ui.press_morph(&resp, if main { round } else { shape::FULL }, shape::XS);
        if main {
            ui.fill(b, radius, accent);
        }
        let color = if main { on_accent } else { content };
        ui.state_layer(&resp, b, radius, color);
        ui.icon(b, icon, 22.0, 1.0, if enabled { color } else { color.alpha(0.38) });
        if resp.clicked {
            cx.media.command(command);
        }
    };
    let (toggle_icon, toggle_label) = if playing { (Icon::PAUSE, "Pause") } else { (Icon::PLAY_ARROW, "Play") };
    if r.w < 200.0 {
        control(ui, inner, toggle_icon, toggle_label, track.can_toggle, true, Command::TogglePlay);
        return;
    }
    // Apps without a track list, such as a video in a browser, leave the room to the title.
    let skips = track.can_next || track.can_prev;
    if skips {
        control(ui, inner.cut_right(34.0), Icon::SKIP_NEXT, "Next", track.can_next, false, Command::Next);
    }
    control(ui, inner.cut_right(40.0), toggle_icon, toggle_label, track.can_toggle, true, Command::TogglePlay);
    if skips {
        control(ui, inner.cut_right(34.0), Icon::SKIP_PREVIOUS, "Previous", track.can_prev, false, Command::Previous);
    }
    let words = inner.inset_xy(10.0, 0.0);
    if track.artist.is_empty() {
        ui.text(words, &track.title, text::LABEL_LARGE, content, Align::Start);
    } else {
        let block = words.centered(words.w, 34.0);
        ui.text(rect(block.x, block.y, block.w, 18.0), &track.title, text::LABEL_LARGE, content, Align::Start);
        ui.text(rect(block.x, block.y + 18.0, block.w, 16.0), &track.artist, text::LABEL_MEDIUM, soft, Align::Start);
    }
}

/// Icons on the bar and icons in the panel.
fn tray_split(cx: &Cx) -> (Vec<TrayIcon>, Vec<TrayIcon>) {
    cx.tray.iter().cloned().partition(|i| cx.is_tray_pinned(i))
}

fn tray(ui: &mut Ui, cx: &mut Cx, mut r: Rect) {
    let (shown, hidden) = tray_split(cx);
    let button = r.cut_left(36.0);
    let open = cx.open == Some("tray");
    let resp = ui.interact(id("tray"), button, Sense::CLICK, Info::button("Tray icons"));
    pill(ui, cx, &resp, button, "tray", Color::TRANSPARENT);
    ui.icon(button, if open { Icon::KEYBOARD_ARROW_DOWN } else { Icon::KEYBOARD_ARROW_UP }, 22.0, 0.0, ui.s.on_surface);
    cx.tray_places.push((0, button));
    if !open {
        cx.tip(resp.id, format!("{} more tray icons", hidden.len()));
    }
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Tray, button));
    }
    for icon in &shown {
        let cell = r.cut_left(TRAY).centered(TRAY, 36.0);
        let resp = cx.tray_icon(ui, icon, cell);
        cx.tray_places.push((icon.id, cell));
        cx.tip(resp.id, if icon.tooltip.is_empty() { &icon.app } else { &icon.tooltip });
    }
}

pub fn volume_icon(level: f32, muted: bool) -> Icon {
    if muted || level <= 0.0 {
        Icon::VOLUME_OFF
    } else if level < 0.5 {
        Icon::VOLUME_DOWN
    } else {
        Icon::VOLUME_UP
    }
}

/// Volume and brightness have a slider from this width on. Below it, icon and number stay together in the middle.
pub const SLIDER: f32 = 180.0;

pub fn level_area(r: Rect) -> Rect {
    if r.w >= SLIDER { r.inset_xy(14.0, 0.0) } else { r.centered(52.0, r.h) }
}

/// The slider between the icon and the number.
pub fn track(ui: &mut Ui, mut inner: Rect, key: Id, value: f32, label: &str) -> Option<f32> {
    inner.cut_left(12.0);
    inner.cut_right(36.0);
    ui.slider(key, inner.centered(inner.w, 16.0), value, label, None)
}

fn volume(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let sound = cx.sound.clone();
    let label = match &sound.device {
        Some(d) if sound.muted => format!("{}: muted", d.name),
        Some(d) => format!("{}: {:.0}%", d.name, sound.volume * 100.0),
        None => "No audio device".to_owned(),
    };
    let resp = ui.interact(id("volume"), r, Sense::CLICK | Sense::WHEEL, Info::button(&label));
    pill(ui, cx, &resp, r, "volume", Color::TRANSPARENT);
    let color = ui.s.on_surface;
    let mut inner = level_area(r);
    ui.icon(inner.cut_left(22.0), volume_icon(sound.volume, sound.muted), 22.0, 1.0, color);
    let value = if sound.device.is_none() { "–".to_owned() } else { format!("{:.0}", sound.volume * 100.0) };
    if r.w >= SLIDER
        && sound.device.is_some()
        && let Some(v) = track(ui, inner, id("bar-volume"), sound.volume, "Volume")
    {
        cx.audio.set_volume(v);
    }
    ui.text(inner, &value, text::LABEL_LARGE, color, Align::End);
    cx.tip(resp.id, label);
    if resp.wheel != 0.0 {
        cx.audio.set_volume((sound.volume + resp.wheel * 0.02).clamp(0.0, 1.0));
    }
    if resp.middle_clicked {
        cx.audio.set_muted(!sound.muted);
    }
    if resp.clicked || resp.right_clicked {
        cx.act(Action::Toggle(Panel::Volume, r));
    }
}

fn system(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let st = cx.stats;
    let label = format!(
        "CPU {:.0}%, memory {:.1} of {:.0} GB",
        st.cpu * 100.0,
        st.memory_used as f64 / (1u64 << 30) as f64,
        st.memory_total as f64 / (1u64 << 30) as f64
    );
    let resp = ui.interact(id("system"), r, Sense::CLICK, Info::button(&label));
    pill(ui, cx, &resp, r, "", Color::TRANSPARENT);
    let half = r.w / 2.0;
    let gigabytes = format!("{:.1} GB", st.memory_used as f64 / (1u64 << 30) as f64);
    let parts =
        [(st.cpu, Icon::MEMORY, "Processor", format!("{:.0}%", st.cpu * 100.0)), (st.memory, Icon::MEMORY_ALT, "Memory", gigabytes)];
    for (i, (value, icon, name, exact)) in parts.into_iter().enumerate() {
        let mut cell = rect(r.x + 3.0 + i as f32 * (half - 3.0), r.y, half - 3.0, r.h);
        if half >= 110.0 {
            let ring = cell.cut_left(46.0);
            cell.cut_left(4.0);
            lines(ui, cell, name, &exact);
            cell = ring;
        }
        let c = cell.center();
        // This changes every two seconds, all day, so it moves only while somebody looks at it.
        if !resp.hovered {
            ui.snap(resp.id, i as u8, value);
        }
        let value = ui.spring(resp.id, i as u8, value, motion::DEFAULT_EFFECTS).clamp(0.0, 1.0);
        let color = if value > 0.9 { ui.s.error } else { ui.s.primary };
        const GAP: f32 = 0.045;
        ui.arc(c, 13.0, value.max(0.01) + GAP, 1.0 - GAP, 3.0, ui.s.secondary_container);
        ui.arc(c, 13.0, 0.0, value.max(0.01), 3.0, color);
        ui.icon(rect(c.x - 7.0, c.y - 7.0, 14.0, 14.0), icon, 14.0, 1.0, ui.s.on_surface_variant);
    }
    cx.tip(resp.id, label);
    if resp.clicked {
        cx.act(Action::Program(&crate::programs::TASKS));
    }
}

fn clock(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let t = time::now();
    let (time, date) = (time::time_text(&t, &cx.config.clock), time::date_text(&t, DATE));
    let resp = ui.interact(id("clock"), r, Sense::CLICK, Info::button(&format!("{time}, {date}")));
    pill(ui, cx, &resp, r, "calendar", Color::TRANSPARENT);
    let inner = r.inset_xy(14.0, 0.0);
    let s = ui.s;
    if cx.config.clock.date {
        let block = inner.centered(inner.w, 35.0);
        let side = if cx.config.taskbar.fill { Align::Center } else { Align::End };
        ui.text(rect(block.x, block.y, block.w, 19.0), &time, text::TITLE_SMALL.emphasized(), s.on_surface, side);
        ui.text(rect(block.x, block.y + 19.0, block.w, 16.0), &date, text::LABEL_MEDIUM, s.on_surface_variant, side);
    } else {
        ui.text(inner, &time, text::TITLE_MEDIUM, s.on_surface, Align::Center);
    }
    cx.tip(resp.id, time::date_text(&t, "dddd, d MMMM yyyy"));
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Calendar, r));
    }
    // The bar sleeps until the text changes.
    let ms = u64::from(t.wMilliseconds);
    let left = if cx.config.clock.seconds { 1000 - ms } else { 60_000 - u64::from(t.wSecond) * 1000 - ms };
    ui.wake_after(Duration::from_millis(left + 5));
}

fn bar_menu() -> Menu {
    vec![
        vec![
            item(Icon::MONITORING, "Task Manager", Action::Program(&crate::programs::TASKS)),
            item(Icon::DESKTOP_WINDOWS, "Show desktop", Action::ShowDesktop),
        ],
        vec![
            item(Icon::WIDGETS, "Edit layout", Action::Settings(Page::Layout)),
            item(Icon::BOTTOM_NAVIGATION, "Taskbar settings", Action::Settings(Page::Taskbar)),
            item(Icon::PALETTE, "Theme settings", Action::Settings(Page::Appearance)),
            item(Icon::MONITOR, "Display settings", Action::Open("ms-settings:display".into())),
            item(Icon::SETTINGS, "Windows settings", Action::Open("ms-settings:".into())),
        ],
        vec![item(Icon::RESTART_ALT, "Restart Monet", Action::Restart), item(Icon::EXIT_TO_APP, "Exit and restore Windows", Action::Quit)],
    ]
}

fn power_user_menu() -> Menu {
    let open = |icon, label: &str, target: &str| item(icon, label, Action::Open(target.into()));
    vec![
        vec![
            open(Icon::APPS, "Installed apps", "ms-settings:appsfeatures"),
            open(Icon::BOLT, "Power options", "ms-settings:powersleep"),
            open(Icon::HISTORY, "Event Viewer", "eventvwr.msc"),
            open(Icon::INFO, "System", "ms-settings:about"),
            open(Icon::MEMORY, "Device Manager", "devmgmt.msc"),
            open(Icon::PUBLIC, "Network connections", "ms-settings:network"),
            open(Icon::STORAGE, "Disk Management", "diskmgmt.msc"),
            open(Icon::COMPUTER, "Computer Management", "compmgmt.msc"),
        ],
        vec![
            open(Icon::TERMINAL, "Terminal", "wt.exe"),
            item(
                Icon::ADMIN_PANEL_SETTINGS,
                "Terminal (Admin)",
                Action::LaunchAsAdmin("Microsoft.WindowsTerminal_8wekyb3d8bbwe!App".into()),
            ),
            item(Icon::MONITORING, "Task Manager", Action::Program(&crate::programs::TASKS)),
            open(Icon::SETTINGS, "Settings", "ms-settings:"),
            item(Icon::FOLDER, "Files", Action::Files),
            open(Icon::FOLDER_OPEN, "File Explorer", "explorer.exe"),
            open(Icon::KEYBOARD, "Run", "shell:::{2559a1f3-21d7-11d4-bdaf-00c04f60b9f0}"),
        ],
        vec![item(Icon::DESKTOP_WINDOWS, "Desktop", Action::ShowDesktop)],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_in_an_address() {
        assert_eq!(in_address("AC/DC & Björk?"), "AC%2FDC%20%26%20Bj%C3%B6rk%3F");
    }

    #[test]
    fn centre_is_exact_until_a_side_needs_the_room() {
        let bar = rect(0.0, 0.0, 1000.0, 56.0);
        assert_eq!(center_start(bar, 100.0, 200.0, 300.0), 400.0);
        assert_eq!(center_start(bar, 500.0, 200.0, 100.0), 508.0);
        assert_eq!(center_start(bar, 100.0, 200.0, 500.0), 292.0);
        // Nothing fits: stay clear of the left group and let the right one win no overlap contest.
        assert_eq!(center_start(bar, 600.0, 300.0, 300.0), 608.0);
    }

    #[test]
    fn widgets_share_the_room_that_is_left() {
        let mut zones =
            [vec![(Widget::Start, 48.0)], vec![(Widget::NowPlaying, 500.0)], vec![(Widget::Volume, 76.0), (Widget::Clock, 100.0)]];
        spread(&mut zones, 1000.0);
        // The player needs more than a part, so the others share the rest. Start keeps its size.
        assert_eq!(zones[0][0].1, 48.0);
        assert_eq!(zones[1][0].1, 500.0);
        assert_eq!((zones[2][0].1, zones[2][1].1), (214.0, 214.0));
        assert!(free(&zones, 1000.0).abs() < 0.01);
        let mut fixed = [vec![(Widget::Start, 48.0)], vec![], vec![(Widget::ShowDesktop, 20.0)]];
        spread(&mut fixed, 1000.0);
        assert_eq!(fixed[2][0].1, 20.0);
    }

    #[test]
    fn what_has_no_room_is_left_out_and_nothing_overlaps() {
        let all = || {
            [
                vec![(Widget::Start, 48.0), (Widget::Apps, 240.0)],
                vec![(Widget::Text, 200.0)],
                vec![(Widget::Volume, 76.0), (Widget::Clock, 100.0)],
            ]
        };
        // 696 are needed.
        let mut zones = all();
        assert_eq!((fit(&mut zones, 700.0), zones[0][1].1), (vec![], 240.0));
        assert_eq!((fit(&mut zones, 600.0), zones[0][1].1), (vec![], 144.0));
        let mut zones = all();
        assert_eq!(fit(&mut zones, 480.0), [Widget::Apps]);
        assert!(free(&zones, 480.0) >= 0.0);
        let mut zones = all();
        fit(&mut zones, 60.0);
        assert_eq!(zones.concat(), [(Widget::Start, 48.0)]);
    }
}
