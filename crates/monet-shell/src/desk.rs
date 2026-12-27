//! The desktop page of the settings: widgets to choose from, and those that are there.

use monet_material::{shape, text};
use monet_ui::{Align, Emphasis, Icon, Rect, Ui, id, point, rect};

use crate::{
    cards::{self, CardState},
    config::{Arrange, Card, CardKind, DeskIcons, Task},
    cx::{Action, Cx},
    settings::{ROW, group, heading, row, slider_row, switch_row},
};

/// A widget in the gallery, with its picture, name and button.
const TILE: f32 = 232.0;
const PICTURE: f32 = 152.0;

/// Returns the height that the page needs.
pub fn draw(ui: &mut Ui, cx: &mut Cx, area: Rect) -> f32 {
    let mut c = area;
    let placed = cx.config.desktop.cards.clone();

    icons(ui, &mut cx.config.desktop.icons, &cx.displays, &mut c);

    heading(ui, &mut c, "Widgets");
    let mut rows = group(&mut c, 3, 2.0 * ROW + 84.0);
    let mut arranging = cx.arranging;
    let about = if placed.is_empty() { "Add one first" } else { "Drag them on the desktop. Esc ends it" };
    if switch_row(ui, &mut rows, Icon::DRAG_INDICATOR, "Arrange widgets", about, &mut arranging) {
        cx.act(Action::ArrangeCards(arranging));
    }
    let percent = |v: f32| format!("{:.0} %", v * 100.0);
    slider_row(ui, &mut rows, Icon::CONTRAST, "Opacity of the background", &mut cx.config.desktop.opacity, (0.2, 1.0), 0.05, percent);

    let about = "With a picture that Monet shows and that does not follow the mouse. What is the front, Wallpaper says";
    switch_row(ui, &mut rows, Icon::VIEW_AGENDA, "Behind the front of the wallpaper", about, &mut cx.config.desktop.depth);

    if !placed.is_empty() {
        heading(ui, &mut c, "On the desktop");
        let mut rows = group(&mut c, placed.len(), placed.len() as f32 * ROW);
        for card in &placed {
            let (icon, name) = cards::describe(card.kind);
            let mut r = row(ui, &mut rows, ROW);
            let remove = r.cut_right(64.0).centered(40.0, 40.0);
            let place = if card.display.is_empty() { "on the main display" } else { "on another display" };
            let about = format!("{} × {} cells, {place}", card.w, card.h);
            ui.row_content(r, Some(icon), name, Some(&about), ui.s.on_surface, ui.s.on_surface_variant);
            if ui.icon_button(id(("card-x", card.id)), remove, Icon::DELETE, &format!("Remove: {name}"), Emphasis::Plain, None).clicked {
                cx.act(Action::RemoveCard(card.id));
                // The next row is under the mouse now.
                ui.ignore_presses(std::time::Duration::from_millis(crate::app::double_click_time()));
            }
        }
    }

    heading(ui, &mut c, "Add widgets");
    let columns = ((c.w + 12.0) / (200.0 + 12.0)).floor().max(1.0) as usize;
    let width = (c.w - 12.0 * (columns - 1) as f32) / columns as f32;
    let top = c.y;
    for (i, kind) in cards::KINDS.into_iter().enumerate() {
        let (x, y) = (i % columns, i / columns);
        let r = rect(c.x + x as f32 * (width + 12.0), top + y as f32 * (TILE + 12.0), width, TILE);
        let (_, name) = cards::describe(kind);
        let fill = if ui.s.dark { ui.s.surface_container_high } else { ui.s.surface_bright };
        ui.fill(r, shape::XL, fill);
        let room = rect(r.x, r.y, r.w, PICTURE).inset(12.0);
        // The widget itself, smaller.
        let size = cards::sizes(kind)[2];
        let (w, h) = cards::extent(size);
        let zoom = (room.w / w).min(room.h / h).min(0.8);
        let shown = room.centered(w * zoom, h * zoom);
        let mut card = Card { id: 0, kind, display: String::new(), x: 0.0, y: 0.0, w: size.0, h: size.1, tasks: examples(kind) };
        if !ui.visible(r).is_empty() {
            ui.without_input(true, |ui| {
                ui.with_scale(zoom, point(shown.x, shown.y), |ui| {
                    cards::draw(ui, cx, &mut card, &mut CardState::default(), rect(shown.x, shown.y, w, h));
                });
            });
        }
        let line = rect(r.x + 16.0, r.y + PICTURE, r.w - 32.0, 24.0);
        ui.text(line, name, text::TITLE_SMALL, ui.s.on_surface, Align::Center);
        let label = "Add";
        let wide = ui.button_width(label, true);
        let at = rect(r.x, r.bottom() - 52.0, r.w, 40.0).centered(wide, 40.0);
        let resp = ui.button(id(("card-add", kind)), at, label, Some(Icon::ADD), Emphasis::Tonal);
        if resp.clicked {
            cx.act(Action::AddCard(kind));
        }
    }
    let lines = cards::KINDS.len().div_ceil(columns) as f32;
    c.cut_top(lines * (TILE + 12.0));
    c.y - area.y + 24.0
}

fn icons(ui: &mut Ui, i: &mut DeskIcons, displays: &[String], c: &mut Rect) {
    let mut rows = group(c, 1, ROW);
    let about = "Instead of those of Explorer. Turning this off leaves the desktop as it was";
    switch_row(ui, &mut rows, Icon::APPS, "Icons of Monet on the desktop", about, &mut i.enabled);
    if !i.enabled {
        return;
    }
    c.cut_top(12.0);
    const ORDERS: [(Arrange, &str); 4] =
        [(Arrange::Free, "Where I put them"), (Arrange::Name, "By name"), (Arrange::Kind, "By kind"), (Arrange::Modified, "Newest first")];
    let chosen = ORDERS.iter().position(|o| o.0 == i.arrange).unwrap_or(0);
    if let Some(n) = ui.choice(id("icons-order"), c.cut_top(48.0), &ORDERS.map(|o| o.1), chosen) {
        i.arrange = ORDERS[n].0;
    }
    c.cut_top(12.0);
    let mut rows = group(c, 8, 6.0 * ROW + 2.0 * 84.0);
    let dp = |v: f32| format!("{v:.0}");
    slider_row(ui, &mut rows, Icon::OPEN_IN_FULL, "Size of the icons", &mut i.size, (32.0, 96.0), 4.0, dp);
    slider_row(ui, &mut rows, Icon::SWAP_HORIZ, "Room between them", &mut i.spacing, (0.0, 48.0), 4.0, dp);
    switch_row(ui, &mut rows, Icon::GRID_VIEW, "Snap to the grid", "Off lets you put them anywhere", &mut i.snap);
    switch_row(ui, &mut rows, Icon::TEXT_FIELDS, "Names", "", &mut i.labels);
    switch_row(ui, &mut rows, Icon::DELETE, "Recycle Bin", "", &mut i.bin);
    switch_row(ui, &mut rows, Icon::COMPUTER, "This PC", "", &mut i.computer);
    switch_row(ui, &mut rows, Icon::PERSON, "Your folder", "", &mut i.home);
    switch_row(ui, &mut rows, Icon::LAN, "Network", "", &mut i.network);
    if displays.len() > 1 {
        c.cut_top(12.0);
        let mut names: Vec<String> =
            (1..=displays.len()).map(|n| if n == 1 { "Main display".into() } else { format!("Display {n}") }).collect();
        names.push("All displays".into());
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let chosen = if i.all { displays.len() } else { displays.iter().position(|d| *d == i.display).unwrap_or(0) };
        if let Some(n) = ui.choice(id("icons-display"), c.cut_top(48.0), &names, chosen) {
            i.all = n == displays.len();
            if let Some(display) = displays.get(n) {
                i.display.clone_from(display);
            }
        }
    }
}

/// Something to see in the picture of the tasks.
fn examples(kind: CardKind) -> Vec<Task> {
    let task = |text: &str, done| Task { text: text.into(), done };
    if kind == CardKind::Tasks { vec![task("Water the plants", false), task("Buy bread", true)] } else { vec![] }
}
