//! Everything that Files draws, and the keys it understands.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use monet_material::{Color, motion, shape, text};
use monet_platform::{
    icons::IconSource,
    listing::Entry,
    lists,
    places::{DriveKind, PlaceKind},
};
use monet_ui::{Align, Emphasis, Icon, Id, Info, Point, Rect, Response, Role, Sense, Ui, id, modifiers, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use super::{
    About, Act, Column, MenuItem, OpenMenu, Pane, State, View, ask, batch, compare, desk, moves, pane::Band, pane::Clicked, preview, space,
    title,
};
use crate::{app::double_click_time, config, panels::empty, time};

const TABS: f32 = 48.0;
const TOOLS: f32 = 52.0;
const FOOT: f32 = 36.0;
const HEAD: f32 = 36.0;

pub fn search_id() -> Id {
    id("files-search")
}

pub fn draw(ui: &mut Ui, st: &mut State) {
    st.targets.clear();
    preview::begin(st);
    let covered =
        st.menu.is_some() || st.batch.is_some() || st.preview.look || st.space.is_some() || st.compare.is_some() || ask::is_open(st);
    if !covered {
        keys(ui, st);
    }
    // While a menu is open, neither Tab nor the arrows nor typed letters may reach what lies under it.
    ui.without_input(covered, |ui| content(ui, st));
    // Enter belongs to the question, and not to what lies under it.
    ui.without_input(ask::is_open(st), |ui| {
        preview::look(ui, st);
        batch::draw(ui, st);
        space::draw(ui, st);
        compare::draw(ui, st);
    });
    ask::progress(ui, st);
    menu(ui, st, ui.bounds);
    ask::draw(ui, st);
    ui.hints();
}

fn content(ui: &mut Ui, st: &mut State) {
    let s = ui.s;
    ui.fill(ui.bounds, 0.0, s.surface_container_low);
    let mut area = ui.bounds;
    tabs(ui, st, area.cut_top(TABS));
    tools(ui, st, area.cut_top(TOOLS).inset_xy(12.0, 0.0));
    let look = st.config.files.clone();
    let foot = match st.pick {
        Some(_) => area.cut_bottom(64.0),
        // The slider and "Stop" are there, so it cannot go while something runs.
        None if look.status || st.busy > 0 || st.stoppable > 0 => area.cut_bottom(FOOT),
        None => {
            area.cut_bottom(12.0);
            rect(area.x, area.bottom(), 0.0, 0.0)
        }
    };
    if look.side && area.w > look.side_width + 500.0 {
        let side = area.cut_left(look.side_width);
        sidebar(ui, st, side);
    } else {
        area.cut_left(12.0);
    }
    area.cut_right(12.0);
    let beside = (st.prefs.preview && st.prefs.view != View::Gallery && area.w > 560.0).then(|| {
        let r = area.cut_right((area.w * 0.34).min(360.0));
        area.cut_right(8.0);
        r
    });
    let index = st.active.min(st.tabs.len() - 1);
    let mut tab = st.tabs.remove(index);
    let count = tab.panes.len();
    let width = (area.w - 8.0 * (count - 1) as f32) / count as f32;
    for (i, pane) in tab.panes.iter_mut().enumerate() {
        let r = area.cut_left(width);
        area.cut_left(8.0);
        let active = i == tab.active.min(count - 1);
        // A press anywhere in the other half makes it the active one.
        if !active && ui.mem.press_began() && ui.pointer().is_some_and(|p| r.contains(p)) {
            st.act(Act::Focus(i));
        }
        ui.fill(r, shape::L_INCREASED, s.surface);
        if count > 1 && active {
            ui.stroke(r.inset(0.75), shape::L_INCREASED, 1.5, s.primary);
        }
        if pane.is_home() {
            home(ui, st, pane, r.inset(20.0));
        } else {
            // Hits come from many folders. A drag that ends among them must not move something up here.
            if !pane.order().is_search() && pane.listing.archive.is_none() && (!pane.is_list() || pane.is_bin()) {
                st.targets.push((r, pane.path.clone()));
            }
            folder(ui, st, pane, r.inset(4.0));
        }
    }
    st.tabs.insert(index, tab);
    if let Some(r) = beside {
        preview::side(ui, st, r);
    }
    if foot.h > 0.0 {
        status(ui, st, foot.inset_xy(16.0, 0.0));
    }
    drop_hint(ui, st);
    message(ui, st);
}

// ---- keys ----------------------------------------------------------------------------------

fn keys(ui: &mut Ui, st: &mut State) {
    // While something is typed into a field the keys belong to it, except for these.
    let typing = ui.is_typing();
    for k in std::mem::take(&mut ui.mem.keys) {
        let act = match (k.code, k.ctrl, k.shift, k.alt) {
            (VK_LEFT, _, _, true) | (VK_BROWSER_BACK, ..) => Some(Act::Back),
            (VK_RIGHT, _, _, true) | (VK_BROWSER_FORWARD, ..) => Some(Act::Forward),
            (VK_UP, _, _, true) => Some(Act::Up),
            (VK_T, true, false, _) => Some(Act::NewTab(PathBuf::new())),
            (VK_T, true, true, _) => Some(Act::Reopen),
            (VK_W, true, ..) => Some(Act::CloseTab(st.active)),
            (VK_TAB, true, back, _) => Some(Act::NextTab(back)),
            (VK_L, true, ..) | (VK_F4, false, ..) => Some(Act::EditAddress),
            (VK_F, true, ..) | (VK_F3, ..) => Some(Act::Find),
            (VK_F5, ..) | (VK_R, true, ..) => Some(Act::Refresh),
            (VK_N, true, false, _) => Some(Act::NewWindow),
            (VK_N, true, true, _) => Some(Act::NewFolder),
            (VK_OEM_5, true, ..) => Some(Act::Split),
            (VK_P, _, _, true) => Some(Act::Preview),
            _ => None,
        };
        if let Some(act) = act {
            st.act(act);
            continue;
        }
        if typing {
            ui.mem.keys.push(k);
            continue;
        }
        let pane = st.pane();
        let (columns, page) = (pane.columns.max(1) as isize, (pane.page.max(1) * pane.columns.max(1)) as isize);
        let sides = columns > 1 || pane.strip;
        let act = match (k.code, k.ctrl, k.shift) {
            (VK_A, true, _) => Some(Act::SelectAll),
            (VK_C, true, true) => Some(Act::CopyPath),
            (VK_C, true, _) | (VK_INSERT, true, _) => Some(Act::Copy),
            (VK_X, true, _) => Some(Act::Cut),
            (VK_V, true, _) | (VK_INSERT, _, true) => Some(Act::Paste),
            (VK_Z, true, _) => Some(Act::Undo),
            (VK_H, true, _) => Some(Act::Hidden),
            (VK_G, true, _) => Some(Act::Tag),
            (VK_F2, ..) => Some(Act::Rename),
            (VK_SPACE, false, _) if pane.selected.len() == 1 && !pane.is_typing(std::time::Instant::now()) => Some(Act::Look),
            (VK_DELETE, _, false) => Some(Act::Recycle),
            (VK_DELETE, _, true) => Some(Act::Delete),
            (VK_RETURN, ..) if k.alt => Some(Act::Properties),
            (VK_RETURN, ..) => Some(Act::OpenSelected),
            (VK_BACK, ..) => Some(Act::Up),
            (VK_APPS, ..) | (VK_F10, _, true) => {
                let about = if pane.selected.is_empty() { About::Folder } else { About::Selection };
                let at = monet_ui::point(ui.bounds.w / 2.0, ui.bounds.h / 3.0);
                open_menu(st, at, about);
                None
            }
            (VK_ESCAPE, ..) => {
                pane.select_none();
                None
            }
            (code, _, shift) => {
                let by = match code {
                    VK_DOWN => columns,
                    VK_UP => -columns,
                    VK_RIGHT if sides => 1,
                    VK_LEFT if sides => -1,
                    VK_NEXT => page,
                    VK_PRIOR => -page,
                    VK_HOME => isize::MIN,
                    VK_END => isize::MAX,
                    _ => 0,
                };
                if by != 0 {
                    pane.walk(by, shift);
                    // Otherwise Enter would be about the row that Tab went to.
                    ui.mem.focus = 0;
                } else {
                    ui.mem.keys.push(k);
                }
                None
            }
        };
        st.acts.extend(act);
        ui.redraw();
    }
    if !typing {
        let typed = ui.take_text();
        if !typed.is_empty() {
            st.pane().type_ahead(&typed, std::time::Instant::now());
            ui.redraw();
        }
    }
}

// ---- top -----------------------------------------------------------------------------------

fn tabs(ui: &mut Ui, st: &mut State, r: Rect) {
    let s = ui.s;
    ui.caption(r);
    let mut area = r;
    area.cut_right(8.0);
    for (icon, label, what) in [(Icon::CLOSE, "Close", 0), (Icon::CROP_SQUARE, "Maximise", 1), (Icon::REMOVE, "Minimise", 2)] {
        let at = area.cut_right(40.0).centered(36.0, 36.0);
        if ui.icon_button(id(("files-window", what)), at, icon, label, Emphasis::Plain, None).clicked {
            st.act(Act::Window(what));
        }
    }
    area.cut_right(16.0);
    area.cut_left(12.0);
    let add = 40.0;
    let count = st.tabs.len();
    let width = ((area.w - add) / count as f32).clamp(56.0, 220.0);
    let (start, y, h) = (area.x, area.y + 6.0, area.h - 10.0);
    for i in 0..count {
        area.cut_left(width);
        let key = id(("files-tab", st.tabs[i].panes[0].id));
        // They slide to their place when one is moved.
        let x = ui.spring(key, 1, start + i as f32 * width, motion::DEFAULT_SPATIAL);
        let r = rect(x, y, width - 4.0, h);
        let path = st.tabs[i].pane().path.clone();
        let active = i == st.active;
        let name = title(&path);
        let resp = ui.interact(key, r, Sense::CLICK | Sense::DRAG, Info::toggle(Role::Tab, &name, active));
        let on = ui.spring(resp.id, 0, f32::from(u8::from(active)), motion::DEFAULT_EFFECTS);
        ui.fill(r, shape::M, s.secondary_container.alpha(on));
        let color = s.on_surface_variant.lerp(s.on_secondary_container, on);
        ui.state_layer(&resp, r, shape::M, color);
        let mut inner = r.inset_xy(12.0, 0.0);
        let icon = if path.as_os_str().is_empty() { Icon::HOME } else { Icon::FOLDER };
        ui.icon(inner.cut_left(18.0), icon, 18.0, on, color);
        inner.cut_left(8.0);
        let mut close = false;
        if width > 90.0 {
            let x = inner.cut_right(20.0).centered(24.0, 24.0);
            close = ui.icon_button(id(("files-tab-x", i)), x, Icon::CLOSE, &format!("Close {name}"), Emphasis::Plain, None).clicked;
            inner.cut_right(6.0);
        }
        ui.text(inner, &name, text::LABEL_LARGE, color, Align::Start);
        if close || resp.middle_clicked {
            st.act(Act::CloseTab(i));
            ui.ignore_presses(Duration::from_millis(double_click_time()));
        } else if resp.clicked {
            st.act(Act::ShowTab(i));
        } else if resp.right_clicked {
            st.menu_at(ui.pointer(), About::Tab(i));
        } else if let Some(p) = resp.drag {
            let to = (((p.x - start) / width).max(0.0) as usize).min(count - 1);
            if to != i {
                st.act(Act::MoveTab(i, to));
            }
        }
        if lists::takes_files(&path) {
            st.targets.push((r, path));
        }
    }
    if ui.icon_button(id("files-tab-add"), area.cut_left(add).centered(36.0, 36.0), Icon::ADD, "New tab", Emphasis::Plain, None).clicked {
        st.act(Act::NewTab(PathBuf::new()));
    }
}

const VIEWS: [(View, Icon, &str); 4] = [
    (View::Details, Icon::VIEW_AGENDA, "Details"),
    (View::List, Icon::TABLE_VIEW, "List"),
    (View::Pictures, Icon::GRID_VIEW, "Pictures"),
    (View::Gallery, Icon::IMAGE, "Gallery"),
];

pub const COLORS: [&str; 8] = ["Red", "Orange", "Yellow", "Green", "Teal", "Blue", "Purple", "Pink"];

pub fn colors_menu(st: &mut State, path: PathBuf, at: Point) {
    let now = st.prefs.colors.get(&path).copied();
    let row = |dot: Option<usize>, label| MenuItem {
        dot,
        icon: Icon::FOLDER,
        label,
        keys: if dot == now { "✓" } else { "" },
        act: Act::Color(path.clone(), dot),
    };
    let all = COLORS.iter().enumerate().map(|(i, n)| row(Some(i), *n)).collect();
    st.menu = Some(OpenMenu { at, groups: vec![vec![row(None, "As the theme")], all] });
}

pub fn remove_tag_menu(st: &mut State, name: String, at: Point) {
    let row = |icon, label, act| MenuItem { dot: None, icon, label, keys: "", act };
    // The harmless one lies under the pointer.
    let all = vec![row(Icon::UNDO, "Keep this tag", Act::CloseMenu), row(Icon::CLOSE, "Remove it, for all files", Act::RemoveTag(name))];
    st.menu = Some(OpenMenu { at, groups: vec![all] });
}

/// For what lies in the list at the side and on the start page.
pub fn place_menu(st: &mut State, path: PathBuf, at: Point) {
    let row = |icon, label, act| MenuItem { dot: None, icon, label, keys: "", act };
    let mut open =
        vec![row(Icon::OPEN_IN_NEW, "Open", Act::Go(path.clone())), row(Icon::ADD, "Open in a new tab", Act::NewTab(path.clone()))];
    let drive = st.drives.iter().find(|d| d.path == path).cloned();
    let mut groups = vec![];
    if lists::is_bin(&path) {
        groups.push(vec![row(Icon::DELETE, "Empty the Recycle Bin…", Act::EmptyBin)]);
    } else if let Some(name) = lists::tag_of(&path) {
        groups.push(vec![row(Icon::CLOSE, "Remove this tag from all files…", Act::AskRemoveTag(name.to_owned(), at))]);
    } else if path.is_absolute() {
        open.push(row(Icon::TERMINAL, "Open terminal here", Act::TerminalAt(path.clone())));
        let known = st.prefs.favourites.contains(&path);
        let mut more = vec![
            row(Icon::STAR, if known { "Remove favourite" } else { "Add to favourites" }, Act::Favourite(path.clone())),
            row(Icon::LINK, "Copy path", Act::CopyThisPath(path.clone())),
            row(Icon::CONTENT_PASTE, "Paste into it", Act::PasteInto(path.clone())),
        ];
        if drive.as_ref().is_none_or(|d| d.space.is_some()) {
            more.push(row(Icon::GRID_VIEW, "Disk usage", Act::Usage(path.clone())));
        }
        groups.push(more);
        if let Some(d) = &drive {
            let mut own = vec![];
            if matches!(d.kind, DriveKind::Removable | DriveKind::Disc) {
                own.push(row(Icon::EXIT_TO_APP, "Eject", Act::Verb("eject", vec![path.clone()])));
            }
            if d.kind == DriveKind::Removable {
                own.push(row(Icon::RESTART_ALT, "Format…", Act::Verb("format", vec![path.clone()])));
            }
            if d.kind == DriveKind::Fixed {
                own.push(row(Icon::CLEANING_SERVICES, "Clean up…", Act::CleanUp(path.clone())));
            }
            if d.kind == DriveKind::Network {
                own.push(row(Icon::LINK_OFF, "Disconnect", Act::Verb("disconnect", vec![path.clone()])));
            }
            groups.push(own);
        }
        groups.push(vec![
            row(Icon::INFO, "Properties", Act::PropertiesOf(path.clone())),
            row(Icon::MORE_HORIZ, "More from Windows", Act::WindowsMenuOf(path, at)),
        ]);
    }
    groups.insert(0, open);
    st.menu = Some(OpenMenu { at, groups });
}

pub fn views_menu(st: &mut State, at: Point) {
    let now = st.prefs.view;
    let row = |(view, icon, label): &(View, Icon, &'static str)| MenuItem {
        dot: None,
        icon: *icon,
        label,
        keys: if *view == now { "✓" } else { "" },
        act: Act::View(*view),
    };
    st.menu = Some(OpenMenu { at, groups: vec![VIEWS.iter().map(row).collect()] });
}

fn tools(ui: &mut Ui, st: &mut State, r: Rect) {
    let s = ui.s;
    let mut area = r.centered(r.w, 40.0);
    let (back, forward, home, path, filter, order_filter) = {
        let split = st.tab().panes.len() > 1;
        let pane = st.pane();
        (!pane.back.is_empty(), !pane.forward.is_empty(), pane.is_home(), pane.path.clone(), pane.order().filter.clone(), split)
    };
    let split = order_filter;
    for (icon, label, act, on) in [
        (Icon::ARROW_BACK, "Back", Act::Back, back),
        (Icon::ARROW_FORWARD, "Forward", Act::Forward, forward),
        (Icon::ARROW_UPWARD, "Up", Act::Up, !home),
        (Icon::REFRESH, "Refresh", Act::Refresh, true),
    ] {
        let at = area.cut_left(40.0).centered(36.0, 36.0);
        ui.with_alpha(if on { 1.0 } else { 0.38 }, |ui| {
            if ui.icon_button(id(("files-tool", label)), at, icon, label, Emphasis::Plain, None).clicked && on {
                st.act(act);
            }
        });
    }
    area.cut_left(8.0);
    let at = area.cut_right(40.0).centered(36.0, 36.0);
    let icon = VIEWS.iter().find(|v| v.0 == st.prefs.view).map_or(Icon::VIEW_AGENDA, |v| v.1);
    if ui.icon_button(id("files-views"), at, icon, "View", Emphasis::Plain, None).clicked {
        st.act(Act::Views(monet_ui::point(at.x, at.bottom() + 4.0)));
    }
    for (icon, label, act, on) in
        [(Icon::VISIBILITY, "Preview", Act::Preview, st.prefs.preview), (Icon::SIDE_NAVIGATION, "Two panes", Act::Split, split)]
    {
        let at = area.cut_right(40.0).centered(36.0, 36.0);
        if ui.icon_button(id(("files-view", label)), at, icon, label, Emphasis::Plain, Some(on)).clicked {
            st.act(act);
        }
    }
    area.cut_right(8.0);
    if area.w > 420.0 {
        let deep = st.prefs.deep;
        let at = area.cut_right(40.0).centered(36.0, 36.0);
        if ui.icon_button(id("files-deep"), at, Icon::FOLDER_OPEN, "Search in subfolders", Emphasis::Plain, Some(deep)).clicked {
            st.act(Act::Deep);
        }
        let field = area.cut_right(220.0);
        area.cut_right(8.0);
        let mut words = filter.clone();
        if ui.search_bar(search_id(), field, &mut words, if deep { "Search" } else { "Filter" }) && !home {
            let order = st.prefs.order(words);
            st.pane().set_order(order);
        }
        if ui.is_focused(search_id()) && ui.take_key(VK_ESCAPE) {
            let order = st.prefs.order(String::new());
            st.pane().set_order(order);
            ui.mem.focus = 0;
            ui.redraw();
        }
    }
    ui.fill(area, shape::FULL, s.surface_container_highest);
    address(ui, st, area, &path);
}

/// The path as buttons, or as a text field.
fn address(ui: &mut Ui, st: &mut State, area: Rect, path: &Path) {
    let s = ui.s;
    let field = id("files-address");
    if let Some(mut words) = st.address.take() {
        if !ui.is_focused(field) && ui.mem.get_flag(field) {
            // Somebody clicked elsewhere.
            ui.mem.set_flag(field, false);
            return address(ui, st, area, path);
        }
        if !ui.mem.get_flag(field) {
            ui.mem.set_flag(field, true);
            ui.mem.focus = field;
            ui.select_text(field, 0, words.len());
        }
        let (enter, escape) = (ui.take_key(VK_RETURN), ui.take_key(VK_ESCAPE));
        ui.edit(field, area.inset_xy(18.0, 0.0), &mut words, "Path", text::BODY_LARGE);
        if enter {
            st.act(Act::Address(words));
        } else if !escape {
            st.address = Some(words);
            return;
        }
        ui.mem.set_flag(field, false);
        ui.mem.focus = 0;
        ui.redraw();
        return;
    }
    let blank = ui.interact(id("files-address-blank"), area, Sense::CLICK, Info::button("Edit the path"));
    if blank.clicked {
        st.act(Act::EditAddress);
    }
    let mut parts: Vec<(String, PathBuf)> = vec![("Home".into(), PathBuf::new())];
    let mut ways: Vec<&Path> = path.ancestors().filter(|a| !a.as_os_str().is_empty()).collect();
    ways.reverse();
    parts.extend(ways.iter().map(|w| (title(w), w.to_path_buf())));
    let mut line = area.inset_xy(8.0, 4.0);
    // From the end, because the last ones matter most.
    let widths: Vec<f32> = parts.iter().map(|p| (ui.gfx.measure(&p.0, text::LABEL_LARGE) + 20.0).min(200.0)).collect();
    let mut first = parts.len() - 1;
    let mut used = widths[first];
    while first > 0 && used + widths[first - 1] + 16.0 < line.w {
        first -= 1;
        used += widths[first] + 16.0;
    }
    for (i, ((name, to), w)) in parts.iter().zip(&widths).enumerate().skip(first) {
        if i > first {
            ui.icon(line.cut_left(16.0), Icon::CHEVRON_RIGHT, 16.0, 0.0, s.on_surface_variant);
        }
        let r = line.cut_left(w.min(line.w));
        let last = i + 1 == parts.len();
        let resp = ui.interact(id(("files-crumb", i)), r, Sense::CLICK, Info::button(name));
        ui.state_layer(&resp, r, shape::FULL, s.on_surface);
        ui.text(r, name, text::LABEL_LARGE, if last { s.on_surface } else { s.on_surface_variant }, Align::Center);
        if resp.clicked {
            st.act(if last { Act::EditAddress } else { Act::Go(to.clone()) });
        } else if resp.middle_clicked {
            st.act(Act::NewTab(to.clone()));
        }
        if lists::takes_files(to) {
            st.targets.push((r, to.clone()));
        }
    }
}

// ---- side ----------------------------------------------------------------------------------

fn place_icon(kind: PlaceKind) -> Icon {
    match kind {
        PlaceKind::Home => Icon::PERSON,
        PlaceKind::Desktop => Icon::DESKTOP_WINDOWS,
        PlaceKind::Downloads => Icon::DOWNLOAD,
        PlaceKind::Documents => Icon::DESCRIPTION,
        PlaceKind::Pictures => Icon::IMAGE,
        PlaceKind::Music => Icon::MUSIC_NOTE,
        PlaceKind::Videos => Icon::MOVIE,
    }
}

pub fn drive_kind(kind: DriveKind) -> &'static str {
    match kind {
        DriveKind::Fixed => "Local drive",
        DriveKind::Removable => "Removable drive",
        DriveKind::Network => "Network drive",
        DriveKind::Disc => "Disc drive",
    }
}

pub fn drive_icon(kind: DriveKind) -> Icon {
    match kind {
        DriveKind::Fixed => Icon::HARD_DRIVE,
        DriveKind::Removable => Icon::USB,
        DriveKind::Network => Icon::LAN,
        DriveKind::Disc => Icon::ALBUM,
    }
}

fn place_clicked(ui: &Ui, st: &mut State, resp: &Response, path: &Path) {
    if let Some(at) = ui.pointer().filter(|_| resp.right_clicked) {
        st.act(Act::PlaceMenu(path.to_owned(), at));
    }
}

fn sidebar(ui: &mut Ui, st: &mut State, r: Rect) {
    let s = ui.s;
    let here = st.pane().path.clone();
    let look = st.config.files.clone();
    let mut rows: Vec<Option<(Icon, String, PathBuf)>> = vec![Some((Icon::HOME, "Home".into(), PathBuf::new()))];
    if look.side_recent {
        rows.push(Some((Icon::HISTORY, "Recent".into(), PathBuf::from(lists::RECENT))));
    }
    if !st.prefs.favourites.is_empty() {
        rows.push(None);
        rows.extend(st.prefs.favourites.iter().map(|f| Some((Icon::STAR, title(f), f.clone()))));
    }
    if look.side_folders {
        rows.push(None);
        rows.extend(
            st.places.iter().filter(|p| p.kind != PlaceKind::Home).map(|p| Some((place_icon(p.kind), p.name.clone(), p.path.clone()))),
        );
    }
    let drive = |d: &monet_platform::places::Drive| (drive_icon(d.kind), format!("{} ({})", d.name, title(&d.path)), d.path.clone());
    if look.side_drives {
        rows.push(None);
        rows.extend(st.drives.iter().map(|d| Some(drive(d))));
    }
    if look.side_tags && st.tags.names().next().is_some() {
        rows.push(None);
        rows.extend(st.tags.names().map(|n| Some((Icon::STAR, n.to_owned(), lists::of_tag(n)))));
    }
    if look.side_bin {
        rows.push(None);
        rows.push(Some((Icon::DELETE, "Recycle Bin".into(), PathBuf::from(lists::BIN))));
    }
    let height = rows.iter().map(|r| if r.is_some() { 40.0 } else { 13.0 }).sum();
    ui.scroll(id("files-side"), r.inset_xy(12.0, 4.0), height, |ui, mut c| {
        for (i, row) in rows.into_iter().enumerate() {
            let Some((icon, name, path)) = row else {
                let line = c.cut_top(13.0);
                ui.fill(line.centered(line.w - 24.0, 1.0), 0.0, s.outline_variant);
                continue;
            };
            let r = c.cut_top(40.0);
            let r = rect(r.x, r.y + 1.0, r.w, 38.0);
            let on = path == here;
            let resp = ui.interact(id(("files-place", i, &path)), r, Sense::CLICK, Info::toggle(Role::ListItem, &name, on));
            let t = ui.spring(resp.id, 0, f32::from(u8::from(on)), motion::DEFAULT_EFFECTS);
            ui.fill(r, shape::FULL, s.secondary_container.alpha(t));
            // Files can be put there.
            let real = path.is_absolute() || lists::is_bin(&path);
            let over = real && st.over.is_some_and(|p| ui.visible(r).contains(p));
            if over {
                ui.fill(r, shape::FULL, s.primary_container);
            }
            let color = s.on_surface_variant.lerp(s.on_secondary_container, t);
            ui.state_layer(&resp, r, shape::FULL, color);
            let mut inner = r.inset_xy(14.0, 0.0);
            let at = inner.cut_left(20.0);
            match lists::tag_of(&path) {
                Some(name) => ui.fill(at.centered(12.0, 12.0), 6.0, monet_material::tag_color(st.tags.color(name), s.dark)),
                None => ui.icon(at, icon, 20.0, t, color),
            }
            inner.cut_left(12.0);
            ui.text(inner, &name, text::LABEL_LARGE, color, Align::Start);
            if resp.clicked {
                st.act(Act::Go(path.clone()));
            } else if resp.middle_clicked && real {
                st.act(Act::NewTab(path.clone()));
            }
            place_clicked(ui, st, &resp, &path);
            if real {
                st.targets.push((ui.visible(r), path));
            }
        }
    });
}

// ---- start page ----------------------------------------------------------------------------

fn home(ui: &mut Ui, st: &mut State, _: &Pane, r: Rect) {
    let s = ui.s;
    let columns = (r.w / 220.0).floor().max(1.0);
    let width = (r.w - 12.0 * (columns - 1.0)) / columns;
    let lines = |n: usize| (n as f32 / columns).ceil();
    let places = st.places.clone();
    let drives = st.drives.clone();
    let height = 40.0 + lines(places.len()) * 76.0 + 48.0 + lines(drives.len()) * 100.0;
    ui.scroll(id("files-home"), r, height, |ui, mut c| {
        ui.text(c.cut_top(40.0), "Your folders", text::TITLE_MEDIUM, s.primary, Align::Start);
        let place = |c: Rect, i: usize, h: f32| {
            let (x, y) = (i % columns as usize, i / columns as usize);
            rect(c.x + x as f32 * (width + 12.0), c.y + y as f32 * (h + 12.0), width, h)
        };
        for (i, p) in places.iter().enumerate() {
            let r = place(c, i, 64.0);
            let resp = ui.interact(id(("files-card", &p.path)), r, Sense::CLICK, Info::button(&p.name));
            let radius = ui.press_morph(&resp, shape::L_INCREASED, shape::M);
            ui.fill(r, radius, s.surface_container_high);
            ui.state_layer(&resp, r, radius, s.on_surface);
            let mut inner = r.inset_xy(14.0, 0.0);
            let badge = inner.cut_left(40.0).centered(40.0, 40.0);
            ui.fill(badge, shape::M, s.primary_container);
            ui.icon(badge, place_icon(p.kind), 22.0, 1.0, s.on_primary_container);
            inner.cut_left(14.0);
            ui.text(inner, &p.name, text::TITLE_SMALL, s.on_surface, Align::Start);
            if resp.clicked {
                st.act(Act::Go(p.path.clone()));
            } else if resp.middle_clicked {
                st.act(Act::NewTab(p.path.clone()));
            }
            place_clicked(ui, st, &resp, &p.path);
            st.targets.push((ui.visible(r), p.path.clone()));
        }
        c.cut_top(lines(places.len()) * 76.0);
        ui.text(c.cut_top(48.0), "Drives", text::TITLE_MEDIUM, s.primary, Align::Start);
        for (i, d) in drives.iter().enumerate() {
            let r = place(c, i, 88.0);
            let name = format!("{} ({})", d.name, title(&d.path));
            let resp = ui.interact(id(("files-card", &d.path)), r, Sense::CLICK, Info::button(&name));
            let radius = ui.press_morph(&resp, shape::L_INCREASED, shape::M);
            ui.fill(r, radius, s.surface_container_high);
            ui.state_layer(&resp, r, radius, s.on_surface);
            let mut inner = r.inset_xy(16.0, 12.0);
            let mut line = inner.cut_top(24.0);
            ui.icon(line.cut_left(22.0), drive_icon(d.kind), 22.0, 1.0, s.on_surface_variant);
            line.cut_left(10.0);
            if d.space.is_some() {
                let at = line.cut_right(28.0).centered(32.0, 32.0);
                if ui.icon_button(id(("files-usage", &d.path)), at, Icon::GRID_VIEW, "Disk usage", Emphasis::Plain, None).clicked {
                    st.act(Act::Usage(d.path.clone()));
                }
            }
            ui.text(line, &name, text::TITLE_SMALL, s.on_surface, Align::Start);
            if let Some((free, total)) = d.space {
                let used = 1.0 - free as f32 / total as f32;
                let bar = rect(inner.x, inner.y + 10.0, inner.w, 6.0);
                ui.fill(bar, 3.0, s.secondary_container);
                let color = if used > 0.9 { s.error } else { s.primary };
                ui.fill(rect(bar.x, bar.y, (bar.w * used).max(6.0), 6.0), 3.0, color);
                let words = format!("{} free of {}", size_text(free), size_text(total));
                ui.text(rect(inner.x, inner.y + 20.0, inner.w, 20.0), &words, text::BODY_SMALL, s.on_surface_variant, Align::Start);
            } else {
                ui.text(rect(inner.x, inner.y + 10.0, inner.w, 20.0), "Not ready", text::BODY_SMALL, s.on_surface_variant, Align::Start);
            }
            if resp.clicked {
                st.act(Act::Go(d.path.clone()));
            } else if resp.middle_clicked {
                st.act(Act::NewTab(d.path.clone()));
            }
            place_clicked(ui, st, &resp, &d.path);
            st.targets.push((ui.visible(r), d.path.clone()));
        }
    });
}

// ---- folder --------------------------------------------------------------------------------

pub fn size_text(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1023.95 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 || value >= 99.95 { format!("{value:.0} {}", UNITS[unit]) } else { format!("{value:.1} {}", UNITS[unit]) }
}

/// Icon and name of a kind of file, and whether it has a picture of its own.
pub fn kind_of(e: &Entry) -> (Icon, String, Picture) {
    if e.is_folder() {
        return (if e.is_link() { Icon::LINK } else { Icon::FOLDER }, "Folder".into(), Picture::None);
    }
    let ext = e.extension();
    let (icon, picture) = match &ext[..] {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "heic" | "avif" | "tif" | "tiff" | "svg" | "raw" | "dng" | "psd" => {
            (Icon::IMAGE, Picture::Content)
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "m4v" => (Icon::MOVIE, Picture::Content),
        "pdf" => (Icon::DESCRIPTION, Picture::Content),
        "mp3" | "flac" | "wav" | "ogg" | "m4a" | "aac" | "opus" | "wma" => (Icon::MUSIC_NOTE, Picture::Content),
        "exe" | "lnk" | "msi" | "url" | "ico" | "appref-ms" | "scr" => (Icon::WEB_ASSET, Picture::Icon),
        "rs" | "py" | "js" | "ts" | "c" | "cpp" | "h" | "cs" | "java" | "go" | "html" | "css" | "json" | "toml" | "yaml" | "yml"
        | "xml" => (Icon::CODE, Picture::None),
        "ps1" | "bat" | "cmd" | "sh" => (Icon::TERMINAL, Picture::None),
        "xls" | "xlsx" | "csv" | "ods" => (Icon::TABLE_VIEW, Picture::None),
        "zip" | "7z" | "rar" | "tar" | "gz" | "xz" | "iso" => (Icon::COMPRESS, Picture::None),
        "dll" | "sys" | "bin" | "dat" | "db" => (Icon::MEMORY, Picture::None),
        _ => (Icon::DESCRIPTION, Picture::None),
    };
    let name = if ext.is_empty() { "File".to_owned() } else { format!("{} file", ext.to_uppercase()) };
    // Looking into it would download it.
    (icon, name, if e.is_online_only() || e.packed { Picture::None } else { picture })
}

#[derive(Clone, Copy, PartialEq)]
pub enum Picture {
    None,
    /// The one of the program.
    Icon,
    /// What is in the file.
    Content,
}

pub fn date_of(unix: i64) -> String {
    if unix == 0 {
        return String::new();
    }
    let t = time::local(unix);
    format!("{} {:02}:{:02}", time::date_text(&t, "dd MMM yyyy"), t.wHour, t.wMinute)
}

fn folder(ui: &mut Ui, st: &mut State, pane: &mut Pane, r: Rect) {
    if let Some(error) = &pane.listing.error {
        return empty(ui, r, Icon::ERROR, "This folder cannot be shown", error);
    }
    let mut area = r;
    let view = st.prefs.view;
    if view == View::Details {
        header(ui, st, pane, area.cut_top(HEAD));
    }
    if pane.entries().is_empty() {
        background(ui, st, pane, area, 0.0);
        if pane.listing.done {
            let nothing = pane.listing.total > 0 || pane.order().is_search();
            let (title, help) = if pane.listing.total == 0 && pane.is_bin() {
                ("The Recycle Bin is empty", "")
            } else if pane.listing.total == 0 && pane.is_list() {
                if lists::is_recent(&pane.path) {
                    ("No recent files", "Windows keeps them only when that is on: Settings > Personalisation > Start")
                } else {
                    ("No files with this tag", "")
                }
            } else if nothing {
                ("Nothing fits the filter", "")
            } else {
                ("This folder is empty", "")
            };
            empty(ui, area, Icon::FOLDER_OPEN, title, help);
        }
        return;
    }
    let count = pane.entries().len();
    let size = st.prefs.size;
    pane.strip = view == View::Gallery;
    if pane.strip {
        return gallery(ui, st, pane, area);
    }
    let grid = view == View::Pictures;
    let list = ((area.w - 8.0) / 260.0).floor().max(1.0);
    let (cell, line) = match view {
        View::Pictures => (size + 32.0, size + 60.0),
        View::List => (area.w / list, st.config.files.row),
        _ => (area.w, st.config.files.row),
    };
    let columns = match view {
        View::Pictures => ((area.w - 8.0) / cell).floor().max(1.0) as usize,
        View::List => list as usize,
        _ => 1,
    };
    let gap = if grid { ((area.w - columns as f32 * cell) / (columns + 1) as f32).max(0.0) } else { 0.0 };
    pane.columns = columns;
    pane.page = (area.h / line).floor().max(1.0) as usize;
    let place = move |i: usize| {
        let (x, y) = ((i % columns) as f32, (i / columns) as f32);
        rect(gap + x * (cell + gap), y * line, cell, line)
    };
    let height = count.div_ceil(columns) as f32 * line + 12.0;
    let key = id(("files-scroll", pane.id, &pane.path));
    if std::mem::take(&mut pane.reveal)
        && let Some(i) = pane.cursor.as_ref().and_then(|c| pane.index_of(c))
    {
        let r = place(i);
        ui.scroll_into_view(key, area.h, r.y, r.bottom() + 8.0);
    }
    // While the list flies by, no pictures are asked for that nobody will see.
    let fast = ui.is_scrolling(key);
    ui.scroll(key, area, height, |ui, c| {
        let offset = area.y - c.y;
        background(ui, st, pane, area, offset);
        if pane.band.is_some() {
            pane.apply_band(place);
        }
        let first = (offset / line).floor().max(0.0) as usize * columns;
        let last = (((offset + area.h) / line).ceil().max(0.0) as usize * columns).min(count);
        // Cheap: it is a counted reference.
        let entries = pane.listing.entries.clone();
        for (i, e) in entries.iter().enumerate().take(last).skip(first) {
            let r = place(i).translate(c.x, c.y);
            let r = if grid { r.inset(4.0) } else { rect(r.x + 4.0, r.y, r.w - 8.0, r.h - 2.0) };
            entry(ui, st, pane, i, e, r, (view, size), fast);
        }
        if let Some(b) = &pane.band {
            let r =
                rect(b.from.x.min(b.to.x), b.from.y.min(b.to.y), (b.from.x - b.to.x).abs(), (b.from.y - b.to.y).abs()).translate(c.x, c.y);
            ui.fill(r, shape::XS, ui.s.primary.alpha(0.12));
            ui.stroke(r, shape::XS, 1.0, ui.s.primary);
        }
    });
}

/// One picture large, and all in a line under it. The arrows, the wheel and clicks go through them.
fn gallery(ui: &mut Ui, st: &mut State, pane: &mut Pane, r: Rect) {
    const SMALL: f32 = 72.0;
    const CELL: f32 = SMALL + 32.0;
    let mut area = r;
    let strip = area.cut_bottom(SMALL + 64.0);
    let entries = pane.listing.entries.clone();
    let count = entries.len();
    let chosen = pane.cursor.as_ref().and_then(|c| pane.index_of(c));
    let now = chosen.unwrap_or(0).min(count - 1);
    background(ui, st, pane, area, 0.0);
    // It has no place for a frame.
    pane.band = None;
    let e = entries[now].clone();
    let path = pane.path_of(&e);
    preview::show(ui, st, pane.date_label(), &e, &path, area.inset(16.0));
    let wheel = ui
        .interact(
            id(("files-strip", pane.id)),
            strip,
            Sense::WHEEL,
            Info { role: Role::GenericContainer, label: "", toggled: None, value: None },
        )
        .wheel;
    if wheel != 0.0 {
        pane.walk(if wheel > 0.0 { -1 } else { 1 }, false);
        ui.redraw();
    }
    pane.page = (strip.w / CELL).floor().max(1.0) as usize;
    // The chosen one is in the middle, except at both ends.
    let most = (count as f32 * CELL - strip.w).max(0.0);
    let target = ((now as f32 + 0.5) * CELL - strip.w / 2.0).clamp(0.0, most);
    let offset = ui.spring(id(("files-strip", pane.id, &pane.path)), 0, target, motion::DEFAULT_SPATIAL).clamp(0.0, most);
    let first = (offset / CELL).floor() as usize;
    ui.with_clip(strip, |ui| {
        for (i, e) in entries.iter().enumerate().skip(first).take(pane.page + 2) {
            let r = rect(strip.x + i as f32 * CELL - offset, strip.y, CELL, strip.h);
            entry(ui, st, pane, i, e, r.inset(4.0), (View::Gallery, SMALL), false);
        }
    });
}

fn columns(w: f32, shown: &config::Files) -> Vec<(Column, &'static str, f32)> {
    let mut all = vec![(Column::Name, "Name", 0.0)];
    if shown.date && w > 460.0 {
        all.push((Column::Modified, "Changed", 160.0));
    }
    if shown.kind && w > 640.0 {
        all.push((Column::Kind, "Kind", 120.0));
    }
    if shown.size && w > 320.0 {
        all.push((Column::Size, "Size", 90.0));
    }
    let fixed: f32 = all.iter().map(|c| c.2).sum();
    all[0].2 = w - fixed;
    all
}

fn header(ui: &mut Ui, st: &mut State, pane: &Pane, r: Rect) {
    let s = ui.s;
    let mut line = r.inset_xy(16.0, 0.0);
    for (column, label, w) in columns(line.w, &st.config.files) {
        let label = if column == Column::Modified { pane.date_label() } else { label };
        let cell = line.cut_left(w);
        let on = pane.order().by == column.sort();
        let resp = ui.interact(id(("files-column", pane.id, label)), cell, Sense::CLICK, Info::toggle(Role::ColumnHeader, label, on));
        ui.state_layer(&resp, rect(cell.x - 8.0, cell.y + 4.0, cell.w, cell.h - 8.0), shape::S, s.on_surface);
        let color = if on { s.primary } else { s.on_surface_variant };
        let end = column == Column::Size;
        let width = ui.text(cell, label, text::LABEL_LARGE, color, if end { Align::End } else { Align::Start });
        if on {
            let icon = if pane.order().descending { Icon::KEYBOARD_ARROW_DOWN } else { Icon::KEYBOARD_ARROW_UP };
            let x = if end { cell.right() - width - 20.0 } else { cell.x + width + 4.0 };
            ui.icon(rect(x, cell.y, 16.0, cell.h), icon, 16.0, 0.0, color);
        }
        if resp.clicked {
            st.act(Act::SortBy(column));
        }
    }
    ui.fill(rect(r.x + 8.0, r.bottom() - 1.0, r.w - 16.0, 1.0), 0.0, s.outline_variant);
}

/// The free part of a folder: clicks clear the selection, dragging draws a frame.
pub fn background(ui: &mut Ui, st: &mut State, pane: &mut Pane, area: Rect, offset: f32) {
    let info = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    let resp = ui.interact(id(("files-back", pane.id)), area, Sense::CLICK | Sense::DRAG, info);
    let (ctrl, _) = modifiers();
    let inside = |p: Point| monet_ui::point(p.x - area.x, p.y - area.y + offset);
    if let Some(p) = resp.drag {
        let to = inside(p);
        match &mut pane.band {
            Some(band) => band.to = to,
            None => {
                let kept = if ctrl { pane.selected.clone() } else { Default::default() };
                pane.band = Some(Band { from: to, to, kept });
            }
        }
    } else if pane.band.take().is_some_and(|b| (b.from.x - b.to.x).abs() + (b.from.y - b.to.y).abs() > 6.0) {
        // The frame has selected something. Letting go must not clear it again.
        return;
    }
    if resp.clicked && !ctrl {
        pane.select_none();
        pane.rename = None;
    }
    if resp.right_clicked {
        pane.select_none();
        st.menu_at(ui.pointer(), About::Folder);
    }
}

#[allow(clippy::too_many_arguments)]
fn entry(ui: &mut Ui, st: &mut State, pane: &mut Pane, i: usize, e: &Entry, r: Rect, (view, size): (View, f32), fast: bool) {
    let s = ui.s;
    let path = pane.path_of(e);
    let on = pane.selected.contains(&e.name);
    let key = id(("files-entry", pane.id, &e.name));
    let resp = ui.interact(key, r, Sense::CLICK | Sense::DRAG, Info::toggle(Role::ListItem, &e.text, on));
    if pane.follow_focus(i, resp.focus_visible) {
        ui.redraw();
    }
    let grid = matches!(view, View::Pictures | View::Gallery);
    let radius = if grid { shape::L } else { shape::S };
    // What is dragged cannot go into itself.
    let over = e.is_folder() && !(on && st.own_drag) && st.over.is_some_and(|p| ui.visible(r).contains(p));
    if over {
        ui.fill(r, radius, s.primary_container);
    } else if on {
        ui.fill(r, radius, s.secondary_container);
    }
    let look = st.config.files.clone();
    if look.stripes && view == View::Details && !on && !over && i % 2 == 1 {
        ui.fill(r, radius, s.on_surface.alpha(0.035));
    }
    let color = if on { s.on_secondary_container } else { s.on_surface };
    ui.state_layer(&resp, r, radius, color);
    if pane.cursor.as_ref() == Some(&e.name) && pane.selected.len() != 1 {
        ui.stroke(r.inset(0.75), radius, 1.5, s.outline);
    }
    let pale = if st.cut.contains(&path) {
        0.45
    } else if e.is_hidden() {
        0.62
    } else {
        1.0
    };
    let (icon, kind, picture) = kind_of(e);
    ui.with_alpha(pale, |ui| {
        if grid {
            let mut inner = r.inset(8.0);
            let face = inner.cut_top(size).centered(size, size);
            draw_face(ui, st, e, &path, icon, picture, face, fast);
            ask::dots(ui, st, &path, rect(face.x, face.y, face.w, 14.0));
            name(ui, st, pane, e, rect(inner.x, inner.y + 4.0, inner.w, inner.h - 4.0), color, true);
        } else {
            let mut line = r.inset_xy(12.0, 0.0);
            if look.checkboxes {
                line.cut_left(28.0);
            }
            let all = if view == View::List { vec![(Column::Name, "", line.w)] } else { columns(line.w, &st.config.files) };
            for (column, _, w) in all {
                let mut cell = line.cut_left(w);
                let quiet = if on { color.alpha(0.8) } else { s.on_surface_variant };
                match column {
                    Column::Name => {
                        let face = (r.h - 10.0).clamp(18.0, 32.0);
                        let face = cell.cut_left(face).centered(face, face);
                        let picture = if picture == Picture::Icon || look.pictures { picture } else { Picture::None };
                        draw_face(ui, st, e, &path, icon, picture, face, fast);
                        cell.cut_left(12.0);
                        cell.cut_right(12.0);
                        let dots = ask::dots(ui, st, &path, cell);
                        cell.cut_right(dots);
                        name(ui, st, pane, e, cell, color, false);
                        // Where a hit is.
                        let way = e.origin.as_deref().map(Path::new).or(Path::new(&e.name).parent()).filter(|w| !w.as_os_str().is_empty());
                        if let Some(way) = way.filter(|_| pane.rename.as_ref().is_none_or(|n| n.name != e.name)) {
                            cell.cut_left(ui.gfx.measure(shown_name(st, e), text::BODY_MEDIUM) + 12.0);
                            if cell.w > 40.0 {
                                ui.text(cell, &way.to_string_lossy(), text::BODY_SMALL, quiet, Align::Start);
                            }
                        }
                    }
                    Column::Modified => _ = ui.text(cell, &date_of(e.modified), text::BODY_MEDIUM, quiet, Align::Start),
                    Column::Kind => _ = ui.text(cell, &kind, text::BODY_MEDIUM, quiet, Align::Start),
                    Column::Size if e.is_folder() && !e.measured => {}
                    Column::Size => _ = ui.text(cell, &size_text(e.size), text::BODY_MEDIUM, quiet, Align::End),
                }
            }
        }
    });
    if look.checkboxes && view != View::Gallery {
        let at = if grid { rect(r.x + 4.0, r.y + 4.0, 28.0, 28.0) } else { rect(r.x + 8.0, r.y, 28.0, r.h) };
        let label = format!("Select {}", e.text);
        let check = ui.interact(id(("files-check", pane.id, &e.name)), at, Sense::CLICK, Info::toggle(Role::CheckBox, &label, on));
        if !grid || on || resp.hovered || check.hovered {
            let icon = if on { Icon::CHECK_BOX } else { Icon::CHECK_BOX_OUTLINE_BLANK };
            ui.icon(at.centered(20.0, 20.0), icon, 20.0, f32::from(u8::from(on)), if on { s.primary } else { s.outline });
        }
        if check.clicked {
            pane.click(i, true, false, Duration::ZERO);
            ui.redraw();
        }
    }
    // A file that goes into a deleted folder would be deleted with it.
    if e.is_folder() && !e.packed && !pane.is_bin() {
        st.targets.push((ui.visible(r), path.clone()));
    }
    let renaming = pane.rename.as_ref().is_some_and(|n| n.name == e.name);
    if st.grab.begins(key, resp.drag) && !renaming {
        pane.grab(i);
        st.act(Act::Drag);
    } else if resp.clicked && !renaming {
        let (ctrl, shift) = modifiers();
        let opens = pane.click(i, ctrl, shift, Duration::from_millis(double_click_time())) == Clicked::Open(i);
        if opens || resp.focus_visible || look.single_click && !ctrl && !shift {
            st.act(Act::OpenSelected);
        }
        if pane.rename.is_some() {
            pane.rename = None;
        }
        ui.redraw();
    } else if resp.right_clicked {
        pane.grab(i);
        st.menu_at(ui.pointer(), About::Selection);
    } else if resp.middle_clicked && e.is_folder() {
        st.act(Act::NewTab(path));
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_face(ui: &mut Ui, st: &mut State, e: &Entry, path: &Path, icon: Icon, picture: Picture, r: Rect, fast: bool) {
    let s = ui.s;
    let source = match picture {
        Picture::None => None,
        Picture::Icon => Some(IconSource::Path(path.to_owned())),
        Picture::Content => Some(IconSource::Thumbnail(path.to_owned())),
    };
    let shown = source.is_some_and(|source| st.icons.draw(ui, &source, r, if picture == Picture::Content { shape::S } else { 0.0 }, !fast));
    if !shown {
        let large = r.w > 40.0;
        let own = if e.is_folder() { st.prefs.colors.get(path) } else { None };
        let color = match own {
            Some(own) => monet_material::tag_color(*own, s.dark),
            None if e.is_folder() => s.primary,
            None => s.on_surface_variant,
        };
        if large && !e.is_folder() {
            ui.fill(r.centered(r.w * 0.78, r.w * 0.78), shape::L, s.surface_container_highest);
        }
        ui.icon(
            r,
            icon,
            r.w * if large && !e.is_folder() {
                0.42
            } else if large {
                0.9
            } else {
                1.0
            },
            1.0,
            color,
        );
    }
    if e.is_link() && !e.is_folder() {
        let w = (r.w * 0.4).clamp(10.0, 24.0);
        let at = rect(r.right() - w, r.bottom() - w, w, w);
        ui.fill(at, w / 2.0, s.surface);
        ui.icon(at, Icon::LINK, w * 0.8, 1.0, s.primary);
    }
}

/// The name without its ending, where the user does not want to see that.
fn shown_name<'a>(st: &State, e: &'a Entry) -> &'a str {
    let whole = st.config.files.endings || e.is_folder() || st.desk.is_some();
    &e.text[..if whole { e.text.len() } else { monet_platform::fileops::stem_len(e.text.as_ref().as_ref(), false) }]
}

pub fn name(ui: &mut Ui, st: &mut State, pane: &mut Pane, e: &Entry, r: Rect, color: Color, grid: bool) {
    let s = ui.s;
    let renaming = pane.rename.as_ref().is_some_and(|n| n.name == e.name);
    if !renaming {
        if grid {
            ui.paragraph(r, shown_name(st, e), text::BODY_SMALL, color, Align::Center, 2);
        } else {
            ui.text(r, shown_name(st, e), text::BODY_MEDIUM, color, Align::Start);
        }
        return;
    }
    let Some(rename) = &mut pane.rename else { return };
    let field = id(("files-rename", pane.id));
    let r = if grid { rect(r.x, r.y, r.w, 28.0) } else { r.centered(r.w, 28.0) };
    if std::mem::take(&mut rename.begins) {
        ui.mem.focus = field;
        ui.select_text(field, 0, monet_platform::fileops::stem_len(e.text.as_ref().as_ref(), e.is_folder()));
        ui.redraw();
    } else if !ui.is_focused(field) {
        // A click elsewhere keeps the new name, as in Explorer. One that cannot be is dropped.
        let new = std::mem::take(&mut rename.text);
        pane.rename = None;
        return st.act(Act::Named(pane.path_of(e), new));
    }
    let problem = rename.problem();
    let (enter, escape) = (ui.take_key(VK_RETURN), ui.take_key(VK_ESCAPE));
    ui.fill(r, shape::XS, s.surface);
    ui.stroke(r, shape::XS, 2.0, if problem.is_some() { s.error } else { s.primary });
    ui.edit(field, r.inset_xy(8.0, 0.0), &mut rename.text, "Name", text::BODY_MEDIUM);
    if let Some(problem) = problem.filter(|_| !rename.text.is_empty()) {
        st.problem = Some((rect(r.x, r.bottom() + 4.0, 320.0, 28.0), problem));
    }
    if enter && problem.is_none() {
        let new = std::mem::take(&mut rename.text);
        pane.rename = None;
        ui.mem.focus = 0;
        st.act(Act::Named(pane.path_of(e), new));
    } else if escape {
        ui.mem.focus = 0;
        pane.rename = None;
        ui.redraw();
    }
}

// ---- bottom --------------------------------------------------------------------------------

/// The lower edge of a window that is there to choose something.
fn pick(ui: &mut Ui, st: &mut State, r: Rect) {
    let s = ui.s;
    let mut area = r;
    let folder = st.pick.as_ref().is_some_and(|p| p.folder);
    let words = st.pick.as_ref().map(|p| p.title.clone()).unwrap_or_default();
    let pane = st.pane();
    let name = match &pane.selected_entries()[..] {
        [e] if e.is_folder() == folder => Some(e.text.to_string()),
        [] if folder && !pane.is_home() && !pane.is_list() => Some(title(&pane.path)),
        _ => None,
    };
    let label = if folder { "Choose this folder" } else { "Open" };
    let w = ui.button_width(label, false);
    let at = area.cut_right(w).centered(w, 40.0);
    ui.with_alpha(if name.is_some() { 1.0 } else { 0.38 }, |ui| {
        if ui.button(id("files-choose"), at, label, None, Emphasis::Filled).clicked {
            st.act(Act::Choose);
        }
    });
    area.cut_right(8.0);
    let w = ui.button_width("Cancel", false);
    if ui.button(id("files-choose-no"), area.cut_right(w).centered(w, 40.0), "Cancel", None, Emphasis::Plain).clicked {
        st.act(Act::Window(0));
    }
    area.cut_right(16.0);
    let words = name.map_or(words.clone(), |n| format!("{words}: {n}"));
    ui.text(area, &words, text::TITLE_SMALL, s.on_surface, Align::Start);
}

fn status(ui: &mut Ui, st: &mut State, r: Rect) {
    let s = ui.s;
    let mut area = r;
    if st.pick.is_some() {
        return pick(ui, st, r);
    }
    if st.prefs.view == View::Pictures {
        let track = area.cut_right(140.0).centered(140.0, 12.0);
        let t = (st.prefs.size - 48.0) / 208.0;
        if let Some(t) = ui.slider(id("files-size"), track, t, "Size of the pictures", None) {
            st.act(Act::Size((48.0 + t * 208.0).round()));
        }
        area.cut_right(16.0);
    }
    if st.busy > 0 {
        let words = if st.busy == 1 { "Working…".to_owned() } else { format!("{} tasks run…", st.busy) };
        let w = ui.text(area, &words, text::LABEL_MEDIUM, s.primary, Align::End);
        area.cut_right(w + 16.0);
    }
    if st.stoppable > 0 {
        let w = ui.button_width("Stop", false);
        let at = area.cut_right(w).centered(w, 28.0);
        if ui.button(id("files-stop"), at, "Stop", None, Emphasis::Tonal).clicked {
            st.act(Act::Stop);
        }
        area.cut_right(16.0);
    }
    let pane = st.pane();
    if pane.is_home() {
        return;
    }
    let (count, total) = (pane.entries().len(), pane.listing.total);
    let mut words = if count == total { super::count(count, "item") } else { format!("{count} of {}", super::count(total, "item")) };
    if pane.order().is_search() {
        words = format!("{} found", super::count(count, "item"));
        if pane.listing.capped {
            words += ", there are more";
        }
    }
    if !pane.listing.done {
        words += if pane.order().is_search() { ", still searching…" } else { ", still reading…" };
    }
    let chosen = pane.selected_entries();
    if !chosen.is_empty() {
        words += &format!("  ·  {} selected", chosen.len());
        // Sizes of folders are not known without looking through them.
        if chosen.iter().all(|e| !e.is_folder() || e.measured) {
            words += &format!(", {}", size_text(chosen.iter().map(|e| e.size).sum()));
        }
    }
    ui.text(area, &words, text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
}

/// What a drop would do, next to the mouse.
pub fn drop_hint(ui: &mut Ui, st: &mut State) {
    let s = ui.s;
    let Some(p) = st.over else { return };
    let Some(to) = st.target_at(p).cloned() else { return };
    let from = st.own_drag.then(|| st.pane().path.clone());
    let itself = |p: &Pane| to.parent() == Some(&p.path) && to.file_name().is_some_and(|n| p.selected.contains(n));
    if from.is_some() && itself(st.pane()) {
        return;
    }
    let is_move = moves(from.as_deref(), &to, modifiers());
    // Icons that are only put elsewhere.
    if st.desk.is_some() && is_move && from.as_ref() == Some(&to) {
        return;
    }
    let words = if lists::is_bin(&to) {
        "Move to the Recycle Bin".to_owned()
    } else if desk::group_of(&to).is_some() {
        "Into the group".to_owned()
    } else {
        format!("{} to {}", if is_move { "Move" } else { "Copy" }, title(&to))
    };
    let w = ui.gfx.measure(&words, text::LABEL_LARGE) + 28.0;
    let r = rect((p.x + 18.0).min(ui.bounds.right() - w - 8.0), (p.y + 22.0).min(ui.bounds.bottom() - 44.0), w, 36.0);
    ui.shadow(r, shape::FULL, 0.6);
    ui.fill(r, shape::FULL, s.primary);
    ui.text(r, &words, text::LABEL_LARGE, s.on_primary, Align::Center);
}

pub fn message(ui: &mut Ui, st: &mut State) {
    let s = ui.s;
    if let Some((r, problem)) = st.problem.take() {
        let r = rect(r.x.min(ui.bounds.right() - r.w - 8.0), r.y, r.w, r.h);
        ui.shadow(r, shape::S, 0.5);
        ui.fill(r, shape::S, s.error_container);
        ui.text(r.inset_xy(12.0, 0.0), problem, text::BODY_SMALL, s.on_error_container, Align::Start);
    }
    let Some(m) = &st.message else { return };
    let action = if m.undo { 76.0 } else { 0.0 };
    let w = (ui.gfx.measure(&m.text, text::BODY_MEDIUM) + 40.0 + action).clamp(160.0, ui.bounds.w - 32.0);
    let undo = m.undo;
    let words = m.text.clone();
    let r = rect(ui.bounds.x + (ui.bounds.w - w) / 2.0, ui.bounds.bottom() - FOOT - 60.0, w, 48.0);
    ui.shadow(r, shape::S, 0.8);
    ui.fill(r, shape::S, s.inverse_surface);
    let mut inner = r.inset_xy(18.0, 0.0);
    if undo {
        let at = inner.cut_right(64.0);
        let resp = ui.interact(id("files-undo"), at.centered(64.0, 36.0), Sense::CLICK, Info::button("Undo"));
        ui.state_layer(&resp, at.centered(64.0, 36.0), shape::FULL, s.inverse_primary);
        ui.text(at, "Undo", text::LABEL_LARGE, s.inverse_primary, Align::Center);
        if resp.clicked {
            st.act(Act::Undo);
        }
    }
    ui.text(inner, &words, text::BODY_MEDIUM, s.inverse_on_surface, Align::Start);
}

// ---- menu ----------------------------------------------------------------------------------

impl State {
    fn menu_at(&mut self, at: Option<Point>, about: About) {
        if let Some(at) = at {
            self.wants_menu = Some((at, about));
        }
    }
}

pub fn open_menu(st: &mut State, at: Point, about: About) {
    if st.desk.is_some() {
        return desk::open_menu(st, at, about);
    }
    let item = |icon, label, keys, act| MenuItem { dot: None, icon, label, keys, act };
    if let About::Tab(i) = about {
        let Some(path) = st.tabs.get(i).map(|t| t.pane().path.clone()) else { return };
        let mut open = vec![item(Icon::CONTENT_COPY, "Duplicate", "", Act::NewTab(path))];
        if !st.closed.is_empty() {
            open.push(item(Icon::HISTORY, "Reopen closed tab", "Ctrl Shift T", Act::Reopen));
        }
        let mut close = vec![item(Icon::CLOSE, "Close", "", Act::CloseTab(i))];
        if st.tabs.len() > 1 {
            close.push(item(Icon::REMOVE, "Close the others", "", Act::CloseOthers(i)));
        }
        st.menu = Some(OpenMenu { at, groups: vec![open, close] });
        return;
    }
    let favourites = st.prefs.favourites.clone();
    let hidden = st.prefs.hidden;
    // What is selected in the other pane, if that is one thing.
    let tab = st.tab();
    let other = tab.panes.get(1 - tab.active.min(1)).filter(|_| tab.panes.len() == 2 && about == About::Selection);
    let beside = other.filter(|p| p.listing.archive.is_none()).and_then(|p| match &p.selected_entries()[..] {
        [e] => Some((p.path_of(e), e.is_folder())),
        _ => None,
    });
    let pane = st.pane();
    let chosen = pane.selected_entries();
    let folder = match &chosen[..] {
        [e] if e.is_folder() => Some(pane.path_of(e)),
        _ => None,
    };
    let more = item(Icon::MORE_HORIZ, "More from Windows", "", Act::WindowsMenu(at));
    if pane.listing.archive.is_some() {
        // Nothing can be changed in there.
        let some = about == About::Selection && !chosen.is_empty();
        let mut groups = vec![];
        if some {
            groups.push(vec![item(Icon::OPEN_IN_NEW, "Open", "Enter", Act::OpenSelected)]);
        }
        groups.push(vec![
            item(Icon::DOWNLOAD, if some { "Extract these" } else { "Extract all" }, "", Act::Extract),
            item(Icon::REFRESH, "Refresh", "F5", Act::Refresh),
        ]);
        st.menu = Some(OpenMenu { at, groups });
        return;
    }
    if pane.is_bin() {
        let mut groups = vec![];
        if about == About::Selection && !chosen.is_empty() {
            groups.push(vec![item(Icon::HISTORY, "Restore", "", Act::Restore), item(Icon::DELETE, "Delete for good…", "Del", Act::Delete)]);
        }
        groups.push(vec![
            item(Icon::DELETE, "Empty the Recycle Bin…", "", Act::EmptyBin),
            item(Icon::REFRESH, "Refresh", "F5", Act::Refresh),
        ]);
        st.menu = Some(OpenMenu { at, groups });
        return;
    }
    if pane.is_list() && (about != About::Selection || chosen.is_empty()) {
        let mut groups = vec![vec![item(Icon::REFRESH, "Refresh", "F5", Act::Refresh)]];
        if let Some(name) = lists::tag_of(&pane.path) {
            groups.push(vec![item(Icon::CLOSE, "Remove this tag from all files…", "", Act::AskRemoveTag(name.to_owned(), at))]);
        }
        st.menu = Some(OpenMenu { at, groups });
        return;
    }
    let is_archive = |e: &&Entry| !e.is_folder() && monet_platform::archive::is_archive(&e.text);
    let archives = !chosen.is_empty() && chosen.iter().all(is_archive);
    let folders = chosen.iter().any(|e| e.is_folder());
    let groups = if about == About::Selection && !chosen.is_empty() {
        let mut open = vec![item(Icon::OPEN_IN_NEW, "Open", "Enter", Act::OpenSelected)];
        if let Some(folder) = &folder {
            open.push(item(Icon::ADD, "Open in a new tab", "", Act::NewTab(folder.clone())));
            open.push(item(Icon::TERMINAL, "Open terminal here", "", Act::Terminal));
            let known = favourites.contains(folder);
            open.push(item(Icon::STAR, if known { "Remove favourite" } else { "Add to favourites" }, "", Act::Favourite(folder.clone())));
        } else if chosen.len() == 1 {
            open.push(item(Icon::APPS, "Open with…", "", Act::OpenWith));
        }
        if let ([e], true) = (&chosen[..], pane.order().is_search() || pane.is_list()) {
            open.push(item(Icon::FOLDER_OPEN, "Show in its folder", "", Act::ShowIn(pane.path_of(e))));
        }
        if archives && chosen.len() == 1 {
            let path = pane.path_of(chosen[0]);
            open.push(item(Icon::WEB_ASSET, "Open in its program", "", Act::Explorer(path)));
        }
        let mut pack = vec![];
        if archives {
            pack.push(item(Icon::DOWNLOAD, "Extract here", "", Act::Extract));
        } else if !pane.is_mixed() {
            pack.push(item(Icon::COMPRESS, "Compress to a ZIP file", "", Act::Pack));
        }
        if folders {
            pack.push(item(Icon::HARD_DRIVE, "Measure size", "", Act::Measure));
        }
        if let [e] = &chosen[..]
            && e.is_folder()
        {
            pack.push(item(Icon::GRID_VIEW, "Disk usage", "", Act::Usage(pane.path_of(e))));
            pack.push(item(Icon::PALETTE, "Colour…", "", Act::Colors(pane.path_of(e), at)));
        }
        // Two here, or one here and one in the other pane.
        let pair = match (&chosen[..], &beside) {
            ([a, b], _) => Some((pane.path_of(a), pane.path_of(b))),
            ([a], Some((path, is_folder))) if a.is_folder() == *is_folder => Some((pane.path_of(a), path.clone())),
            _ => None,
        };
        if let Some((a, b)) = pair.filter(|(a, b)| a != b) {
            let label = if chosen.len() == 2 { "Compare both" } else { "Compare with the other pane" };
            pack.push(item(Icon::CONTENT_COPY, label, "", Act::Compare(a, b)));
        }
        let mut edit = vec![
            item(Icon::CONTENT_CUT, "Cut", "Ctrl X", Act::Cut),
            item(Icon::CONTENT_COPY, "Copy", "Ctrl C", Act::Copy),
            item(Icon::LINK, "Copy path", "Ctrl Shift C", Act::CopyPath),
        ];
        if let Some(folder) = folder {
            edit.push(item(Icon::CONTENT_PASTE, "Paste into it", "", Act::PasteInto(folder)));
        }
        let mut change = vec![];
        change.push(item(Icon::EDIT, if chosen.len() == 1 { "Rename" } else { "Rename all…" }, "F2", Act::Rename));
        change.push(item(Icon::STAR, "Tags…", "Ctrl G", Act::Tag));
        change.push(item(Icon::DELETE, "Delete", "Del", Act::Recycle));
        // Windows can show its menu only for the files of one folder.
        let windows = if pane.is_mixed() { vec![] } else { vec![item(Icon::INFO, "Properties", "Alt Enter", Act::Properties), more] };
        [open, edit, pack, change, windows].into_iter().filter(|g| !g.is_empty()).collect()
    } else {
        let here = pane.path.clone();
        let known = favourites.contains(&here);
        vec![
            vec![
                item(Icon::CREATE_NEW_FOLDER, "New folder", "Ctrl Shift N", Act::NewFolder),
                item(Icon::CONTENT_PASTE, "Paste", "Ctrl V", Act::Paste),
            ],
            vec![
                item(Icon::TERMINAL, "Open terminal here", "", Act::Terminal),
                item(Icon::LINK, "Copy path", "Ctrl Shift C", Act::CopyPath),
                item(Icon::STAR, if known { "Remove favourite" } else { "Add to favourites" }, "", Act::Favourite(here)),
            ],
            vec![
                item(Icon::VISIBILITY, if hidden { "Hide hidden files" } else { "Show hidden files" }, "Ctrl H", Act::Hidden),
                item(Icon::HARD_DRIVE, "Measure all folders", "", Act::Measure),
                item(Icon::GRID_VIEW, "Disk usage", "", Act::Usage(pane.path.clone())),
                item(Icon::REFRESH, "Refresh", "F5", Act::Refresh),
            ],
            vec![item(Icon::INFO, "Properties", "", Act::Properties), more],
        ]
    };
    st.menu = Some(OpenMenu { at, groups });
}

/// `around` is where a click closes it.
pub fn menu(ui: &mut Ui, st: &mut State, around: Rect) {
    let s = ui.s;
    if let Some((at, about)) = st.wants_menu.take() {
        open_menu(st, at, about);
        ui.snap(id("files-menu"), 0, 0.0);
        // The rest of a double click must not choose something.
        ui.ignore_presses(Duration::from_millis(150));
        ui.redraw();
    }
    let Some(menu) = st.menu.take() else { return };
    let rows: usize = menu.groups.iter().map(Vec::len).sum();
    let lines = (menu.groups.len() - 1) as f32 * 9.0 + 16.0;
    // Closer together where the window is low.
    let line = ((ui.bounds.h - 16.0 - lines) / rows as f32).clamp(24.0, 40.0);
    let (w, h) = (292.0, rows as f32 * line + lines);
    let shade = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    let outside = ui.interact(id("files-menu-shade"), around, Sense::CLICK, shade);
    let b = ui.bounds.inset(8.0);
    let r = rect(menu.at.x.min(b.right() - w).max(b.x), menu.at.y.min(b.bottom() - h).max(b.y), w, h);
    let t = ui.spring_from(id("files-menu"), 0, 0.0, 1.0, motion::FAST_EFFECTS);
    let mut chosen = None;
    ui.with_alpha(t, |ui| {
        ui.shadow(r, shape::L, 0.9);
        ui.fill(r, shape::L, s.surface_container);
        let mut area = r.inset(8.0);
        for (g, group) in menu.groups.iter().enumerate() {
            if g > 0 {
                let line = area.cut_top(9.0);
                ui.fill(line.centered(line.w - 16.0, 1.0), 0.0, s.outline_variant);
            }
            for (i, m) in group.iter().enumerate() {
                let row = area.cut_top(line);
                let info = Info { role: Role::MenuItem, label: m.label, toggled: None, value: None };
                let resp = ui.interact(id(("files-menu", g, i)), row, Sense::CLICK, info);
                ui.state_layer(&resp, row, shape::M, s.on_surface);
                let mut inner = row.inset_xy(12.0, 0.0);
                let at = inner.cut_left(20.0);
                match m.dot {
                    Some(dot) => ui.icon(at, Icon::FOLDER, 20.0, 1.0, monet_material::tag_color(dot, s.dark)),
                    None => ui.icon(at, m.icon, 20.0, 1.0, s.on_surface_variant),
                }
                inner.cut_left(12.0);
                ui.text(inner, m.label, text::LABEL_LARGE, s.on_surface, Align::Start);
                ui.text(inner, m.keys, text::LABEL_MEDIUM, s.on_surface_variant, Align::End);
                if resp.clicked {
                    chosen = Some(m.act.clone());
                }
            }
        }
    });
    for (key, back) in [(VK_DOWN, false), (VK_UP, true)] {
        if ui.take_key(key) {
            ui.focus_next(back);
        }
    }
    let gone = outside.clicked || outside.right_clicked || ui.take_key(VK_ESCAPE);
    if let Some(act) = chosen {
        ui.mem.focus = 0;
        // First, because some open another menu.
        st.act(Act::CloseMenu);
        st.act(act);
    } else if gone {
        ui.mem.focus = 0;
        ui.redraw();
    } else {
        st.menu = Some(menu);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use monet_platform::listing::SortBy;

    #[test]
    fn sizes() {
        let shown: Vec<String> = [0, 1023, 1024, 1536, 102_400, 1_048_575, u64::MAX].iter().map(|b| size_text(*b)).collect();
        assert_eq!(shown, ["0 B", "1023 B", "1.0 KB", "1.5 KB", "100 KB", "1.0 MB", "16384 PB"]);
    }

    #[test]
    fn columns_fill_the_width() {
        let all = config::Files::default();
        for w in [200.0, 400.0, 500.0, 900.0] {
            let all = columns(w, &Default::default());
            assert!((all.iter().map(|c| c.2).sum::<f32>() - w).abs() < 0.01 && all[0].2 >= 200.0, "{w}");
        }
        let few = config::Files { date: false, kind: false, ..Default::default() };
        assert_eq!([(200.0, false), (900.0, false), (900.0, true)].map(|(w, f)| columns(w, if f { &few } else { &all }).len()), [1, 4, 2]);
        assert_eq!(Column::Kind.sort(), SortBy::Kind);
    }
}
