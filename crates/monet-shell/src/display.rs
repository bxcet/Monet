//! Monitor brightness: taskbar widget and panel.

use std::sync::Arc;

use monet_material::{Color, text};
use monet_platform::brightness::{Control, Displays};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Sense, Ui, id, rect};

use crate::{
    bar::{SLIDER, level_area, pill, track},
    cx::{Action, Cx, Panel},
    panels::empty,
};

fn displays(cx: &Cx) -> Arc<Displays> {
    cx.brightness.as_ref().map(|b| b.displays()).unwrap_or_default()
}

fn icon(level: f32) -> Icon {
    match level {
        l if l < 0.34 => Icon::BRIGHTNESS_LOW,
        l if l < 0.67 => Icon::BRIGHTNESS_MEDIUM,
        _ => Icon::BRIGHTNESS_HIGH,
    }
}

pub fn widget(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let all = displays(cx);
    let first = all.list.first();
    let label = match first {
        Some(d) => format!("{}: {:.0}%", d.name, d.brightness * 100.0),
        None if all.ready => "No display with brightness control".to_owned(),
        None => "Looking for displays…".to_owned(),
    };
    let resp = ui.interact(id("brightness"), r, Sense::CLICK | Sense::WHEEL, Info::button(&label));
    pill(ui, cx, &resp, r, "brightness", Color::TRANSPARENT);
    let mut inner = level_area(r);
    let color = ui.s.on_surface;
    ui.icon(inner.cut_left(22.0), icon(first.map_or(0.5, |d| d.brightness)), 22.0, 1.0, color);
    let value = first.map_or_else(|| "–".to_owned(), |d| format!("{:.0}", d.brightness * 100.0));
    ui.text(inner, &value, text::LABEL_LARGE, color, Align::End);
    cx.tip(resp.id, label);
    let mut step = resp.wheel * 0.05;
    if r.w >= SLIDER
        && let Some(d) = first
        && let Some(v) = track(ui, inner, id("bar-brightness"), d.brightness, "Brightness")
    {
        step = v - d.brightness;
    }
    if step != 0.0
        && let Some(service) = &cx.brightness
    {
        // All displays move by the same step, which keeps their differences.
        for d in &all.list {
            service.set_brightness(&d.id, (d.brightness + step).clamp(0.0, 1.0));
        }
    }
    if resp.clicked || resp.right_clicked {
        cx.act(Action::Toggle(Panel::Brightness, r));
    }
}

/// Values from when the panel was opened, for the reset button.
#[derive(Default)]
pub struct DisplayState {
    before: Option<Arc<Displays>>,
}

const PAD: f32 = 20.0;

pub fn panel_size(cx: &Cx) -> (f32, f32) {
    let all = displays(cx);
    if all.list.is_empty() {
        return (384.0, 240.0);
    }
    let each = |contrast: bool| if contrast { 132.0 } else { 88.0 };
    let rows: f32 = all.list.iter().map(|d| each(d.contrast.is_some())).sum();
    (384.0, 2.0 * PAD + 40.0 + rows + if all.unsupported.is_empty() { 0.0 } else { 44.0 } + 48.0)
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, st: &mut DisplayState, r: Rect) {
    let all = displays(cx);
    let s = ui.s;
    let mut area = r.inset(PAD);
    if all.list.is_empty() {
        let (title, help) = if all.ready {
            ("No brightness control", "None of the displays answers. Many monitors have a DDC/CI switch in their own menu.")
        } else {
            ("Looking for displays", "Monitors answer slowly. This takes a moment.")
        };
        return empty(ui, area, Icon::BRIGHTNESS_6, title, help);
    }
    let before = st.before.get_or_insert_with(|| all.clone()).clone();
    ui.text(area.cut_top(40.0), "Brightness", text::TITLE_LARGE, s.on_surface, Align::Start);
    for d in &all.list {
        let head = area.cut_top(28.0);
        ui.text(head, &d.name, text::TITLE_SMALL, s.on_surface, Align::Start);
        let kind = if d.control == Control::Ddc { "Monitor" } else { "Built-in" };
        ui.text(head, kind, text::LABEL_MEDIUM, s.on_surface_variant, Align::End);
        let mut row = area.cut_top(60.0);
        let mut track = rect(row.x, row.y + 6.0, row.w, 44.0);
        let number = track.cut_right(48.0);
        let label = format!("Brightness of {}", d.name);
        let change = ui.slider(id(("brightness", &d.id)), track, d.brightness, &label, Some(icon(d.brightness)));
        ui.text(number, &format!("{:.0}", d.brightness * 100.0), text::TITLE_MEDIUM, s.on_surface, Align::End);
        if let (Some(v), Some(service)) = (change, &cx.brightness) {
            service.set_brightness(&d.id, v);
        }
        if let Some(contrast) = d.contrast {
            row = area.cut_top(44.0);
            ui.icon(row.cut_left(24.0), Icon::CONTRAST, 20.0, 1.0, s.on_surface_variant);
            row.cut_left(12.0);
            let number = row.cut_right(48.0);
            let label = format!("Contrast of {}", d.name);
            let change = ui.slider(id(("contrast", &d.id)), row.centered(row.w, 14.0), contrast, &label, None);
            ui.text(number, &format!("{:.0}", contrast * 100.0), text::LABEL_LARGE, s.on_surface_variant, Align::End);
            if let (Some(v), Some(service)) = (change, &cx.brightness) {
                service.set_contrast(&d.id, v);
            }
        }
    }
    if !all.unsupported.is_empty() {
        let note = format!("Without control: {}", all.unsupported.join(", "));
        ui.text(area.cut_top(44.0), &note, text::BODY_SMALL, s.on_surface_variant, Align::Start);
    }
    let foot = area.cut_bottom(40.0);
    let label = "Display settings";
    let w = ui.button_width(label, true);
    if ui.button(id("display-settings"), rect(foot.right() - w, foot.y, w, 40.0), label, Some(Icon::SETTINGS), Emphasis::Tonal).clicked {
        cx.act(Action::Open("ms-settings:display".into()));
        cx.act(Action::ClosePanel);
    }
    let changed = |d: &&monet_platform::brightness::Display| {
        all.list.iter().any(|n| n.id == d.id && (n.brightness != d.brightness || n.contrast != d.contrast))
    };
    if before.list.iter().any(|d| changed(&d)) {
        let label = "Reset";
        let w = ui.button_width(label, true);
        if ui.button(id("brightness-reset"), rect(foot.x, foot.y, w, 40.0), label, Some(Icon::UNDO), Emphasis::Plain).clicked
            && let Some(service) = &cx.brightness
        {
            for d in before.list.iter().filter(changed) {
                service.set_brightness(&d.id, d.brightness);
                if let Some(c) = d.contrast {
                    service.set_contrast(&d.id, c);
                }
            }
        }
    }
}
