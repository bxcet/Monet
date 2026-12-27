//! The Start menu and its search.

use std::sync::Arc;

use monet_material::{motion, shape, text};
use monet_platform::{
    apps::App,
    files::{FileHit, FileResults},
    icons::IconSource,
    session::PowerAction,
    uninstall::{self, Uninstaller},
};
use monet_search::{WINDOWS_SETTINGS, calculate};
use monet_ui::{Align, Emphasis, Icon, Id, Info, Rect, Role, Sense, Ui, id, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::{
    cx::{Action, Cx, Menu, item},
    panels,
    settings::Page,
};

const PAD: f32 = 24.0;
const ROW: f32 = 56.0;

#[derive(Clone)]
enum Hit {
    App(usize),
    Setting(usize),
    File(FileHit),
    Answer(String),
}

#[derive(Default)]
pub struct StartState {
    query: String,
    hits: Vec<Hit>,
    /// Query, app list and file reply that `hits` belong to.
    seen: Option<(String, Arc<Vec<App>>, Arc<FileResults>)>,
    selected: usize,
    menu: Option<(Menu, Rect)>,
}

const FIELD: &str = "start-search";
const SCROLL: &str = "start-scroll";

pub fn draw(ui: &mut Ui, cx: &mut Cx, st: &mut StartState, r: Rect) {
    // Typing always searches, unless the keyboard focus was moved somewhere else.
    if st.menu.is_none() && ui.mem.focus == 0 {
        ui.mem.focus = id(FIELD);
    }
    // A menu inside the panel takes all input, and any click outside closes it.
    let blocked = st.menu.is_some();
    ui.without_input(blocked, |ui| content(ui, cx, st, r));
    if let Some((menu, at)) = st.menu.take() {
        let blank = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
        let outside = ui.interact(id("menu-outside"), r, Sense::CLICK, blank);
        ui.interact(id("menu-back"), at, Sense::HOVER, Info { role: Role::GenericContainer, label: "", toggled: None, value: None });
        let grown = ui.spring_from(id("start-menu"), 0, 0.0, 1.0, motion::FAST_SPATIAL);
        let shape = rect(at.x, at.bottom() - at.h * grown.max(0.2), at.w, at.h * grown.max(0.2));
        ui.shadow(shape, shape::L, grown.min(1.0));
        // One step away from the panel in either theme, or the menu would melt into it.
        let fill = if ui.s.dark { ui.s.surface_container_highest } else { ui.s.surface_container_low };
        ui.fill(shape, shape::L, fill);
        let chosen = ui.with_alpha(grown, |ui| panels::menu(ui, cx, &menu, at));
        // Windows removes packages without a word, so the question is ours.
        if chosen && let Some(Action::AskUninstall(how, name)) = cx.actions.pop_if(|a| matches!(a, Action::AskUninstall(..))) {
            let sure = item(Icon::DELETE, format!("Remove {name} and its data"), Action::Uninstall(how, name));
            open_menu(ui, st, vec![vec![sure, item(Icon::CLOSE, "Keep it", Action::Nothing)]], at, r);
            return;
        }
        // Pinning keeps Start open, everything else leaves it.
        let stays = |a: &Action| matches!(a, Action::PinToStart(..) | Action::PinToTaskbar(..) | Action::HideInStart(..) | Action::Nothing);
        if chosen && !cx.actions.last().is_some_and(stays) {
            cx.act(Action::ClosePanel);
        }
        let close = chosen || outside.clicked || outside.right_clicked || ui.take_key(VK_ESCAPE);
        if close {
            ui.redraw();
        } else {
            st.menu = Some((menu, at));
        }
    }
}

fn open_menu(ui: &mut Ui, st: &mut StartState, menu: Menu, near: Rect, panel: Rect) {
    let (w, h) = panels::menu_size(&menu);
    let x = near.x.min(panel.right() - w - 12.0).max(panel.x + 12.0);
    let y = if near.y - h - 6.0 > panel.y + 8.0 { near.y - h - 6.0 } else { (near.bottom() + 6.0).min(panel.bottom() - h - 8.0) };
    ui.snap(id("start-menu"), 0, 0.0);
    st.menu = Some((menu, rect(x, y, w, h)));
    ui.redraw();
}

fn content(ui: &mut Ui, cx: &mut Cx, st: &mut StartState, r: Rect) {
    let mut area = r;
    let below = cx.config.start.search_below;
    let foot = area.cut_bottom(76.0);
    let field = if below {
        let low = area.cut_bottom(80.0);
        area.cut_top(12.0);
        rect(low.x + PAD, low.y + 12.0, low.w - 2.0 * PAD, 56.0)
    } else {
        let top = area.cut_top(PAD + 56.0 + 12.0);
        rect(top.x + PAD, top.y + PAD, top.w - 2.0 * PAD, 56.0)
    };
    if ui.search_bar(id(FIELD), field, &mut st.query, "Search apps, files and settings") {
        st.selected = 0;
        ui.scroll_to(id(SCROLL), 0.0);
        if cx.config.search.files {
            cx.files.query(st.query.trim(), 60);
        }
    }
    footer(ui, cx, st, foot, r);
    ui.fill(rect(foot.x + PAD, foot.y, foot.w - 2.0 * PAD, 1.0), 0.0, ui.s.outline_variant);
    if st.query.trim().is_empty() {
        library(ui, cx, st, area, r);
    } else {
        results(ui, cx, st, area, r);
    }
    if ui.take_key(VK_ESCAPE) {
        if st.query.is_empty() {
            cx.act(Action::ClosePanel);
        } else {
            st.query.clear();
            st.selected = 0;
            ui.redraw();
        }
    }
}

// ---- apps ----------------------------------------------------------------------------------

/// Size of one app in the menu.
fn cell(cx: &Cx) -> (f32, f32) {
    let s = &cx.config.start;
    match (s.list, s.names) {
        (true, _) => (0.0, (s.icon + 14.0).max(44.0)),
        (_, true) => ((s.icon + 61.33).max(96.0), s.icon + 68.0),
        (_, false) => (s.icon + 40.0, s.icon + 36.0),
    }
}

pub fn size(cx: &Cx) -> (f32, f32) {
    let s = &cx.config.start;
    let w = if s.list { 105.33 } else { cell(cx).0 } * s.columns as f32;
    ((w + 2.0 * (PAD - 8.0)).max(420.0), s.height)
}

/// A title, the apps under it, and whether it lies on a card.
type Block = (String, Vec<usize>, bool);

fn blocks(cx: &Cx) -> Vec<Block> {
    let (s, apps) = (&cx.config.start, &cx.apps);
    let place = |id: &str| apps.iter().position(|a| a.id == id);
    let mut all: Vec<Block> = Vec::new();
    if s.show_pinned {
        let pins: Vec<_> = s.pinned.iter().flatten().filter_map(|p| place(p)).collect();
        all.push(("Pinned".to_owned(), pins, true));
    }
    if s.show_used {
        let used = cx.usage.most().into_iter().filter(|id| !s.hidden.iter().any(|h| h == id)).filter_map(place);
        all.push(("Most used".to_owned(), used.take(s.columns as usize).collect(), false));
    }
    // With nothing chosen the menu would be empty.
    if s.show_all || all.iter().all(|b| b.1.is_empty()) {
        let shown = (0..apps.len()).filter(|i| !s.hidden.contains(&apps[*i].id));
        if s.letters {
            for i in shown {
                let first = apps[i].name.chars().next().filter(|c| c.is_alphabetic());
                let title = first.map_or("#".to_owned(), |c| c.to_uppercase().to_string());
                match all.last_mut().filter(|b| b.0 == title) {
                    Some(b) => b.1.push(i),
                    None => all.push((title, vec![i], false)),
                }
            }
        } else {
            all.push(("All apps".to_owned(), shown.collect(), false));
        }
    }
    all.retain(|b| !b.1.is_empty());
    all
}

fn library(ui: &mut Ui, cx: &mut Cx, st: &mut StartState, view: Rect, panel: Rect) {
    if !cx.apps_loaded {
        ui.text(view, "Loading apps…", text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Center);
        return;
    }
    let blocks = blocks(cx);
    let inside = view.w - 2.0 * (PAD - 8.0);
    let columns = if cx.config.start.list { (inside / 250.0).floor().max(1.0) as usize } else { cx.config.start.columns as usize };
    let tile = cell(cx).1;
    let tall = |b: &Block| 44.0 + b.1.len().div_ceil(columns) as f32 * tile;
    let height = blocks.iter().map(|b| tall(b) + 12.0).sum();
    ui.scroll(id(SCROLL), view, height, |ui, c| {
        let mut c = c.inset_xy(PAD - 8.0, 0.0);
        for block in &blocks {
            let (title, apps, card) = block;
            let mut inner = c.cut_top(tall(block));
            c.cut_top(12.0);
            // The number of apps can be large, and only what is near the view is drawn.
            if inner.bottom() < view.y - tile || inner.y > view.bottom() + tile {
                continue;
            }
            if *card {
                ui.fill(inner, shape::XL, ui.s.surface_container_highest.alpha(0.55));
            }
            let head = inner.cut_top(44.0);
            ui.text(head.inset_xy(20.0, 0.0), title, text::TITLE_SMALL, ui.s.primary, Align::Start);
            tiles(ui, cx, st, inner, view, panel, apps, (title, columns));
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn tiles(
    ui: &mut Ui,
    cx: &mut Cx,
    st: &mut StartState,
    area: Rect,
    view: Rect,
    panel: Rect,
    apps: &[usize],
    (block, columns): (&str, usize),
) {
    let list = cx.apps.clone();
    let (tile, size) = (cell(cx).1, cx.config.start.icon);
    let (rows, names) = (cx.config.start.list, cx.config.start.names);
    let width = area.w / columns as f32;
    // Only the visible rows exist, and one more on each side for the Tab key to go to.
    let first = ((view.y - area.y) / tile - 1.0).floor().max(0.0) as usize * columns;
    let last = (((view.bottom() - area.y) / tile + 1.0).ceil().max(0.0) as usize * columns).min(apps.len());
    for i in first..last.max(first) {
        let app = &list[apps[i]];
        let at = rect(area.x + (i % columns) as f32 * width, area.y + (i / columns) as f32 * tile, width, tile);
        let cell = at.inset(if rows { 1.0 } else { 3.0 });
        let resp = ui.interact(id(("tile", block, &app.id)), cell, Sense::CLICK, Info::button(&app.name));
        ui.state_layer(&resp, cell, shape::L_INCREASED, ui.s.on_surface);
        let shrink = ui.spring(resp.id, 3, if resp.pressed { 0.9 } else { 1.0 }, motion::FAST_SPATIAL);
        let icon = if rows {
            rect(cell.x + 12.0, cell.y, size, cell.h).centered(size, size)
        } else if names {
            rect(cell.x, cell.y + 12.0, cell.w, size + 4.0).centered(size, size)
        } else {
            cell.centered(size, size)
        };
        ui.with_scale(shrink, icon.center(), |ui| cx.draw_icon(ui, &IconSource::App(app.id.clone()), icon));
        if rows {
            let label = rect(icon.right() + 14.0, cell.y, cell.right() - icon.right() - 22.0, cell.h);
            ui.text(label, &app.name, text::BODY_LARGE, ui.s.on_surface, Align::Start);
        } else if names {
            let label = rect(cell.x + 4.0, cell.y + size + 22.0, cell.w - 8.0, 32.0);
            ui.paragraph(label, &app.name, text::LABEL_MEDIUM, ui.s.on_surface, Align::Center, 2);
        } else {
            ui.hint(&resp, &app.name);
        }
        if resp.clicked {
            launch(cx, &app.id);
        }
        if resp.right_clicked {
            let menu = app_menu(cx, apps[i]);
            open_menu(ui, st, menu, cell, panel);
        }
    }
}

fn launch(cx: &mut Cx, app: &str) {
    cx.act(Action::Launch(app.to_owned()));
    cx.act(Action::ClosePanel);
}

fn app_menu(cx: &Cx, index: usize) -> Menu {
    let app = &cx.apps[index];
    let has = |list: &Option<Vec<String>>| list.as_ref().is_some_and(|l| l.contains(&app.id));
    let (bar, start) = (has(&cx.config.taskbar.pinned), has(&cx.config.start.pinned));
    let mut manage = vec![
        item(
            if start { Icon::KEEP_OFF } else { Icon::KEEP },
            if start { "Unpin from Start" } else { "Pin to Start" },
            Action::PinToStart(app.id.clone(), !start),
        ),
        item(
            if bar { Icon::KEEP_OFF } else { Icon::KEEP },
            if bar { "Unpin from taskbar" } else { "Pin to taskbar" },
            Action::PinToTaskbar(app.id.clone(), !bar),
        ),
    ];
    if let Some(path) = &app.target {
        manage.push(item(Icon::FOLDER_OPEN, "Open file location", Action::ShowInFolder(path.clone())));
    }
    let hidden = cx.config.start.hidden.contains(&app.id);
    manage.push(item(
        if hidden { Icon::VISIBILITY } else { Icon::VISIBILITY_OFF },
        if hidden { "Show in all apps" } else { "Hide from all apps" },
        Action::HideInStart(app.id.clone(), !hidden),
    ));
    let remove = match uninstall::find(app) {
        Some(how @ Uninstaller::Package(_)) => item(Icon::DELETE, "Uninstall…", Action::AskUninstall(how, app.name.clone())),
        Some(how) => item(Icon::DELETE, "Uninstall…", Action::Uninstall(how, app.name.clone())),
        None => item(Icon::DELETE, "Look for it in Windows Settings", Action::Open("ms-settings:appsfeatures".into())),
    };
    vec![
        vec![
            item(Icon::LAUNCH, "Open", Action::Launch(app.id.clone())),
            item(Icon::ADMIN_PANEL_SETTINGS, "Run as administrator", Action::LaunchAsAdmin(app.id.clone())),
        ],
        manage,
        vec![remove],
    ]
}

// ---- search --------------------------------------------------------------------------------

fn find(cx: &mut Cx, query: &str) -> Vec<Hit> {
    let mut hits = Vec::new();
    if cx.config.search.calculator
        && let Some(answer) = calculate(query)
    {
        hits.push(Hit::Answer(answer));
    }
    let usage = &cx.usage;
    hits.extend(cx.matcher.search(&cx.items, query, &|id| usage.of(id), 7).into_iter().map(|m| Hit::App(m.index)));
    if cx.config.search.settings {
        let none = |_: &str| Default::default();
        hits.extend(cx.matcher.search(&cx.settings_items, query, &none, 4).into_iter().map(|m| Hit::Setting(m.index)));
    }
    let files = cx.files.results();
    // The reply may belong to an older query. It is shown only when it matches this one.
    if cx.config.search.files && files.query == query {
        hits.extend(best_files(&files.hits, query).into_iter().map(Hit::File));
    }
    hits
}

/// Everything returns the most recent matches. This puts names that fit the query first and keeps
/// that order otherwise.
fn best_files(hits: &[FileHit], query: &str) -> Vec<FileHit> {
    let q = query.to_lowercase();
    let noise = |h: &FileHit| {
        let p = h.path.to_string_lossy().to_lowercase();
        ["\\appdata\\", "\\windows\\", "\\programdata\\", "\\target\\", "\\node_modules\\", "\\$recycle.bin\\", "\\.git\\"]
            .iter()
            .any(|n| p.contains(n))
    };
    let mut ranked: Vec<(u32, usize)> = hits
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let name = h.name.to_lowercase();
            let stem = name.rsplit_once('.').map_or(&*name, |(s, _)| s);
            let fit = if name == q || stem == q {
                0
            } else if name.starts_with(&q) {
                1
            } else if name.contains(&q) {
                2
            } else {
                3
            };
            (fit + if noise(h) { 10 } else { 0 }, i)
        })
        .collect();
    ranked.sort_unstable();
    ranked.into_iter().take(6).map(|(_, i)| hits[i].clone()).collect()
}

fn section(hit: &Hit) -> &'static str {
    match hit {
        Hit::App(_) => "Apps",
        Hit::Setting(_) => "Settings",
        Hit::File(_) => "Files",
        Hit::Answer(_) => "Calculator",
    }
}

fn results(ui: &mut Ui, cx: &mut Cx, st: &mut StartState, view: Rect, panel: Rect) {
    let query = st.query.trim().to_owned();
    let files = cx.files.results();
    let fresh = st.seen.as_ref().is_some_and(|(q, a, f)| *q == query && Arc::ptr_eq(a, &cx.apps) && Arc::ptr_eq(f, &files));
    if !fresh {
        st.hits = find(cx, &query);
        st.seen = Some((query.clone(), cx.apps.clone(), files));
    }
    let hits = st.hits.clone();
    if hits.is_empty() {
        let help = if cx.config.search.files && !cx.files.results().available {
            "Install and run Everything to search files too."
        } else {
            "Check the spelling or try another word."
        };
        panels::empty(ui, view, Icon::SEARCH, "No results", help);
        return;
    }
    let mut moved = false;
    for (key, step) in [(VK_DOWN, 1), (VK_UP, hits.len() - 1)] {
        if ui.take_key(key) {
            st.selected = (st.selected.min(hits.len() - 1) + step) % hits.len();
            moved = true;
        }
    }
    st.selected = st.selected.min(hits.len() - 1);
    let sections = 1 + hits.windows(2).filter(|w| section(&w[0]) != section(&w[1])).count();
    let height = hits.len() as f32 * (ROW + 2.0) + sections as f32 * 38.0 + 12.0;
    let enter = ui.take_key(VK_RETURN);
    let mut y = 0.0;
    let mut selected_at = (0.0, 0.0);
    ui.scroll(id(SCROLL), view, height, |ui, c| {
        for (i, hit) in hits.iter().enumerate() {
            let begins = i == 0 || section(&hits[i - 1]) != section(hit);
            if begins {
                let title = rect(c.x + PAD + 4.0, c.y + y + 8.0, c.w - 2.0 * PAD, 30.0);
                ui.text(title, section(hit), text::TITLE_SMALL, ui.s.primary, Align::Start);
                y += 38.0;
            }
            let start = hits[..i].iter().rposition(|h| section(h) != section(hit)).map_or(0, |p| p + 1);
            let count = hits[start..].iter().take_while(|h| section(h) == section(hit)).count();
            let row = rect(c.x + PAD, c.y + y, c.w - 2.0 * PAD, ROW);
            if i == st.selected {
                selected_at = (if i == 0 { 0.0 } else { y }, y + ROW + 12.0);
            }
            result_row(ui, cx, st, hit, row, (i - start, count), i == st.selected, enter, panel);
            y += ROW + 2.0;
        }
    });
    if moved {
        ui.scroll_into_view(id(SCROLL), view.h, selected_at.0, selected_at.1);
        ui.redraw();
    }
}

#[allow(clippy::too_many_arguments)]
fn result_row(
    ui: &mut Ui,
    cx: &mut Cx,
    st: &mut StartState,
    hit: &Hit,
    row: Rect,
    place: (usize, usize),
    selected: bool,
    enter: bool,
    panel: Rect,
) {
    let s = ui.s;
    let (title, sub, icon): (String, Option<String>, Result<IconSource, Icon>) = match hit {
        Hit::App(i) => (cx.apps[*i].name.clone(), None, Ok(IconSource::App(cx.apps[*i].id.clone()))),
        Hit::Setting(i) => (WINDOWS_SETTINGS[*i].name.to_owned(), None, Err(Icon::SETTINGS)),
        Hit::File(f) => {
            let parent = f.path.parent().map(|p| p.display().to_string());
            (f.name.clone(), parent, if f.is_dir { Err(Icon::FOLDER) } else { Ok(IconSource::Path(f.path.clone())) })
        }
        Hit::Answer(a) => (a.clone(), Some("Press Enter to copy".to_owned()), Err(Icon::CALCULATE)),
    };
    let key: Id = match hit {
        Hit::App(i) => id(("hit-app", &cx.apps[*i].id)),
        Hit::Setting(i) => id(("hit-setting", i)),
        Hit::File(f) => id(("hit-file", &f.path)),
        Hit::Answer(_) => id("hit-answer"),
    };
    let resp = ui.interact(key, row, Sense::CLICK, Info::button(&title));
    let on = ui.spring(key, 0, f32::from(u8::from(selected)), motion::DEFAULT_EFFECTS);
    let corners = Ui::group_shape(place.0, place.1).lerp(shape::L_INCREASED.into(), on);
    ui.fill(row, corners, s.surface_container_highest.alpha(0.55).lerp(s.secondary_container, on));
    let color = s.on_surface.lerp(s.on_secondary_container, on);
    ui.state_layer(&resp, row, corners, color);
    let mut inner = row.inset_xy(14.0, 0.0);
    let at = inner.cut_left(32.0).centered(32.0, 32.0);
    match &icon {
        Ok(source) => cx.draw_icon(ui, source, at),
        Err(icon) => ui.icon(at, *icon, 24.0, 1.0, s.on_surface_variant),
    }
    inner.cut_left(14.0);
    if selected {
        ui.icon(inner.cut_right(24.0), Icon::ARROW_FORWARD, 20.0, 1.0, color);
        inner.cut_right(8.0);
    }
    let soft = s.on_surface_variant.lerp(s.on_secondary_container.alpha(0.8), on);
    match sub {
        Some(sub) => {
            let b = inner.centered(inner.w, 38.0);
            ui.text(rect(b.x, b.y, b.w, 21.0), &title, text::BODY_LARGE, color, Align::Start);
            ui.text(rect(b.x, b.y + 21.0, b.w, 17.0), &sub, text::BODY_SMALL, soft, Align::Start);
        }
        None => {
            ui.text(inner, &title, text::BODY_LARGE, color, Align::Start);
        }
    }
    if resp.clicked || enter && selected {
        match hit {
            Hit::App(i) => {
                let app = cx.apps[*i].id.clone();
                cx.act(Action::Launch(app));
            }
            Hit::Setting(i) => cx.act(Action::Open(WINDOWS_SETTINGS[*i].uri.to_owned())),
            Hit::File(f) => cx.act(Action::Open(f.path.to_string_lossy().into_owned())),
            Hit::Answer(a) => cx.act(Action::Copy(a.clone())),
        }
        cx.act(Action::ClosePanel);
    }
    if resp.right_clicked {
        let menu = match hit {
            Hit::App(i) => app_menu(cx, *i),
            Hit::File(f) => vec![vec![
                item(Icon::OPEN_IN_NEW, "Open", Action::Open(f.path.to_string_lossy().into_owned())),
                item(Icon::FOLDER_OPEN, "Show in folder", Action::ShowInFolder(f.path.clone())),
                item(Icon::CONTENT_COPY, "Copy path", Action::Copy(f.path.to_string_lossy().into_owned())),
            ]],
            _ => return,
        };
        open_menu(ui, st, menu, row, panel);
    }
}

// ---- footer --------------------------------------------------------------------------------

fn account(ui: &mut Ui, cx: &mut Cx, st: &mut StartState, row: Rect, panel: Rect) {
    let s = ui.s;
    let name = cx.user.name.clone();
    let width = (ui.gfx.measure(&name, text::TITLE_MEDIUM) + 72.0).min(row.w - 16.0);
    let account = rect(row.x - 4.0, row.y, width, row.h);
    let resp = ui.interact(id("account"), account, Sense::CLICK, Info::button(&name));
    let radius = ui.press_morph(&resp, shape::FULL, shape::M);
    ui.state_layer(&resp, account, radius, s.on_surface);
    let face = rect(account.x + 6.0, account.y, 40.0, account.h).centered(40.0, 40.0);
    match &cx.avatar {
        Some(picture) => ui.image(picture, face, 20.0, 1.0),
        None => {
            ui.circle(face.center(), 20.0, s.tertiary_container);
            let initial = name.chars().next().map_or_else(|| "?".to_owned(), |c| c.to_uppercase().to_string());
            ui.text(face, &initial, text::TITLE_MEDIUM, s.on_tertiary_container, Align::Center);
        }
    }
    ui.text(
        rect(face.right() + 12.0, account.y, account.right() - face.right() - 20.0, account.h),
        &name,
        text::TITLE_MEDIUM,
        s.on_surface,
        Align::Start,
    );
    if resp.clicked {
        let entries = vec![vec![
            item(Icon::ACCOUNT_CIRCLE, "Account settings", Action::Open("ms-settings:yourinfo".into())),
            item(Icon::LOCK, "Lock", Action::Power(PowerAction::Lock)),
            item(Icon::LOGOUT, "Sign out", Action::Power(PowerAction::SignOut)),
        ]];
        open_menu(ui, st, entries, account, panel);
    }
}

fn footer(ui: &mut Ui, cx: &mut Cx, st: &mut StartState, r: Rect, panel: Rect) {
    let mut row = r.inset_xy(PAD, 12.0);
    let power = row.cut_right(48.0).centered(48.0, 48.0);
    row.cut_right(8.0);
    let settings = row.cut_right(48.0).centered(48.0, 48.0);
    row.cut_right(8.0);
    // Takes the place of the other one when that is off.
    let files = if cx.config.start.settings { row.cut_right(48.0).centered(48.0, 48.0) } else { settings };
    if cx.config.start.account {
        account(ui, cx, st, row, panel);
    }
    if cx.config.start.files && ui.icon_button(id("start-files"), files, Icon::FOLDER, "Files", Emphasis::Tonal, None).clicked {
        cx.act(Action::Files);
        cx.act(Action::ClosePanel);
    }
    if cx.config.start.settings
        && ui.icon_button(id("start-settings"), settings, Icon::SETTINGS, "Monet settings", Emphasis::Tonal, None).clicked
    {
        cx.act(Action::Settings(Page::Appearance));
        cx.act(Action::ClosePanel);
    }
    if ui.icon_button(id("power"), power, Icon::POWER_SETTINGS_NEW, "Power", Emphasis::Filled, None).clicked {
        let entries = cx
            .power
            .iter()
            .filter(|a| !matches!(a, PowerAction::Lock | PowerAction::SignOut))
            .map(|a| {
                let (icon, label) = match a {
                    PowerAction::Sleep => (Icon::BEDTIME, "Sleep"),
                    PowerAction::Hibernate => (Icon::MODE_STANDBY, "Hibernate"),
                    PowerAction::Restart => (Icon::RESTART_ALT, "Restart"),
                    _ => (Icon::POWER_SETTINGS_NEW, "Shut down"),
                };
                item(icon, label, Action::Power(*a))
            })
            .collect();
        open_menu(ui, st, vec![entries], power, panel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_that_fit_the_name_come_before_recent_noise() {
        let hit = |p: &str| FileHit { name: p.rsplit('\\').next().unwrap().into(), path: p.into(), is_dir: false };
        let hits = [
            hit(r"C:\Users\a\AppData\Local\report.tmp"),
            hit(r"D:\old\my report.txt"),
            hit(r"D:\docs\Report.docx"),
            hit(r"D:\docs\report 2.docx"),
        ];
        let names: Vec<String> = best_files(&hits, "report").into_iter().map(|h| h.name).collect();
        assert_eq!(names, ["Report.docx", "report 2.docx", "my report.txt", "report.tmp"]);
    }
}
