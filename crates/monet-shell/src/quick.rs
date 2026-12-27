//! Quick Settings: the status widget on the taskbar, and the panel with tiles, sliders and detail pages.

use std::time::Duration;

use monet_material::{Color, motion, shape, text};
use monet_media::audio::AudioState;
use monet_platform::{
    bluetooth::{BluetoothState, Device, Kind, Power},
    network::{Link, Network, NetworkState, Security, Wifi},
    session::PowerAction,
};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Response, Role, Sense, Ui, id, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_APPS, VK_DOWN, VK_LEFT, VK_RETURN, VK_RIGHT, VK_UP};

use crate::{
    app::double_click_time,
    bar::{fits, lines, pill, volume_icon},
    config::{Config, IconStyle, Mode, Placed, Tile},
    cx::{Action, Cx, Panel},
    panels::empty,
    settings,
};

fn network(cx: &Cx) -> std::sync::Arc<NetworkState> {
    cx.network.as_ref().map(|n| n.state()).unwrap_or_default()
}

fn bluetooth(cx: &Cx) -> std::sync::Arc<BluetoothState> {
    cx.bluetooth.as_ref().map(|b| b.state()).unwrap_or_default()
}

fn signal_icon(signal: f32) -> Icon {
    match signal {
        s if s < 0.3 => Icon::NETWORK_WIFI_1_BAR,
        s if s < 0.55 => Icon::NETWORK_WIFI_2_BAR,
        s if s < 0.8 => Icon::NETWORK_WIFI_3_BAR,
        _ => Icon::SIGNAL_WIFI_4_BAR,
    }
}

fn link_icon(n: &NetworkState) -> Icon {
    match n.connection.link {
        Link::Ethernet | Link::Other => Icon::LAN,
        Link::Wifi => signal_icon(n.networks.iter().find(|n| n.connected).map_or(1.0, |n| n.signal)),
        Link::None if n.wifi == Wifi::On => Icon::SIGNAL_DISCONNECTED,
        Link::None => Icon::WIFI_OFF,
    }
}

fn link_text(n: &NetworkState) -> String {
    let c = &n.connection;
    match c.link {
        Link::None if n.joining.is_some() => "Connecting…".to_owned(),
        Link::None => "Not connected".to_owned(),
        _ if !c.internet => format!("{}, no internet", c.name),
        _ => c.name.clone(),
    }
}

fn device_icon(kind: Kind) -> Icon {
    match kind {
        Kind::Headphones => Icon::HEADPHONES,
        Kind::Speaker => Icon::SPEAKER,
        Kind::Keyboard => Icon::KEYBOARD,
        Kind::Mouse => Icon::MOUSE,
        Kind::Controller => Icon::SPORTS_ESPORTS,
        Kind::Phone => Icon::SMARTPHONE,
        Kind::Computer => Icon::COMPUTER,
        Kind::Other => Icon::BLUETOOTH,
    }
}

// ---- widget --------------------------------------------------------------------------------

/// Icons of the status widget, with whether each one asks for attention.
fn status(cx: &Cx) -> Vec<(Icon, bool)> {
    let mut icons = vec![(link_icon(&network(cx)), false)];
    if bluetooth(cx).devices.iter().any(|d| d.connected) {
        icons.push((Icon::BLUETOOTH_CONNECTED, false));
    }
    if cx.sound.input.is_some() && cx.sound.input_muted {
        icons.push((Icon::MIC_OFF, false));
    } else if cx.sound.microphone_users.iter().any(|u| !cx.config.quick.quiet_microphone_apps.contains(u)) {
        icons.push((Icon::MIC, true));
    }
    icons
}

pub fn widget_width(cx: &Cx) -> f32 {
    20.0 + 26.0 * status(cx).len() as f32
}

pub fn widget(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let mut label = format!("Quick settings: {}", link_text(&network(cx)));
    if !cx.sound.microphone_users.is_empty() {
        label += &format!("\nMicrophone in use by {}", cx.sound.microphone_users.join(", "));
    }
    let resp = ui.interact(id("quick"), r, Sense::CLICK, Info::button(&label));
    pill(ui, cx, &resp, r, "quick", Color::TRANSPARENT);
    let s = ui.s;
    let icons = 26.0 * status(cx).len() as f32;
    let link = link_text(&network(cx));
    let words = fits(ui, r.w - icons - 34.0, &link);
    let mut inner = if words { r.inset_xy(10.0, 0.0) } else { r.centered(icons, r.h) };
    for (icon, attention) in status(cx) {
        let cell = inner.cut_left(26.0);
        if attention {
            ui.fill(cell.centered(24.0, 24.0), 12.0, s.tertiary_container);
            ui.icon(cell, icon, 16.0, 1.0, s.on_tertiary_container);
        } else {
            ui.icon(cell, icon, 20.0, 1.0, s.on_surface);
        }
    }
    if words {
        inner.cut_left(8.0);
        lines(ui, inner, &link, if cx.sound.microphone_users.is_empty() { "" } else { "Microphone in use" });
    }
    cx.tip(resp.id, label.replace('\n', " · "));
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Quick, r));
    }
}

// ---- panel ---------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Tiles,
    Edit,
    Internet,
    Bluetooth,
    Microphone,
    Power,
}

#[derive(Default)]
pub struct QuickState {
    pub view: View,
    /// Network or device whose buttons are shown.
    expanded: Option<String>,
    /// "Remove" or "Forget" was pressed once and waits for the second press.
    sure: bool,
    password: String,
    /// Tile that is dragged in the editor.
    drag: Option<Tile>,
}

const PAD: f32 = 20.0;
const GAP: f32 = 8.0;
const COLUMNS: usize = 4;
const TILE: f32 = 72.0;
const WIDTH: f32 = 404.0;
const HEAD: f32 = 52.0;
const LINE: f32 = 60.0;
const FOOT: f32 = 52.0;
/// Rows of a list that the panel makes room for. The others need scrolling.
const SHOWN: usize = 6;

/// Places tiles row by row. A large one that does not fit starts the next row.
fn arrange(tiles: &[Placed], area: Rect) -> (Vec<Rect>, f32) {
    let cell = (area.w - (COLUMNS - 1) as f32 * GAP) / COLUMNS as f32;
    let (mut column, mut row) = (0, 0);
    let mut places = Vec::with_capacity(tiles.len());
    for t in tiles {
        let span = if t.large { 2 } else { 1 };
        if column + span > COLUMNS {
            (column, row) = (0, row + 1);
        }
        let x = area.x + column as f32 * (cell + GAP);
        places.push(rect(x, area.y + row as f32 * (TILE + GAP), cell * span as f32 + GAP * (span - 1) as f32, TILE));
        column += span;
    }
    let rows = if tiles.is_empty() { 0 } else { row + 1 };
    (places, rows as f32 * (TILE + GAP))
}

fn list_height(lines: usize) -> f32 {
    lines as f32 * (LINE + 2.0)
}

pub fn panel_size(cx: &Cx, st: &QuickState) -> (f32, f32) {
    let across = rect(0.0, 0.0, WIDTH - 2.0 * PAD, 0.0);
    let open = if st.expanded.is_some() { 60.0 } else { 0.0 };
    let body = match st.view {
        View::Tiles => sliders_height(cx) + arrange(&cx.config.quick.tiles, across).1 + FOOT,
        View::Edit => {
            HEAD + 32.0 + arrange(&cx.config.quick.tiles, across).1.max(TILE) + 44.0 + arrange(&unused(&cx.config), across).1.max(48.0)
        }
        View::Internet => {
            let n = network(cx);
            let wifi = match n.wifi {
                Wifi::NoAdapter => 0.0,
                Wifi::On => LINE + 14.0 + list_height(n.networks.len().min(SHOWN)) + open + if n.error.is_some() { 32.0 } else { 0.0 },
                _ => LINE + 14.0 + 52.0,
            };
            HEAD + 84.0 + 12.0 + wifi + FOOT
        }
        View::Bluetooth => {
            let b = bluetooth(cx);
            let list = if b.power == Power::On && !b.devices.is_empty() { list_height(b.devices.len().min(SHOWN)) + open } else { 180.0 };
            HEAD + LINE + 14.0 + list + FOOT
        }
        View::Microphone if cx.sound.input.is_none() => HEAD + 180.0 + FOOT,
        View::Microphone => HEAD + 72.0 + 32.0 + 40.0 + list_height(cx.sound.inputs.len().min(SHOWN)) + users_height(cx) + FOOT,
        View::Power => HEAD + list_height(cx.power.len()),
    };
    (WIDTH, 2.0 * PAD + body)
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, r: Rect) {
    let area = r.inset(PAD);
    // Pages slide in from the side they lie on.
    let slide = id("quick-page");
    let dx = ui.spring(slide, 0, 0.0, motion::SLOW_EFFECTS);
    let before = (st.view, st.expanded.clone(), st.sure);
    ui.with_alpha(1.0 - (dx.abs() / 48.0).min(1.0), |ui| {
        let area = area.translate(dx, 0.0);
        match st.view {
            View::Tiles => tiles(ui, cx, st, area),
            View::Edit => edit(ui, cx, st, area),
            View::Internet => internet(ui, cx, st, area),
            View::Bluetooth => devices(ui, cx, st, area),
            View::Microphone => microphone(ui, cx, st, area),
            View::Power => power(ui, cx, st, area),
        }
    });
    if st.expanded != before.1 {
        st.sure = false;
    }
    if (st.view, &st.expanded, st.sure) != (before.0, &before.1, before.2) {
        ui.ignore_presses(Duration::from_millis(double_click_time()));
    }
    if st.view != before.0 {
        ui.snap(slide, 0, if st.view == View::Tiles { -32.0 } else { 32.0 });
        (st.expanded, st.sure) = (None, false);
        st.password.clear();
        // Listing networks can make Windows ask for location access, so it waits for this page.
        if st.view == View::Internet
            && let Some(network) = &cx.network
        {
            network.scan();
        }
        ui.redraw();
    }
}

// ---- tiles ---------------------------------------------------------------------------------

fn sliders_height(cx: &Cx) -> f32 {
    let brightness = cx.brightness.as_ref().is_some_and(|b| !b.displays().list.is_empty());
    let sound = cx.sound.device.is_some();
    let count = f32::from(u8::from(brightness)) + f32::from(u8::from(sound));
    if count > 0.0 { count * 60.0 + 8.0 } else { 0.0 }
}

fn tiles(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, mut area: Rect) {
    let s = ui.s;
    if let Some(service) = &cx.brightness {
        let all = service.displays();
        if let Some(first) = all.list.first() {
            let track = area.cut_top(60.0).inset_xy(0.0, 6.0);
            if let Some(v) = ui.slider(id("quick-brightness"), track, first.brightness, "Brightness", Some(Icon::BRIGHTNESS_MEDIUM)) {
                all.list.iter().for_each(|d| service.set_brightness(&d.id, v));
            }
        }
    }
    let sound = cx.sound.clone();
    if sound.device.is_some() {
        let track = area.cut_top(60.0).inset_xy(0.0, 6.0);
        if let Some(v) = ui.slider(id("quick-volume"), track, sound.volume, "Volume", Some(volume_icon(sound.volume, sound.muted))) {
            cx.audio.set_volume(v);
        }
    }
    if sliders_height(cx) > 0.0 {
        area.cut_top(8.0);
    }
    let placed = cx.config.quick.tiles.clone();
    let (places, height) = arrange(&placed, area);
    for (t, r) in placed.iter().zip(places) {
        tile(ui, cx, st, *t, r);
    }
    area.cut_top(height);

    let mut foot = area.cut_bottom(40.0);
    let mut button = |ui: &mut Ui, name: &str, icon: Icon, emphasis: Emphasis| {
        let at = foot.cut_right(40.0);
        foot.cut_right(8.0);
        ui.icon_button(id(("quick-foot", name)), at, icon, name, emphasis, None).clicked
    };
    if button(ui, "Power", Icon::POWER_SETTINGS_NEW, Emphasis::Filled) {
        st.view = View::Power;
    }
    if button(ui, "Monet settings", Icon::SETTINGS, Emphasis::Tonal) {
        cx.act(Action::Settings(settings::Page::Appearance));
        cx.act(Action::ClosePanel);
    }
    if button(ui, "Edit tiles", Icon::EDIT, Emphasis::Tonal) {
        st.view = View::Edit;
    }
    if !sound.microphone_users.is_empty() {
        let users = format!("Microphone: {}", sound.microphone_users.join(", "));
        ui.icon(foot.cut_left(24.0), Icon::MIC, 18.0, 1.0, s.tertiary);
        ui.text(foot, &users, text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
    }
}

struct Look {
    icon: Icon,
    title: &'static str,
    state: String,
    on: bool,
    /// The tile has a page of its own; otherwise all of it is one switch or button.
    page: Option<View>,
}

fn look(cx: &Cx, tile: Tile) -> Look {
    let plain = |icon, title, on: bool| Look { icon, title, state: if on { "On" } else { "Off" }.to_owned(), on, page: None };
    let opens = |icon, title| Look { icon, title, state: String::new(), on: false, page: None };
    match tile {
        Tile::Internet => {
            let n = network(cx);
            Look {
                icon: link_icon(&n),
                title: "Internet",
                state: link_text(&n),
                on: n.connection.link != Link::None,
                page: Some(View::Internet),
            }
        }
        Tile::Bluetooth => {
            let b = bluetooth(cx);
            let connected: Vec<&Device> = b.devices.iter().filter(|d| d.connected).collect();
            let state = match (b.power, &connected[..]) {
                (Power::NoAdapter, _) => "Not available".to_owned(),
                (Power::Off, _) => "Off".to_owned(),
                (Power::Blocked, _) => "Blocked by Windows".to_owned(),
                (Power::On, []) => "On".to_owned(),
                (Power::On, [d]) => d.battery.map_or_else(|| d.name.clone(), |b| format!("{} · {:.0}%", d.name, b * 100.0)),
                (Power::On, many) => format!("{} devices", many.len()),
            };
            let icon = match b.power {
                Power::On if !connected.is_empty() => Icon::BLUETOOTH_CONNECTED,
                Power::On => Icon::BLUETOOTH,
                _ => Icon::BLUETOOTH_DISABLED,
            };
            Look { icon, title: "Bluetooth", state, on: b.power == Power::On, page: Some(View::Bluetooth) }
        }
        Tile::Microphone => {
            let a = &cx.sound;
            let state = match &a.input {
                None => "None connected".to_owned(),
                Some(_) if a.input_muted => "Muted".to_owned(),
                Some(d) => d.name.clone(),
            };
            let on = a.input.is_some() && !a.input_muted;
            Look { icon: if on { Icon::MIC } else { Icon::MIC_OFF }, title: "Microphone", state, on, page: Some(View::Microphone) }
        }
        Tile::Sound => plain(volume_icon(cx.sound.volume, cx.sound.muted), "Sound", cx.sound.device.is_some() && !cx.sound.muted),
        Tile::DarkTheme => plain(Icon::DARK_MODE, "Dark theme", cx.scheme.dark),
        Tile::ThemedIcons => plain(Icon::PALETTE, "Themed icons", cx.config.appearance.icons == IconStyle::Themed),
        Tile::Screenshot => opens(Icon::SCREENSHOT_MONITOR, "Screenshot"),
        Tile::NightLight => opens(Icon::NIGHTLIGHT, "Night light"),
        Tile::Project => opens(Icon::CONNECTED_TV, "Project"),
        Tile::Focus => opens(Icon::DO_NOT_DISTURB_ON, "Focus"),
    }
}

/// What a press on the switch part of a tile does.
fn press(cx: &mut Cx, tile: Tile, st: &mut QuickState) {
    let mut open = |uri: &str| {
        cx.act(Action::Open(uri.to_owned()));
        cx.act(Action::ClosePanel);
    };
    match tile {
        Tile::Internet => {
            let n = network(cx);
            match (&cx.network, n.wifi) {
                (Some(service), Wifi::On | Wifi::Off) => service.set_wifi(n.wifi == Wifi::Off),
                // Nothing to switch, so the whole tile leads to the page.
                _ => st.view = View::Internet,
            }
        }
        Tile::Bluetooth => {
            let on = bluetooth(cx).power;
            match (&cx.bluetooth, on) {
                (Some(service), Power::On | Power::Off) => service.set_power(on == Power::Off),
                _ => st.view = View::Bluetooth,
            }
        }
        Tile::Microphone => cx.audio.set_input_muted(!cx.sound.input_muted),
        Tile::Sound => cx.audio.set_muted(!cx.sound.muted),
        Tile::DarkTheme => {
            cx.config.appearance.mode = if cx.scheme.dark { Mode::Light } else { Mode::Dark };
            cx.act(Action::ConfigChanged);
        }
        Tile::ThemedIcons => {
            let icons = &mut cx.config.appearance.icons;
            *icons = if *icons == IconStyle::Themed { IconStyle::Original } else { IconStyle::Themed };
            cx.act(Action::ConfigChanged);
        }
        Tile::Screenshot => {
            cx.act(Action::ClosePanel);
            cx.act(Action::Program(&crate::programs::SNIP));
        }
        Tile::NightLight => open("ms-settings:nightlight"),
        Tile::Project => open("ms-settings-displays-topology:projection"),
        Tile::Focus => open("ms-settings:quiethours"),
    }
}

fn tile(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, placed: Placed, r: Rect) {
    let l = look(cx, placed.tile);
    let s = ui.s;
    let key = id(("tile", placed.tile));
    let label = if l.state.is_empty() { l.title.to_owned() } else { format!("{}: {}", l.title, l.state) };
    let on = ui.spring(key, 1, f32::from(u8::from(l.on)), motion::DEFAULT_EFFECTS);
    let two_parts = placed.large && l.page.is_some();
    // The body of a two-part tile opens a page; only its icon is a switch.
    let info = if two_parts { Info::button(&label) } else { Info::toggle(Role::Button, &label, l.on) };
    let resp = ui.interact(key, r, Sense::CLICK, info);
    // On tiles are squarer than off tiles, as in Android.
    let radius = ui.press_morph(&resp, if l.on { 24.0 } else { TILE / 2.0 }, shape::M);
    let (off, active) =
        if two_parts { (s.surface_container_highest, s.secondary_container) } else { (s.surface_container_highest, s.primary) };
    ui.fill(r, radius, off.lerp(active, on));
    let content = s.on_surface.lerp(if two_parts { s.on_secondary_container } else { s.on_primary }, on);
    ui.state_layer(&resp, r, radius, content);
    if !placed.large {
        ui.icon(r, l.icon, 26.0, on, content);
        // A small tile has no words, so a page opens with the other mouse button or the menu key.
        let menu = resp.right_clicked || resp.focus_visible && ui.take_key(VK_APPS);
        if resp.clicked {
            press(cx, placed.tile, st);
        } else if let (true, Some(page)) = (menu, l.page) {
            st.view = page;
        }
        return;
    }
    let mut inner = r.inset(10.0);
    let badge = inner.cut_left(52.0);
    let mut switched = resp.clicked && !two_parts;
    if two_parts {
        let part = ui.interact(id(("switch", placed.tile)), badge, Sense::CLICK, Info::toggle(Role::Switch, l.title, l.on));
        let round = ui.press_morph(&part, if l.on { shape::L } else { shape::FULL }, shape::S);
        ui.fill(badge, round, s.surface_container_low.lerp(s.primary, on));
        let color = s.on_surface.lerp(s.on_primary, on);
        ui.state_layer(&part, badge, round, color);
        ui.icon(badge, l.icon, 26.0, on, color);
        switched = part.clicked;
        if resp.clicked
            && let Some(page) = l.page
        {
            st.view = page;
        }
    } else {
        ui.icon(badge, l.icon, 26.0, on, content);
    }
    inner.cut_left(10.0);
    if l.state.is_empty() {
        ui.text(inner, l.title, text::LABEL_LARGE, content, Align::Start);
    } else {
        let b = inner.centered(inner.w, 37.0);
        ui.text(rect(b.x, b.y, b.w, 20.0), l.title, text::LABEL_LARGE, content, Align::Start);
        ui.text(rect(b.x, b.y + 20.0, b.w, 17.0), &l.state, text::BODY_SMALL, content.alpha(0.8), Align::Start);
    }
    if switched {
        press(cx, placed.tile, st);
    }
}

// ---- editor --------------------------------------------------------------------------------

fn unused(config: &Config) -> Vec<Placed> {
    let used = |t: &Tile| config.quick.tiles.iter().any(|p| p.tile == *t);
    Tile::ALL.into_iter().filter(|t| !used(t)).map(|tile| Placed { tile, large: false }).collect()
}

fn edit(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, mut area: Rect) {
    let s = ui.s;
    let mut head = page_head(ui, st, &mut area, "Edit tiles");
    let label = "Reset";
    let w = ui.button_width(label, true);
    if ui.button(id("tiles-reset"), head.cut_right(w).centered(w, 36.0), label, Some(Icon::UNDO), Emphasis::Plain).clicked {
        cx.config.quick = Default::default();
        cx.act(Action::ConfigChanged);
    }
    ui.text(area.cut_top(32.0), "Drag to move. The arrows change the size.", text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
    let list = cx.config.quick.tiles.clone();
    let (places, height) = arrange(&list, area);
    let pointer = ui.pointer();
    let mut change: Option<Vec<Placed>> = None;
    let mut held = false;
    for (i, (placed, r)) in list.iter().zip(&places).enumerate() {
        let dragged = st.drag == Some(placed.tile);
        // The dragged tile is drawn last, above the others.
        if !dragged {
            change = edit_tile(ui, cx, st, &list, i, *r, false).or(change);
        }
    }
    if let Some(i) = st.drag.and_then(|t| list.iter().position(|p| p.tile == t)) {
        let r = places[i];
        let at = pointer.map_or(r, |p| rect(p.x - r.w / 2.0, p.y - r.h / 2.0, r.w, r.h));
        ui.shadow(at, 24.0, 0.8);
        change = edit_tile(ui, cx, st, &list, i, at, true).or(change);
        held = ui.is_holding();
        // The others make room as soon as the pointer is over one of them.
        if let Some(to) = pointer.and_then(|p| places.iter().position(|r| r.contains(p))).filter(|to| *to != i) {
            let mut new = list.clone();
            let tile = new.remove(i);
            new.insert(to, tile);
            cx.config.quick.tiles = new;
            ui.redraw();
        }
    }
    if st.drag.is_some() && !held {
        st.drag = None;
        cx.act(Action::ConfigChanged);
        ui.redraw();
    }
    area.cut_top(height.max(TILE));
    ui.text(area.cut_top(44.0), "More tiles", text::TITLE_SMALL, s.primary, Align::Start);
    let more = unused(&cx.config);
    if more.is_empty() {
        ui.text(area.cut_top(48.0), "All tiles are in use.", text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
    }
    for (placed, r) in more.iter().zip(arrange(&more, area).0) {
        let l = look(cx, placed.tile);
        let resp = ui.interact(id(("tile-add", placed.tile)), r, Sense::CLICK, Info::button(&format!("Add {}", l.title)));
        let radius = ui.press_morph(&resp, shape::L_INCREASED, shape::M);
        ui.stroke(r, radius, 1.0, s.outline_variant);
        ui.state_layer(&resp, r, radius, s.on_surface);
        ui.icon(rect(r.x, r.y + 8.0, r.w, 30.0), l.icon, 24.0, 0.0, s.on_surface);
        ui.text(rect(r.x + 4.0, r.y + 40.0, r.w - 8.0, 24.0), l.title, text::LABEL_SMALL, s.on_surface_variant, Align::Center);
        if resp.clicked {
            let mut new = cx.config.quick.tiles.clone();
            new.push(*placed);
            change = Some(new);
        }
    }
    if let Some(new) = change {
        cx.config.quick.tiles = new;
        cx.act(Action::ConfigChanged);
    }
}

/// A tile in the editor. Returns a new list when a button or key changed it.
fn edit_tile(ui: &mut Ui, cx: &Cx, st: &mut QuickState, list: &[Placed], i: usize, r: Rect, dragged: bool) -> Option<Vec<Placed>> {
    let placed = list[i];
    let l = look(cx, placed.tile);
    let s = ui.s;
    let key = id(("tile-edit", placed.tile));
    let info = Info { role: Role::ListItem, label: l.title, toggled: None, value: None };
    let resp = ui.interact(key, r, Sense::DRAG, info);
    let r = if dragged {
        ui.snap(key, 1, r.x);
        ui.snap(key, 2, r.y);
        r
    } else {
        // Tiles glide to their new places.
        rect(ui.spring(key, 1, r.x, motion::FAST_SPATIAL), ui.spring(key, 2, r.y, motion::FAST_SPATIAL), r.w, r.h)
    };
    let radius = 24.0;
    ui.fill(r, radius, if dragged { s.secondary_container } else { s.surface_container_highest });
    ui.state_layer(&resp, r, radius, s.on_surface);
    if placed.large {
        let mut inner = r.inset_xy(16.0, 0.0);
        ui.icon(inner.cut_left(26.0), l.icon, 26.0, 0.0, s.on_surface);
        inner.cut_left(12.0);
        ui.text(inner, l.title, text::LABEL_LARGE, s.on_surface, Align::Start);
    } else {
        ui.icon(r, l.icon, 26.0, 0.0, s.on_surface);
    }
    if let Some(p) = resp.drag
        && st.drag.is_none()
        && !r.inset(12.0).contains(p)
    {
        st.drag = Some(placed.tile);
        ui.redraw();
    }
    if dragged {
        return None;
    }
    let mut new = list.to_vec();
    let small = |x: f32, y: f32| rect(x - 12.0, y - 12.0, 24.0, 24.0);
    let badge = |ui: &mut Ui, at: Rect, icon: Icon, name: &str| -> bool {
        let label = format!("{name} {}", l.title);
        let resp = ui.interact(id((name, placed.tile)), at, Sense::CLICK, Info::button(&label));
        ui.fill(at, 12.0, s.primary);
        ui.state_layer(&resp, at, 12.0, s.on_primary);
        ui.icon(at, icon, 16.0, 1.0, s.on_primary);
        resp.clicked
    };
    if badge(ui, small(r.right() - 10.0, r.y + 10.0), Icon::REMOVE, "Remove") {
        new.remove(i);
        return Some(new);
    }
    let (icon, name) = if placed.large { (Icon::CLOSE_FULLSCREEN, "Shrink") } else { (Icon::OPEN_IN_FULL, "Enlarge") };
    if badge(ui, small(r.right() - 10.0, r.bottom() - 10.0), icon, name) {
        new[i].large = !placed.large;
        return Some(new);
    }
    if resp.focus_visible {
        for (code, to) in [(VK_LEFT, i.checked_sub(1)), (VK_UP, i.checked_sub(1)), (VK_RIGHT, Some(i + 1)), (VK_DOWN, Some(i + 1))] {
            if ui.take_key(code)
                && let Some(to) = to.filter(|t| *t < new.len())
            {
                new.swap(i, to);
                return Some(new);
            }
        }
    }
    None
}

// ---- pages ---------------------------------------------------------------------------------

/// Back button and title. Returns the free part of the line.
fn page_head(ui: &mut Ui, st: &mut QuickState, area: &mut Rect, title: &str) -> Rect {
    let mut head = area.cut_top(HEAD);
    head.h -= 12.0;
    if ui.icon_button(id("quick-back"), head.cut_left(40.0), Icon::ARROW_BACK, "Back", Emphasis::Plain, None).clicked {
        st.view = View::Tiles;
    }
    head.cut_left(8.0);
    let w = ui.text(head, title, text::TITLE_LARGE, ui.s.on_surface, Align::Start);
    head.cut_left(w + 8.0);
    head
}

/// Button to the matching page of Windows, at the bottom right.
fn page_foot(ui: &mut Ui, cx: &mut Cx, area: Rect, label: &str, icon: Icon, uri: &str) {
    let w = ui.button_width(label, true);
    if ui
        .button(id(("quick-more", label)), rect(area.right() - w, area.bottom() - 40.0, w, 40.0), label, Some(icon), Emphasis::Tonal)
        .clicked
    {
        cx.act(Action::Open(uri.to_owned()));
        cx.act(Action::ClosePanel);
    }
}

fn switch_line(ui: &mut Ui, area: &mut Rect, title: &str, mut on: bool) -> bool {
    let r = area.cut_top(LINE);
    let resp = ui.interact(id(("line", title)), r, Sense::CLICK, Info::toggle(Role::Switch, title, on));
    let radius = ui.press_morph(&resp, LINE / 2.0, shape::L);
    let s = ui.s;
    ui.fill(r, radius, s.primary_container);
    ui.state_layer(&resp, r, radius, s.on_primary_container);
    let mut inner = r.inset_xy(20.0, 0.0);
    let control = inner.cut_right(52.0);
    ui.text(inner, title, text::TITLE_MEDIUM, s.on_primary_container, Align::Start);
    on ^= resp.clicked;
    ui.switch_visual(&resp, control.centered(52.0, 32.0), on);
    resp.clicked
}

/// A row of a list that can open. Returns the response and the free area on the right.
#[allow(clippy::too_many_arguments)]
fn line(ui: &mut Ui, area: &mut Rect, key: &str, place: (usize, usize), icon: Icon, title: &str, sub: &str, on: bool) -> (Response, Rect) {
    let r = area.cut_top(LINE);
    area.cut_top(2.0);
    let s = ui.s;
    let resp = ui.interact(id(("row", key)), r, Sense::CLICK, Info::button(&format!("{title}, {sub}")));
    let t = ui.spring(resp.id, 0, f32::from(u8::from(on)), motion::DEFAULT_EFFECTS);
    let corners = Ui::group_shape(place.0, place.1);
    ui.fill(r, corners, s.surface_container_highest.alpha(0.55).lerp(s.secondary_container, t));
    let color = s.on_surface.lerp(s.on_secondary_container, t);
    ui.state_layer(&resp, r, corners, color);
    let mut inner = r.inset_xy(16.0, 0.0);
    ui.icon(inner.cut_left(24.0), icon, 22.0, t, color);
    inner.cut_left(14.0);
    let end = inner.cut_right(32.0);
    if sub.is_empty() {
        ui.text(inner, title, text::BODY_LARGE, color, Align::Start);
    } else {
        let b = inner.centered(inner.w, 40.0);
        ui.text(rect(b.x, b.y, b.w, 22.0), title, text::BODY_LARGE, color, Align::Start);
        ui.text(rect(b.x, b.y + 22.0, b.w, 18.0), sub, text::BODY_SMALL, color.alpha(0.78), Align::Start);
    }
    (resp, end)
}

fn toggle_expanded(st: &mut QuickState, key: &str) {
    st.password.clear();
    st.expanded = if st.expanded.as_deref() == Some(key) { None } else { Some(key.to_owned()) };
}

fn internet(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, mut area: Rect) {
    let s = ui.s;
    let n = network(cx);
    page_head(ui, st, &mut area, "Internet");
    page_foot(ui, cx, area, "Network settings", Icon::SETTINGS, "ms-settings:network");
    let card = area.cut_top(84.0);
    let c = &n.connection;
    let online = c.link != Link::None && c.internet;
    ui.fill(card, shape::XL, if online { s.primary_container } else { s.surface_container_highest });
    let color = if online { s.on_primary_container } else { s.on_surface };
    let mut inner = card.inset_xy(20.0, 0.0);
    ui.icon(inner.cut_left(32.0), link_icon(&n), 30.0, 1.0, color);
    inner.cut_left(16.0);
    let b = inner.centered(inner.w, 46.0);
    ui.text(rect(b.x, b.y, b.w, 26.0), &link_text(&n), text::TITLE_MEDIUM, color, Align::Start);
    let speed = c.speed_mbps.map(|m| if m >= 1000 { format!("{:.1} Gbit/s", m as f32 / 1000.0) } else { format!("{m} Mbit/s") });
    let details = [c.address.clone(), speed, c.metered.then(|| "metered".to_owned())].into_iter().flatten().collect::<Vec<_>>().join(" · ");
    let details = if c.link == Link::None { "Plug in a cable or choose a network".to_owned() } else { details };
    ui.text(rect(b.x, b.y + 26.0, b.w, 20.0), &details, text::BODY_MEDIUM, color.alpha(0.8), Align::Start);
    area.cut_top(12.0);
    if n.wifi == Wifi::NoAdapter {
        return;
    }
    if switch_line(ui, &mut area, "Wi-Fi", n.wifi == Wifi::On || n.wifi == Wifi::NeedsPermission)
        && let (Some(service), Wifi::On | Wifi::Off) = (&cx.network, n.wifi)
    {
        service.set_wifi(n.wifi == Wifi::Off);
    }
    area.cut_top(14.0);
    match n.wifi {
        Wifi::HardwareOff => {
            ui.text(
                area.cut_top(52.0),
                "A switch or key on the computer turned Wi-Fi off.",
                text::BODY_MEDIUM,
                s.on_surface_variant,
                Align::Start,
            );
        }
        Wifi::NeedsPermission => {
            let label = "Allow location access";
            let row = area.cut_top(52.0);
            let w = ui.button_width(label, true);
            ui.text(row, "Windows hides networks without it.", text::BODY_SMALL, s.on_surface_variant, Align::Start);
            if ui
                .button(
                    id("wifi-permission"),
                    rect(row.right() - w, row.y + 6.0, w, 40.0),
                    label,
                    Some(Icon::LOCATION_ON),
                    Emphasis::Filled,
                )
                .clicked
            {
                cx.act(Action::Open("ms-settings:privacy-location".into()));
                cx.act(Action::ClosePanel);
            }
        }
        Wifi::On => {
            if let Some(error) = &n.error {
                ui.text(area.cut_top(32.0), error, text::BODY_MEDIUM, s.error, Align::Start);
            }
            area.h -= FOOT;
            let height = list_height(n.networks.len()) + if st.expanded.is_some() { 60.0 } else { 0.0 };
            ui.scroll(id("wifi-list"), area, height, |ui, mut c| networks(ui, cx, st, &n, &mut c));
        }
        _ => {
            ui.text(area.cut_top(52.0), n.error.as_deref().unwrap_or_default(), text::BODY_MEDIUM, s.error, Align::Start);
        }
    }
}

fn networks(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, n: &NetworkState, area: &mut Rect) {
    let s = ui.s;
    let count = n.networks.len();
    for (i, w) in n.networks.iter().enumerate() {
        let joining = n.joining.as_deref() == Some(&w.ssid);
        let state = match w {
            _ if joining => "Connecting…",
            Network { connected: true, .. } => "Connected",
            Network { known: true, .. } => "Saved",
            Network { security: Security::Open, .. } => "Open, without encryption",
            Network { security: Security::Enterprise, .. } => "Needs an account",
            _ => "",
        };
        let (resp, end) = line(ui, area, &w.ssid, (i, count), signal_icon(w.signal), &w.ssid, state, w.connected);
        if w.security != Security::Open {
            ui.icon(end, Icon::LOCK, 16.0, 1.0, s.on_surface_variant);
        }
        if resp.clicked {
            toggle_expanded(st, &w.ssid);
        }
        if st.expanded.as_deref() == Some(&w.ssid) {
            let row = area.cut_top(60.0);
            network_actions(ui, cx, st, w, row);
        }
    }
}

fn network_actions(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, w: &Network, row: Rect) {
    let Some(service) = &cx.network else { return };
    let mut row = row.centered(row.w - 8.0, 40.0);
    let ask = !w.known && !w.connected && w.security == Security::Personal;
    if !w.connected && !w.known && w.security == Security::Enterprise {
        let label = "Set up in Windows";
        let bw = ui.button_width(label, false);
        if ui.button(id("wifi-enterprise"), row.cut_right(bw), label, None, Emphasis::Filled).clicked {
            cx.act(Action::Open("ms-settings:network-wifi".into()));
            cx.act(Action::ClosePanel);
        }
        return;
    }
    let label = if w.connected { "Disconnect" } else { "Connect" };
    let bw = ui.button_width(label, false);
    let enter = ask && ui.take_key(VK_RETURN);
    let pressed = ui.button(id("wifi-connect"), row.cut_right(bw), label, None, Emphasis::Filled).clicked || enter;
    row.cut_right(8.0);
    if ask {
        let s = ui.s;
        ui.fill(row, shape::FULL, s.surface_container_highest);
        ui.edit_as(id("wifi-password"), row.inset_xy(18.0, 0.0), &mut st.password, "Password", text::BODY_LARGE, true);
        // The network key has at least 8 characters.
        if pressed && st.password.chars().count() >= 8 {
            service.connect(&w.ssid, Some(std::mem::take(&mut st.password)));
            st.expanded = None;
        }
        return;
    }
    if pressed {
        if w.connected {
            service.disconnect()
        } else {
            service.connect(&w.ssid, None)
        }
        st.expanded = None;
    }
    if w.known && delete_button(ui, st, row, "Forget") {
        service.forget(&w.ssid);
        st.expanded = None;
    }
}

/// Asks once more before it deletes a pairing or a password. Returns whether it was pressed the second time.
fn delete_button(ui: &mut Ui, st: &mut QuickState, mut row: Rect, label: &str) -> bool {
    let (label, emphasis) = if st.sure { (format!("{label} for good"), Emphasis::Filled) } else { (label.to_owned(), Emphasis::Outlined) };
    let w = ui.button_width(&label, false);
    let clicked = ui.button(id("quick-delete"), row.cut_right(w), &label, None, emphasis).clicked;
    let done = clicked && st.sure;
    st.sure |= clicked;
    done
}

fn devices(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, mut area: Rect) {
    let b = bluetooth(cx);
    page_head(ui, st, &mut area, "Bluetooth");
    page_foot(ui, cx, area, "Pair a device", Icon::ADD, "ms-settings:bluetooth");
    if switch_line(ui, &mut area, "Use Bluetooth", b.power == Power::On)
        && let (Some(service), Power::On | Power::Off) = (&cx.bluetooth, b.power)
    {
        service.set_power(b.power == Power::Off);
    }
    area.cut_top(14.0);
    let (title, help) = match b.power {
        Power::NoAdapter => ("No Bluetooth", "This computer has no Bluetooth adapter."),
        Power::Off => ("Bluetooth is off", "Turn it on to use headphones, keyboards and other devices."),
        Power::Blocked => ("Blocked by Windows", "Windows does not let programs switch Bluetooth."),
        Power::On if b.devices.is_empty() => ("No devices", "Pair a device in Windows first."),
        Power::On => ("", ""),
    };
    if !title.is_empty() {
        return empty(ui, area.cut_top(180.0), Icon::BLUETOOTH, title, help);
    }
    area.h -= FOOT;
    let height = list_height(b.devices.len()) + if st.expanded.is_some() { 60.0 } else { 0.0 };
    ui.scroll(id("bt-list"), area, height, |ui, mut c| device_list(ui, cx, st, &b, &mut c));
}

fn device_list(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, b: &BluetoothState, area: &mut Rect) {
    let count = b.devices.len();
    for (i, d) in b.devices.iter().enumerate() {
        let state = if b.busy.as_ref() == Some(&d.id) {
            "Working…".to_owned()
        } else {
            let state = if d.connected { "Connected" } else { "Not connected" };
            d.battery.filter(|_| d.connected).map_or_else(|| state.to_owned(), |v| format!("{state} · {:.0}% battery", v * 100.0))
        };
        let (resp, _) = line(ui, area, &d.id, (i, count), device_icon(d.kind), &d.name, &state, d.connected);
        if resp.clicked {
            toggle_expanded(st, &d.id);
        }
        if st.expanded.as_ref() == Some(&d.id)
            && let Some(service) = &cx.bluetooth
        {
            let row = area.cut_top(60.0);
            let mut row = row.centered(row.w - 8.0, 40.0);
            if d.can_connect {
                let label = if d.connected { "Disconnect" } else { "Connect" };
                let w = ui.button_width(label, false);
                if ui.button(id("bt-connect"), row.cut_right(w), label, None, Emphasis::Filled).clicked {
                    if d.connected {
                        service.disconnect(&d.id)
                    } else {
                        service.connect(&d.id)
                    }
                    st.expanded = None;
                }
                row.cut_right(8.0);
            }
            if delete_button(ui, st, row, "Remove") {
                service.forget(&d.id);
                st.expanded = None;
            }
        }
    }
}

fn users_height(cx: &Cx) -> f32 {
    if cx.sound.microphone_users.is_empty() { 0.0 } else { 40.0 + cx.sound.microphone_users.len() as f32 * 48.0 }
}

fn microphone(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, mut area: Rect) {
    let s = ui.s;
    let sound = cx.sound.clone();
    let mut head = page_head(ui, st, &mut area, "Microphone");
    page_foot(ui, cx, area, "Sound settings", Icon::SETTINGS, "ms-settings:sound");
    let Some(input) = &sound.input else {
        return empty(ui, area.cut_top(180.0), Icon::MIC_OFF, "No microphone", "Connect a microphone or a headset.");
    };
    let label = if sound.input_muted { "Unmute" } else { "Mute" };
    if ui.icon_button(id("mic-mute"), head.cut_right(40.0), Icon::MIC_OFF, label, Emphasis::Tonal, Some(sound.input_muted)).clicked {
        cx.audio.set_input_muted(!sound.input_muted);
    }
    let mut track = area.cut_top(72.0).inset_xy(0.0, 14.0);
    let number = track.cut_right(48.0);
    let icon = if sound.input_muted { Icon::MIC_OFF } else { Icon::MIC };
    if let Some(v) = ui.slider(id("mic-level"), track, sound.input_volume, &input.name, Some(icon)) {
        cx.audio.set_input_volume(v);
    }
    ui.text(number, &format!("{:.0}", sound.input_volume * 100.0), text::TITLE_MEDIUM, s.on_surface, Align::End);

    // What the microphone hears now, to check that it works.
    let row = area.cut_top(32.0);
    let bar = rect(row.x, row.y + 8.0, row.w, 8.0);
    ui.fill(bar, 4.0, s.secondary_container);
    let level = if sound.input_muted { 0.0 } else { cx.audio.input_level() };
    let level = ui.spring(id("mic-meter"), 0, level, motion::DEFAULT_EFFECTS).clamp(0.0, 1.0);
    ui.fill(rect(bar.x, bar.y, (bar.w * level).max(8.0), 8.0), 4.0, if level > 0.95 { s.error } else { s.primary });
    ui.wake_after(Duration::from_millis(40));

    ui.text(area.cut_top(40.0), "Input", text::TITLE_SMALL, s.primary, Align::Start);
    area.h -= FOOT;
    let height = list_height(sound.inputs.len()) + users_height(cx);
    ui.scroll(id("mic-list"), area, height, |ui, mut c| inputs(ui, cx, &sound, &mut c));
}

fn inputs(ui: &mut Ui, cx: &mut Cx, sound: &AudioState, area: &mut Rect) {
    let s = ui.s;
    let count = sound.inputs.len();
    for (i, d) in sound.inputs.iter().enumerate() {
        let (resp, end) = line(ui, area, &d.id, (i, count), Icon::MIC, &d.name, "", d.is_default);
        if d.is_default {
            ui.icon(end, Icon::CHECK, 20.0, 1.0, s.on_secondary_container);
        }
        if resp.clicked && !d.is_default {
            cx.audio.set_default_input(&d.id);
        }
    }
    if sound.microphone_users.is_empty() {
        return;
    }
    let title = area.cut_top(40.0);
    ui.text(title, "In use by", text::TITLE_SMALL, s.primary, Align::Start);
    ui.text(title, "Show on the taskbar", text::LABEL_MEDIUM, s.on_surface_variant, Align::End);
    for app in &sound.microphone_users {
        let mut row = area.cut_top(48.0);
        let control = row.cut_right(60.0);
        ui.text(row.inset_xy(4.0, 0.0), app, text::BODY_LARGE, s.on_surface, Align::Start);
        let quiet = &mut cx.config.quick.quiet_microphone_apps;
        let mut shown = !quiet.contains(app);
        if ui.switch(id(("mic-user", app)), control, &format!("Show {app} on the taskbar"), &mut shown) {
            quiet.retain(|a| a != app);
            if !shown {
                quiet.push(app.clone());
            }
            cx.act(Action::ConfigChanged);
        }
    }
}

/// The button that opens the page lies under its last row, so that row has to be harmless: a press that
/// is a little too late for a double click would hit it.
fn power_order(available: &[PowerAction]) -> Vec<PowerAction> {
    let order =
        [PowerAction::ShutDown, PowerAction::Restart, PowerAction::Hibernate, PowerAction::Sleep, PowerAction::SignOut, PowerAction::Lock];
    order.into_iter().filter(|a| available.contains(a)).collect()
}

fn power(ui: &mut Ui, cx: &mut Cx, st: &mut QuickState, mut area: Rect) {
    page_head(ui, st, &mut area, "Power");
    let actions = power_order(&cx.power);
    for (i, a) in actions.iter().enumerate() {
        let (icon, label) = match a {
            PowerAction::Lock => (Icon::LOCK, "Lock"),
            PowerAction::SignOut => (Icon::LOGOUT, "Sign out"),
            PowerAction::Sleep => (Icon::BEDTIME, "Sleep"),
            PowerAction::Hibernate => (Icon::MODE_STANDBY, "Hibernate"),
            PowerAction::Restart => (Icon::RESTART_ALT, "Restart"),
            PowerAction::ShutDown => (Icon::POWER_SETTINGS_NEW, "Shut down"),
        };
        if line(ui, &mut area, label, (i, actions.len()), icon, label, "", false).0.clicked {
            cx.act(Action::Power(*a));
            cx.act(Action::ClosePanel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_tiles_never_leave_the_grid() {
        let t = |large| Placed { tile: Tile::Sound, large };
        let area = rect(10.0, 0.0, 344.0, 0.0);
        // small, large, large does not fit any more, small
        let (places, height) = arrange(&[t(false), t(true), t(true), t(false)], area);
        assert_eq!(places.iter().map(|r| (r.x, r.y)).collect::<Vec<_>>(), [(10.0, 0.0), (98.0, 0.0), (10.0, 80.0), (186.0, 80.0)]);
        assert!(places.iter().all(|r| r.right() <= area.right() + 0.01));
        assert_eq!(height, 160.0);
        assert_eq!(arrange(&[], area).1, 0.0);
    }

    #[test]
    fn the_row_under_the_power_button_is_harmless() {
        let some = [PowerAction::Lock, PowerAction::SignOut, PowerAction::Sleep, PowerAction::Restart, PowerAction::ShutDown];
        let rows = power_order(&some);
        assert_eq!((rows.len(), rows.last()), (some.len(), Some(&PowerAction::Lock)));
    }

    #[test]
    fn every_tile_is_used_or_offered() {
        let mut c = Config::default();
        assert_eq!(c.quick.tiles.len() + unused(&c).len(), Tile::ALL.len());
        c.quick.tiles.clear();
        assert_eq!(unused(&c).len(), Tile::ALL.len());
    }
}
