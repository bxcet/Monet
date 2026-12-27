//! The settings window, including the widget layout editor.

use monet_material::{Color, Scheme, SchemeSpec, Variant, motion, shape, text};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Response, Role, Sense, Ui, id, point, rect};

use crate::{
    config::{Config, Corner, FilesStart, Hide, IconStyle, Mode, Pace, Place, Widget},
    custom::NAMES,
    cx::{Action, Cx},
    desk, places,
    wallpaper::page,
};
use monet_weather::City;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Appearance,
    Wallpaper,
    Desktop,
    Taskbar,
    Layout,
    Profiles,
    Automation,
    Start,
    Keys,
    Clipboard,
    Files,
    Notifications,
    Weather,
    Prayer,
    System,
}

const PAGES: [(Page, Icon, &str); 15] = [
    (Page::Appearance, Icon::PALETTE, "Material You"),
    (Page::Wallpaper, Icon::WALLPAPER, "Wallpaper"),
    (Page::Desktop, Icon::DESKTOP_WINDOWS, "Desktop"),
    (Page::Taskbar, Icon::BOTTOM_NAVIGATION, "Taskbar"),
    (Page::Layout, Icon::WIDGETS, "Widgets and layout"),
    (Page::Profiles, Icon::AUTO_AWESOME, "Profiles"),
    (Page::Automation, Icon::BOLT, "Automation"),
    (Page::Start, Icon::APPS, "Start and search"),
    (Page::Keys, Icon::KEYBOARD, "Keys and menus"),
    (Page::Clipboard, Icon::CONTENT_PASTE, "Clipboard"),
    (Page::Files, Icon::FOLDER, "Files"),
    (Page::Notifications, Icon::NOTIFICATIONS, "Notifications"),
    (Page::Weather, Icon::PARTLY_CLOUDY_DAY, "Weather"),
    (Page::Prayer, Icon::MOSQUE, "Prayer times"),
    (Page::System, Icon::INFO, "Recovery and about"),
];

/// Accent colours to pick from. These seeds spread over the hue circle; the scheme makes the rest.
pub const ACCENTS: [(u32, &str); 12] = [
    (0x4c6fd8, "Blue"),
    (0x0b84a5, "Lagoon"),
    (0x00897b, "Teal"),
    (0x2e8b57, "Green"),
    (0x7a9a01, "Lime"),
    (0xc79a00, "Honey"),
    (0xd9730d, "Orange"),
    (0xc8452e, "Red"),
    (0xc2407e, "Pink"),
    (0x9a4fc4, "Purple"),
    (0x6750a4, "Violet"),
    (0x6b7280, "Slate"),
];

impl SettingsState {
    pub fn at(page: Page) -> Self {
        Self { page, ..Default::default() }
    }
}

#[derive(Default)]
pub struct SettingsState {
    pub page: Page,
    /// Widget that is being dragged in the layout editor, with the pointer offset in the chip.
    drag: Option<(Widget, f32, f32)>,
    /// City search.
    pub query: String,
    pub hits: Vec<City>,
    /// Height of the wallpaper page, as it was drawn last.
    wallpaper_height: f32,
    desktop_height: f32,
    /// The same for pages whose rows come and go.
    heights: std::collections::HashMap<Page, f32>,
    /// The reset button was pressed once.
    confirm_reset: bool,
    /// Name for a new profile.
    profile: String,
    /// The profile whose rule is shown.
    open_profile: Option<usize>,
    /// The rule that is being made.
    draft: Draft,
    /// Whether Monet starts with Windows. Looked at once. The inner one is empty when it is not installed.
    startup: Option<Option<bool>>,
    /// Whether folders open with this Monet. Looked at once.
    folders: Option<bool>,
}

#[derive(Default)]
struct Draft {
    when: usize,
    then: usize,
    hour: f32,
    minute: f32,
    percent: f32,
    volume: f32,
    displays: f32,
    what: String,
    text: String,
}

pub const ROW: f32 = 72.0;

pub struct Rows {
    area: Rect,
    count: usize,
    index: usize,
}

/// A row of a settings group: container, icon and texts. Returns the free area on the right.
pub fn row(ui: &mut Ui, rows: &mut Rows, height: f32) -> Rect {
    let r = rows.area.cut_top(height);
    rows.area.cut_top(2.0);
    // Android Settings puts bright groups on a slightly darker page. In dark themes that would be
    // the lightest surface on the screen, so a container role is used there.
    let fill = if ui.s.dark { ui.s.surface_container_high } else { ui.s.surface_bright };
    ui.fill(r, Ui::group_shape(rows.index, rows.count), fill);
    rows.index += 1;
    r
}

pub fn group(area: &mut Rect, count: usize, height: f32) -> Rows {
    let area = area.cut_top(height + count as f32 * 2.0);
    Rows { area, count, index: 0 }
}

pub fn heading(ui: &mut Ui, area: &mut Rect, label: &str) {
    let r = area.cut_top(48.0);
    ui.text(rect(r.x + 4.0, r.y + 14.0, r.w, 28.0), label, text::TITLE_SMALL, ui.s.primary, Align::Start);
}

/// One of a few, side by side.
pub fn pick<T: Copy + PartialEq>(ui: &mut Ui, area: &mut Rect, name: &str, all: &[(T, &str)], value: &mut T) {
    let labels: Vec<&str> = all.iter().map(|a| a.1).collect();
    let chosen = all.iter().position(|a| a.0 == *value).unwrap_or(0);
    if let Some(i) = ui.choice(id(name), area.cut_top(48.0), &labels, chosen) {
        *value = all[i].0;
    }
    area.cut_top(12.0);
}

pub fn switch_row(ui: &mut Ui, rows: &mut Rows, icon: Icon, title: &str, sub: &str, on: &mut bool) -> bool {
    let (index, count) = (rows.index, rows.count);
    let r = row(ui, rows, ROW);
    let resp = ui.interact(id(("switch", title)), r, Sense::CLICK, Info::toggle(Role::Switch, title, *on));
    ui.state_layer(&resp, r, Ui::group_shape(index, count), ui.s.on_surface);
    let mut inner = r;
    let control = inner.cut_right(84.0);
    ui.row_content(inner, Some(icon), title, Some(sub).filter(|s| !s.is_empty()), ui.s.on_surface, ui.s.on_surface_variant);
    if resp.clicked {
        *on = !*on;
    }
    ui.switch_visual(&resp, control.centered(52.0, 32.0), *on);
    resp.clicked
}

/// A slider that reports the value in its own unit.
#[allow(clippy::too_many_arguments)]
pub fn slider_row(
    ui: &mut Ui,
    rows: &mut Rows,
    icon: Icon,
    title: &str,
    value: &mut f32,
    range: (f32, f32),
    step: f32,
    show: impl Fn(f32) -> String,
) -> bool {
    let r = row(ui, rows, 84.0);
    let mut inner = r.inset_xy(16.0, 0.0);
    ui.icon(inner.cut_left(24.0), icon, 24.0, 1.0, ui.s.on_surface_variant);
    inner.cut_left(16.0);
    let top = rect(inner.x, inner.y + 12.0, inner.w, 24.0);
    ui.text(top, title, text::BODY_LARGE, ui.s.on_surface, Align::Start);
    ui.text(top, &show(*value), text::LABEL_LARGE, ui.s.primary, Align::End);
    let track = rect(inner.x, inner.y + 48.0, inner.w, 16.0);
    let t = (*value - range.0) / (range.1 - range.0);
    if let Some(t) = ui.slider(id(("slider", title)), track, t, title, None) {
        let new = ((range.0 + t * (range.1 - range.0)) / step).round() * step;
        if new != *value {
            *value = new;
            return true;
        }
    }
    false
}

pub fn draw(ui: &mut Ui, cx: &mut Cx, st: &mut SettingsState) {
    let s = ui.s;
    let page_color = if s.dark { s.surface_container_low } else { s.surface_container };
    ui.fill(ui.bounds, 0.0, page_color);
    let mut area = ui.bounds;

    // Window buttons and title bar
    let bar = rect(area.x, area.y, area.w, 48.0);
    ui.caption(bar);
    let mut x = bar.right() - 8.0;
    for (icon, label, what) in [(Icon::CLOSE, "Close", 0), (Icon::CROP_SQUARE, "Maximise", 1), (Icon::REMOVE, "Minimise", 2)] {
        x -= 40.0;
        let at = rect(x, bar.y + 6.0, 36.0, 36.0);
        if ui.icon_button(id(("window", what)), at, icon, label, Emphasis::Plain, None).clicked {
            cx.act(Action::SettingsWindow(what));
        }
    }

    // Navigation
    let wide = area.w >= 860.0;
    let mut rail = area.cut_left(if wide { 264.0 } else { 88.0 });
    let title = rail.cut_top(96.0);
    if wide {
        ui.text(rect(title.x + 28.0, title.y + 36.0, title.w, 40.0), "Settings", text::HEADLINE_MEDIUM, s.on_surface, Align::Start);
    }
    let rail = rail.inset_xy(12.0, 0.0);
    // Closer together in a low window, so that the last one can be reached.
    let pitch = ((rail.h - 12.0) / PAGES.len() as f32).clamp(32.0, 60.0);
    for (i, (page, icon, label)) in PAGES.into_iter().enumerate() {
        let r = rect(rail.x, rail.y + i as f32 * pitch, rail.w, pitch - 4.0);
        let resp = ui.interact(id(("page", page)), r, Sense::CLICK, Info::toggle(Role::Tab, label, st.page == page));
        let on = ui.spring(resp.id, 0, f32::from(u8::from(st.page == page)), motion::FAST_SPATIAL);
        let tint = on.clamp(0.0, 1.0);
        // The indicator grows out of the centre, as on a navigation rail.
        let shown = rect(r.x + r.w * 0.08 * (1.0 - on), r.y, r.w * (0.84 + 0.16 * on), r.h);
        ui.fill(shown, shape::FULL, s.secondary_container.alpha(tint));
        ui.state_layer(&resp, r, shape::FULL, s.on_surface);
        let color = s.on_surface_variant.lerp(s.on_secondary_container, tint);
        let mut inner = r.inset_xy(20.0, 0.0);
        ui.icon(inner.cut_left(24.0), icon, 24.0, tint, color);
        if wide {
            inner.cut_left(14.0);
            ui.text(inner, label, text::LABEL_LARGE, color, Align::Start);
        }
        if resp.clicked && st.page != page {
            st.page = page;
            ui.snap(id("page-in"), 0, 0.0);
        }
    }

    // Page
    let mut view = area;
    view.cut_top(48.0);
    let enter = ui.spring(id("page-in"), 0, 1.0, motion::DEFAULT_SPATIAL);
    let column = view.inset_xy(((view.w - 720.0) / 2.0).max(24.0), 0.0);
    let name = PAGES.iter().find(|p| p.0 == st.page).map_or("", |p| p.2);
    let before = cx.config.clone();
    let height = page_height(st, cx);
    ui.scroll(id(("page-scroll", st.page)), view, height, |ui, c| {
        let mut c = rect(column.x, c.y + (1.0 - enter) * 24.0, column.w, c.h);
        let top = c.y;
        ui.with_alpha(enter, |ui| {
            let mut end = None;
            let head = c.cut_top(64.0);
            ui.text(head, name, text::HEADLINE_LARGE, ui.s.on_surface, Align::Start);
            match st.page {
                Page::Appearance => appearance(ui, cx, c),
                Page::Wallpaper => {
                    let height = page::draw(ui, cx, c);
                    if height != std::mem::replace(&mut st.wallpaper_height, height) {
                        ui.redraw();
                    }
                }
                Page::Desktop => {
                    let height = desk::draw(ui, cx, c);
                    if height != std::mem::replace(&mut st.desktop_height, height) {
                        ui.redraw();
                    }
                }
                Page::Taskbar => end = Some(taskbar(ui, cx, c)),
                Page::Layout => layout(ui, cx, st, c),
                Page::Profiles => profiles(ui, cx, st, c),
                Page::Automation => automations(ui, cx, st, c),
                Page::Start => end = Some(start(ui, cx, c)),
                Page::Keys => end = Some(keys(ui, cx, c)),
                Page::Clipboard => end = Some(clipboard(ui, cx, c)),
                Page::Files => end = Some(files(ui, cx, c)),
                Page::Notifications => notifications(ui, cx, c),
                Page::Weather => places::weather(ui, cx, st, c),
                Page::Prayer => places::prayers(ui, cx, st, c),
                Page::System => system(ui, cx, st, c),
            }
            if let Some(end) = end
                && st.heights.insert(st.page, end - top + 32.0).is_none_or(|h| (h - end + top - 32.0).abs() > 0.5)
            {
                ui.redraw();
            }
        });
    });
    if cx.config != before {
        cx.act(Action::ConfigChanged);
    }
}

fn page_height(st: &SettingsState, cx: &Cx) -> f32 {
    64.0 + match st.page {
        Page::Automation => 80.0 + cx.config.automation.len() as f32 * (ROW + 2.0) + 48.0 * 3.0 + 4.0 * 52.0 + 2.0 * 90.0 + ROW + 80.0,
        Page::Appearance => 1230.0 + 12.0 + ROW + 2.0 + if cx.config.appearance.wallpaper_color { 0.0 } else { 80.0 },
        Page::Wallpaper => st.wallpaper_height,
        Page::Desktop => st.desktop_height,
        // Until it was drawn once.
        Page::Taskbar | Page::Start | Page::Keys | Page::Clipboard | Page::Files => {
            return st.heights.get(&st.page).copied().unwrap_or(4000.0);
        }
        Page::Profiles => {
            let rule = |i: usize| if st.open_profile == Some(i) { 48.0 + 4.0 * ROW + 2.0 * 86.0 + 48.0 } else { 0.0 };
            240.0 + (0..cx.profiles.all.len()).map(|i| ROW + 2.0 + rule(i)).sum::<f32>()
        }
        Page::Layout => {
            let placed: usize = cx.config.taskbar.zones().iter().map(|z| z.len()).sum();
            200.0 + ROW + 2.0 + NOTE + zones_height(cx) + 60.0 * (ALL_WIDGETS.len() - placed).div_ceil(3).max(1) as f32
        }
        Page::Notifications => 700.0,
        Page::Weather => places::weather_height(st),
        Page::Prayer => places::prayer_height(st),
        Page::System => 720.0 + 12.0 + ROW + 2.0 + if matches!(st.startup, Some(Some(_))) { 12.0 + ROW + 2.0 } else { 0.0 },
    }
}

// ---- Material You --------------------------------------------------------------------------

fn appearance(ui: &mut Ui, cx: &mut Cx, mut c: Rect) {
    preview(ui, c.cut_top(148.0));

    heading(ui, &mut c, "Theme");
    let modes = [(Mode::Auto, "System"), (Mode::Light, "Light"), (Mode::Dark, "Dark")];
    let chosen = modes.iter().position(|m| m.0 == cx.config.appearance.mode).unwrap_or(0);
    if let Some(i) = ui.choice(id("mode"), c.cut_top(48.0), &modes.map(|m| m.1), chosen) {
        cx.config.appearance.mode = modes[i].0;
    }
    c.cut_top(12.0);
    let mut rows = group(&mut c, 1, ROW);
    switch_row(
        ui,
        &mut rows,
        Icon::CONTRAST,
        "Pure black",
        "True black background in dark themes, for OLED screens",
        &mut cx.config.appearance.oled_black,
    );

    heading(ui, &mut c, "Colour");
    let mut rows = group(&mut c, 1, ROW);
    switch_row(
        ui,
        &mut rows,
        Icon::WALLPAPER,
        "Wallpaper colours",
        "Use the main colour of your wallpaper when it is a picture",
        &mut cx.config.appearance.wallpaper_color,
    );
    c.cut_top(12.0);
    let swatches = c.cut_top(64.0);
    let size = (swatches.w / ACCENTS.len() as f32).min(60.0);
    let seed = cx.config.appearance.seed();
    for (i, (accent, name)) in ACCENTS.into_iter().enumerate() {
        let cell = rect(swatches.x + i as f32 * (swatches.w - size) / (ACCENTS.len() - 1) as f32, swatches.y, size, 64.0);
        if swatch(ui, "accent", cell, accent, name, accent == seed) {
            cx.config.appearance.accent = format!("#{accent:06x}");
            cx.config.appearance.wallpaper_color = false;
        }
    }
    c.cut_top(12.0);
    let spec = |variant| SchemeSpec { seed, variant, dark: ui.s.dark, contrast: 0.0, oled: false };
    let card = (c.w - 4.0 * 8.0) / 5.0;
    let grid = c.cut_top(2.0 * 84.0);
    for (i, (variant, name)) in Variant::ALL.into_iter().enumerate() {
        let at = rect(grid.x + (i % 5) as f32 * (card + 8.0), grid.y + (i / 5) as f32 * 84.0, card, 76.0);
        let on = cx.config.appearance.variant == variant;
        if variant_card(ui, at, &spec(variant), name, on) {
            cx.config.appearance.variant = variant;
        }
    }
    let mut rows = group(&mut c, 1, 84.0);
    slider_row(ui, &mut rows, Icon::CONTRAST, "Contrast", &mut cx.config.appearance.contrast, (-1.0, 1.0), 0.1, |v| {
        if v.abs() < 0.05 { "Standard".into() } else { format!("{:+.0}%", v * 100.0) }
    });

    heading(ui, &mut c, "Icons");
    let styles = [(IconStyle::Original, "Original"), (IconStyle::Themed, "Themed")];
    let chosen = styles.iter().position(|m| m.0 == cx.config.appearance.icons).unwrap_or(0);
    if let Some(i) = ui.choice(id("icons"), c.cut_top(48.0), &styles.map(|m| m.1), chosen) {
        cx.config.appearance.icons = styles[i].0;
    }
    c.cut_top(12.0);
    let mut rows = group(&mut c, 1, ROW);
    let mut r = row(ui, &mut rows, ROW);
    let folder = cx.config.appearance.icon_pack.clone();
    let has = !folder.as_os_str().is_empty();
    let mut end = r.cut_right(if has { 200.0 } else { 120.0 });
    end.cut_right(16.0);
    if ui.button(id("pack-pick"), end.cut_right(88.0).centered(88.0, 40.0), "Choose", None, Emphasis::Tonal).clicked {
        cx.act(Action::PickIcons);
    }
    if has && ui.button(id("pack-off"), end.cut_right(80.0).centered(72.0, 40.0), "Off", None, Emphasis::Plain).clicked {
        cx.config.appearance.icon_pack = Default::default();
    }
    let sub = if has { folder.to_string_lossy().into_owned() } else { "A folder with pictures that are named like the programs".into() };
    ui.row_content(r, Some(Icon::IMAGE), "Icon pack", Some(&sub), ui.s.on_surface, ui.s.on_surface_variant);

    heading(ui, &mut c, "Motion");
    let mut rows = group(&mut c, 2, ROW + 84.0);
    switch_row(
        ui,
        &mut rows,
        Icon::ANIMATION,
        "Reduce motion",
        "Change things at once instead of moving them",
        &mut cx.config.appearance.reduced_motion,
    );
    slider_row(ui, &mut rows, Icon::SPEED, "Animation speed", &mut cx.config.appearance.animation_speed, (0.5, 2.0), 0.25, |v| {
        format!("{v:.2}×")
    });
}

/// A small taskbar and buttons in the current colours.
fn preview(ui: &mut Ui, r: Rect) {
    let s = ui.s;
    ui.fill(r, shape::XL, s.primary_container);
    ui.with_shape(r, shape::XL, |ui| {
        ui.circle(point(r.right() - 70.0, r.y + 30.0), 84.0, s.primary.alpha(0.18));
        ui.circle(point(r.x + 90.0, r.bottom()), 70.0, s.tertiary.alpha(0.22));
        let bar = rect(r.x + 28.0, r.bottom() - 60.0, r.w - 56.0, 40.0);
        ui.fill(bar, 20.0, s.surface_container);
        ui.fill(rect(bar.x + 6.0, bar.y + 6.0, 28.0, 28.0), 10.0, s.primary);
        for i in 0..4 {
            let color = [s.secondary_container, s.tertiary_container, s.surface_container_highest, s.secondary_container][i];
            ui.fill(rect(bar.x + 46.0 + i as f32 * 34.0, bar.y + 6.0, 28.0, 28.0), 14.0, color);
        }
        let media = bar.centered(150.0, 28.0);
        ui.fill(media, 14.0, s.secondary_container);
        ui.circle(point(media.x + 14.0, media.center().y), 10.0, s.primary);
        ui.fill(rect(media.x + 32.0, media.y + 8.0, 70.0, 4.0), 2.0, s.on_secondary_container);
        ui.fill(rect(media.x + 32.0, media.y + 16.0, 44.0, 4.0), 2.0, s.on_secondary_container.alpha(0.6));
        ui.fill(rect(bar.right() - 76.0, bar.y + 12.0, 60.0, 16.0), 8.0, s.on_surface_variant.alpha(0.5));
    });
    ui.text(rect(r.x + 28.0, r.y + 20.0, r.w, 32.0), "Made from one colour", text::HEADLINE_SMALL, s.on_primary_container, Align::Start);
}

/// `group` keeps several rows of colours on one page apart.
pub fn swatch(ui: &mut Ui, group: &str, cell: Rect, color: u32, name: &str, on: bool) -> bool {
    let resp = ui.interact(id(("swatch", group, color)), cell, Sense::CLICK, Info::toggle(Role::RadioButton, name, on));
    let t = ui.spring(resp.id, 0, f32::from(u8::from(on)), motion::FAST_SPATIAL);
    let hover = ui.spring(resp.id, 1, if resp.hovered { 1.0 } else { 0.0 }, motion::FAST_SPATIAL);
    let c = cell.center();
    let full = cell.w.min(44.0) / 2.0;
    if t > 0.01 {
        ui.fill(cell.centered(full * 2.0 + 8.0, full * 2.0 + 8.0), shape::L, ui.s.primary.alpha(t.min(1.0)));
        ui.fill(cell.centered(full * 2.0 + 4.0, full * 2.0 + 4.0), 14.0, ui.s.surface);
    }
    let size = full * 2.0 * (0.9 + 0.1 * hover.max(t));
    let round = size / 2.0 * (1.0 - 0.45 * t.clamp(0.0, 1.0));
    ui.fill(cell.centered(size, size), round, Color::rgb(color));
    if t > 0.5 {
        // The swatch shows a raw seed, which no theme colour is made to go with. White fits all twelve.
        ui.icon(rect(c.x - 10.0, c.y - 10.0, 20.0, 20.0), Icon::CHECK, 20.0, 1.0, Color::rgb(0xffffff));
    }
    if resp.focus_visible {
        ui.stroke(cell.centered(size + 12.0, size + 12.0), 18.0, 2.5, ui.s.secondary);
    }
    resp.clicked
}

fn variant_card(ui: &mut Ui, r: Rect, spec: &SchemeSpec, name: &str, on: bool) -> bool {
    let resp = ui.interact(id(("variant", name)), r, Sense::CLICK, Info::toggle(Role::RadioButton, name, on));
    let t = ui.spring(resp.id, 0, f32::from(u8::from(on)), motion::DEFAULT_EFFECTS);
    let base = if ui.s.dark { ui.s.surface_container_high } else { ui.s.surface_bright };
    let radius = ui.press_morph(&resp, if on { shape::XL } else { shape::L }, shape::M);
    ui.fill(r, radius, base.lerp(ui.s.secondary_container, t));
    ui.state_layer(&resp, r, radius, ui.s.on_surface);
    let colors = VARIANTS.with_borrow_mut(|cache| {
        // Building a scheme takes a fraction of a millisecond, but nine of them per frame add up.
        let hit = cache.iter().position(|(k, _)| k == spec);
        let at = hit.unwrap_or_else(|| {
            if cache.len() >= 36 {
                cache.clear();
            }
            let s = Scheme::new(*spec);
            cache.push((*spec, [s.primary, s.secondary, s.tertiary]));
            cache.len() - 1
        });
        cache[at].1
    });
    let c = r.center();
    for (i, color) in colors.into_iter().enumerate() {
        ui.circle(point(c.x + (i as f32 - 1.0) * 22.0, r.y + 26.0), 9.0, color);
    }
    ui.text(rect(r.x + 4.0, r.y + 46.0, r.w - 8.0, 20.0), name, text::LABEL_MEDIUM, ui.s.on_surface, Align::Center);
    resp.clicked
}

thread_local! {
    static VARIANTS: std::cell::RefCell<Vec<(SchemeSpec, [Color; 3])>> = const { std::cell::RefCell::new(Vec::new()) };
}

// ---- taskbar -------------------------------------------------------------------------------

fn taskbar(ui: &mut Ui, cx: &mut Cx, mut c: Rect) -> f32 {
    heading(ui, &mut c, "Windows");
    let mut rows = group(&mut c, 1, ROW);
    switch_row(
        ui,
        &mut rows,
        Icon::DESKTOP_WINDOWS,
        "Replace the Windows taskbar",
        "Hides it while Monet runs and shows its tray icons in Monet",
        &mut cx.config.taskbar.replace_windows_taskbar,
    );
    let note = c.cut_top(44.0);
    ui.text(
        note.inset_xy(4.0, 0.0),
        "Ctrl + Alt + Shift + R brings the Windows taskbar back at any time.",
        text::BODY_MEDIUM,
        ui.s.on_surface_variant,
        Align::Start,
    );

    heading(ui, &mut c, "Look");
    let mut rows = group(&mut c, 3, 84.0 + 2.0 * ROW);
    slider_row(ui, &mut rows, Icon::BOTTOM_NAVIGATION, "Height", &mut cx.config.taskbar.height, (44.0, 80.0), 2.0, |v| {
        format!("{v:.0} dp")
    });
    switch_row(ui, &mut rows, Icon::DOCK_TO_BOTTOM, "Floating", "Rounded bar with a margin around it", &mut cx.config.taskbar.floating);
    switch_row(ui, &mut rows, Icon::MONITOR, "Show on all displays", "One taskbar per display", &mut cx.config.taskbar.all_monitors);

    heading(ui, &mut c, "Hide by itself");
    let a = &mut cx.config.taskbar.auto_hide;
    let modes = [(Hide::Never, "Never"), (Hide::Always, "Always"), (Hide::Covered, "Under windows")];
    pick(ui, &mut c, "hide-when", &modes, &mut a.when);
    if a.when != Hide::Never {
        let mut rows = group(&mut c, 5, 3.0 * 84.0 + 2.0 * ROW);
        let (mut show, mut hide) = (a.show_after as f32, a.hide_after as f32);
        let time = |v: f32| if v < 1.0 { "At once".into() } else { format!("{:.2} s", v / 1000.0) };
        slider_row(ui, &mut rows, Icon::KEYBOARD_ARROW_UP, "Comes when the mouse is at the edge for", &mut show, (0.0, 1000.0), 50.0, time);
        slider_row(ui, &mut rows, Icon::TIMER, "Goes after", &mut hide, (0.0, 3000.0), 100.0, time);
        (a.show_after, a.hide_after) = (show as u32, hide as u32);
        slider_row(ui, &mut rows, Icon::DOCK_TO_BOTTOM, "Height of the edge", &mut a.edge, (1.0, 16.0), 1.0, |v| format!("{v:.0} dp"));
        switch_row(
            ui,
            &mut rows,
            Icon::REMOVE,
            "Line at the edge",
            "Shows where the taskbar is. Needs an edge of 2 dp or more",
            &mut a.line,
        );
        let help = "When a program asks for attention";
        switch_row(ui, &mut rows, Icon::NOTIFICATIONS, "Come for programs", help, &mut a.attention);
        c.cut_top(12.0);
        let paces = [(Pace::AtOnce, "No slide"), (Pace::Slow, "Slow"), (Pace::Normal, "Normal"), (Pace::Fast, "Fast")];
        pick(ui, &mut c, "hide-pace", &paces, &mut a.pace);
    }

    heading(ui, &mut c, "Clock");
    let mut rows = group(&mut c, 3, 3.0 * ROW);
    switch_row(ui, &mut rows, Icon::SCHEDULE, "24-hour time", "", &mut cx.config.clock.hours_24);
    switch_row(ui, &mut rows, Icon::TIMER, "Seconds", "The taskbar then wakes up every second", &mut cx.config.clock.seconds);
    switch_row(ui, &mut rows, Icon::CALENDAR_TODAY, "Date", "Second line under the time", &mut cx.config.clock.date);

    heading(ui, &mut c, "Claude and Codex usage");
    let mut rows = group(&mut c, 1, 84.0);
    let mut warn = cx.config.usage.warn_at as f32;
    slider_row(ui, &mut rows, Icon::SPEED, "Tell me when a limit is used up to", &mut warn, (0.0, 100.0), 5.0, |v| {
        if v < 1.0 { "Never".into() } else { format!("{v:.0}%") }
    });
    cx.config.usage.warn_at = warn as u32;

    heading(ui, &mut c, "Now Playing");
    let mut rows = group(&mut c, 6, 5.0 * ROW + 84.0);
    let l = &mut cx.config.lyrics;
    let about = "Asks lrclib.net, an open library, with the title, artist and length of each song";
    switch_row(ui, &mut rows, Icon::LYRICS, "Lyrics from the internet", about, &mut l.online);
    let about = "Asks musicbrainz.org and coverartarchive.org with title and artist, when the cover is small";
    switch_row(ui, &mut rows, Icon::IMAGE, "Better covers from the internet", about, &mut l.covers);
    let words = "Fills word by word where the library knows the times";
    switch_row(ui, &mut rows, Icon::ANIMATION, "Animated words", words, &mut l.looks.words);
    switch_row(ui, &mut rows, Icon::TUNE, "Lyrics in the middle", "Instead of at the left", &mut l.looks.centered);
    let mut size = f32::from(l.looks.size);
    let names = ["Small", "Medium", "Large", "Very large"];
    slider_row(ui, &mut rows, Icon::TEXT_FIELDS, "Size of the lyrics", &mut size, (0.0, 3.0), 1.0, |v| names[(v as usize).min(3)].into());
    l.looks.size = size as u8;
    let mut r = row(ui, &mut rows, ROW);
    let folder = cx.config.lyrics.folder.clone();
    let has = !folder.as_os_str().is_empty();
    let mut end = r.cut_right(if has { 200.0 } else { 120.0 });
    end.cut_right(16.0);
    if ui.button(id("lyrics-pick"), end.cut_right(88.0).centered(88.0, 40.0), "Choose", None, Emphasis::Tonal).clicked {
        cx.act(Action::PickLyrics);
    }
    if has && ui.button(id("lyrics-off"), end.cut_right(80.0).centered(72.0, 40.0), "Off", None, Emphasis::Plain).clicked {
        cx.config.lyrics.folder = Default::default();
    }
    let sub = if has {
        folder.to_string_lossy().into_owned()
    } else {
        "A folder with .lrc files, named like the song and its artist. They come first".into()
    };
    ui.row_content(r, Some(Icon::TEXT_FIELDS), "Lyrics", Some(&sub), ui.s.on_surface, ui.s.on_surface_variant);

    heading(ui, &mut c, "Text widget");
    let mut rows = group(&mut c, 5, 5.0 * ROW);
    let t = &mut cx.config.text;
    text_row(ui, &mut rows, Icon::TEXT_FIELDS, "Text", "Nothing", &mut t.content);
    text_row(ui, &mut rows, Icon::LAUNCH, "Opens on click", "A program, folder or address", &mut t.open);
    text_row(ui, &mut rows, Icon::INFO, "Tooltip", "Same as the text", &mut t.tooltip);
    switch_row(ui, &mut rows, Icon::EDIT, "Bold", "", &mut t.bold);
    switch_row(ui, &mut rows, Icon::PALETTE, "Accent colour", "", &mut t.accent);
    let note = c.cut_top(52.0).inset_xy(4.0, 0.0);
    let help = format!("Live values: {NAMES}. Add the widget under Widgets and layout.");
    ui.paragraph(rect(note.x, note.y + 8.0, note.w, 40.0), &help, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start, 2);
    c.y
}

fn keys(ui: &mut Ui, cx: &mut Cx, mut c: Rect) -> f32 {
    heading(ui, &mut c, "In place of Windows");
    let k = &mut cx.config.shortcuts;
    let rows = [
        (Icon::CONTENT_PASTE, "Windows + V", "Clipboard history, and nothing else", &mut k.clipboard),
        (Icon::MOOD, "Windows + .", "Emoji, emoticons and symbols", &mut k.emoji),
        (Icon::TERMINAL, "Windows + R", "Run box that knows your programs and folders", &mut k.run),
        (Icon::MONITORING, "Ctrl + Shift + Esc", "Monet Task Manager", &mut k.tasks),
        (Icon::SCREENSHOT_REGION, "Windows + Shift + S", "Monet Snip", &mut k.snip),
    ];
    let mut area = group(&mut c, rows.len(), rows.len() as f32 * ROW);
    for (icon, title, sub, on) in rows {
        switch_row(ui, &mut area, icon, title, sub, on);
    }
    let note = c.cut_top(40.0).inset_xy(4.0, 0.0);
    let words = "Over programs with administrator rights Windows keeps its own.";
    ui.text(note, words, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start);

    heading(ui, &mut c, "Emoji and symbols");
    let e = &mut cx.config.emoji;
    pick(ui, &mut c, "emoji-place", &[(false, "Over the taskbar"), (true, "At the mouse")], &mut e.at_mouse);
    let tones = [(0, "✋"), (1, "✋🏻"), (2, "✋🏼"), (3, "✋🏽"), (4, "✋🏾"), (5, "✋🏿")];
    pick(ui, &mut c, "emoji-tone", &tones, &mut e.tone);
    let mut rows = group(&mut c, 3, 84.0 + 2.0 * ROW);
    slider_row(ui, &mut rows, Icon::OPEN_IN_FULL, "Size", &mut e.size, (36.0, 64.0), 2.0, |v| format!("{v:.0} dp"));
    let help = "Collects them, and puts them in with one press";
    switch_row(ui, &mut rows, Icon::ADD_CIRCLE, "Choose several", help, &mut e.collect);
    let had = e.recent;
    switch_row(ui, &mut rows, Icon::HISTORY, "Recently used", "A list in a file on this computer", &mut e.recent);
    if had && !e.recent {
        crate::emoji::forget();
    }

    heading(ui, &mut c, "Run box");
    let r = &mut cx.config.run;
    pick(ui, &mut c, "run-place", &[(false, "Over the taskbar"), (true, "At the mouse")], &mut r.at_mouse);
    let mut rows = group(&mut c, 2, 2.0 * ROW);
    let had = r.remember;
    switch_row(ui, &mut rows, Icon::HISTORY, "Remember commands", "The last 50, in a file on this computer", &mut r.remember);
    if had && !r.remember {
        crate::run_box::forget();
    }
    let help = "So that you can read what ping or ipconfig say";
    switch_row(ui, &mut rows, Icon::TERMINAL, "Keep consoles open", help, &mut r.keep_open);

    heading(ui, &mut c, "App switcher");
    let mut rows = group(&mut c, 2, ROW + 84.0);
    let help = "Live pictures of all windows. Not over programs with administrator rights";
    switch_row(ui, &mut rows, Icon::SELECT_WINDOW, "Open with Alt + Tab", help, &mut cx.config.switcher.alt_tab);
    slider_row(ui, &mut rows, Icon::OPEN_IN_FULL, "Size of the pictures", &mut cx.config.switcher.size, (80.0, 300.0), 10.0, |v| {
        format!("{v:.0} dp")
    });
    c.y
}

fn clipboard(ui: &mut Ui, cx: &mut Cx, mut c: Rect) -> f32 {
    let shown = cx.config.keeps_clipboard();
    let clip = &mut cx.config.clipboard;
    let about = if shown {
        "The history is kept in memory only. It is gone when Monet quits, and nothing leaves this computer."
    } else {
        "The history is off. Turn on Windows + V under Keys and menus, or add the clipboard widget under Widgets and layout."
    };
    ui.paragraph(c.cut_top(52.0).inset_xy(4.0, 6.0), about, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start, 2);
    heading(ui, &mut c, "What is recorded");
    let mut rows = group(&mut c, 3, 3.0 * ROW);
    switch_row(ui, &mut rows, Icon::VISIBILITY_OFF, "Private mode", "Records nothing until you turn it off", &mut clip.private);
    let help = "Card numbers, keys and tokens. Not passwords: nobody can tell them";
    switch_row(ui, &mut rows, Icon::VPN_KEY, "Leave out secrets", help, &mut clip.skip_secrets);
    text_row(ui, &mut rows, Icon::SHIELD, "Never from", "Programs, separated by commas", &mut clip.excluded);

    heading(ui, &mut c, "How much");
    let mut rows = group(&mut c, 2, 2.0 * 84.0);
    let (mut size, mut hours) = (clip.size as f32, clip.keep_hours as f32);
    slider_row(ui, &mut rows, Icon::HISTORY, "Entries", &mut size, (10.0, 200.0), 10.0, |v| format!("{v:.0}"));
    slider_row(ui, &mut rows, Icon::SCHEDULE, "Keep for", &mut hours, (0.0, 168.0), 6.0, |v| {
        if v < 1.0 { "until Monet quits".into() } else { format!("{v:.0} hours") }
    });
    (clip.size, clip.keep_hours) = (size as u32, hours as u32);

    heading(ui, &mut c, "The panel");
    pick(ui, &mut c, "clip-click", &[(true, "A click pastes"), (false, "A click copies")], &mut clip.paste);
    pick(ui, &mut c, "clip-place", &[(false, "Over the taskbar"), (true, "At the mouse")], &mut clip.at_mouse);
    let mut rows = group(&mut c, 6, 3.0 * ROW + 3.0 * 84.0);
    switch_row(ui, &mut rows, Icon::DENSITY_SMALL, "Compact", "One line for each entry", &mut clip.compact);
    switch_row(ui, &mut rows, Icon::INFO, "Program and time", "Under each entry", &mut clip.details);
    switch_row(ui, &mut rows, Icon::PUSH_PIN, "Pinned ones first", "Otherwise they stay in the order of time", &mut clip.pinned_first);
    let (mut lines, mut shown) = (clip.lines as f32, clip.rows as f32);
    slider_row(ui, &mut rows, Icon::DESCRIPTION, "Lines of text", &mut lines, (1.0, 5.0), 1.0, |v| format!("{v:.0}"));
    slider_row(ui, &mut rows, Icon::VIEW_AGENDA, "Entries before it scrolls", &mut shown, (3.0, 12.0), 1.0, |v| format!("{v:.0}"));
    slider_row(ui, &mut rows, Icon::OPEN_IN_FULL, "Width", &mut clip.width, (360.0, 720.0), 20.0, |v| format!("{v:.0} dp"));
    (clip.lines, clip.rows) = (lines as u32, shown as u32);
    c.y
}

fn files(ui: &mut Ui, cx: &mut Cx, mut c: Rect) -> f32 {
    let f = &mut cx.config.files;
    heading(ui, &mut c, "A new window shows");
    let all = [(FilesStart::Home, "Home"), (FilesStart::Last, "The last tabs"), (FilesStart::Folder, "A folder")];
    pick(ui, &mut c, "files-start", &all, &mut f.start);
    if f.start == FilesStart::Folder {
        let mut rows = group(&mut c, 1, ROW);
        text_row(ui, &mut rows, Icon::FOLDER_OPEN, "Folder", "For example %USERPROFILE%\\Downloads", &mut f.folder);
    }

    heading(ui, &mut c, "Lines");
    const DENSE: [(f32, &str); 4] = [(28.0, "Dense"), (32.0, "Compact"), (36.0, "Normal"), (44.0, "Roomy")];
    let near = DENSE.map(|d| d.0).into_iter().min_by(|a, b| (a - f.row).abs().total_cmp(&(b - f.row).abs())).unwrap_or(36.0);
    let mut chosen = near;
    pick(ui, &mut c, "files-dense", &DENSE, &mut chosen);
    if chosen != near {
        f.row = chosen;
    }
    let mut rows = group(&mut c, 5, 84.0 + 4.0 * ROW);
    slider_row(ui, &mut rows, Icon::DENSITY_SMALL, "Height of a line", &mut f.row, (24.0, 56.0), 2.0, |v| format!("{v:.0} dp"));
    switch_row(ui, &mut rows, Icon::CHECK_BOX, "Checkboxes", "Select several without Ctrl", &mut f.checkboxes);
    switch_row(ui, &mut rows, Icon::VIEW_AGENDA, "Every other line shaded", "Under “Details”", &mut f.stripes);
    switch_row(ui, &mut rows, Icon::IMAGE, "Small pictures of files", "Also in the lists, not only under “Pictures”", &mut f.pictures);
    switch_row(ui, &mut rows, Icon::INFO, "Line at the bottom", "How many files, and how large they are", &mut f.status);

    heading(ui, &mut c, "Names and order");
    let mut rows = group(&mut c, 3, 3.0 * ROW);
    switch_row(ui, &mut rows, Icon::DESCRIPTION, "Endings of names", "Such as .txt. They show what a file really is", &mut f.endings);
    switch_row(ui, &mut rows, Icon::FOLDER, "Folders first", "Otherwise they lie between the files", &mut f.folders_first);
    switch_row(ui, &mut rows, Icon::MOUSE, "Open with one click", "Ctrl, Shift and the checkboxes select", &mut f.single_click);

    heading(ui, &mut c, "Columns under “Details”");
    let mut rows = group(&mut c, 3, 3.0 * ROW);
    switch_row(ui, &mut rows, Icon::SCHEDULE, "Changed", "", &mut f.date);
    switch_row(ui, &mut rows, Icon::DESCRIPTION, "Kind", "", &mut f.kind);
    switch_row(ui, &mut rows, Icon::STORAGE, "Size", "", &mut f.size);

    heading(ui, &mut c, "List at the side");
    let mut rows = group(&mut c, 7, 6.0 * ROW + 84.0);
    switch_row(ui, &mut rows, Icon::SIDE_NAVIGATION, "Show it", "Where the window is wide enough", &mut f.side);
    slider_row(ui, &mut rows, Icon::SWAP_HORIZ, "Width", &mut f.side_width, (160.0, 340.0), 4.0, |v| format!("{v:.0} dp"));
    switch_row(ui, &mut rows, Icon::HISTORY, "Recent files", "", &mut f.side_recent);
    switch_row(ui, &mut rows, Icon::FOLDER, "Your folders", "Desktop, Documents, Downloads and so on", &mut f.side_folders);
    switch_row(ui, &mut rows, Icon::HARD_DRIVE, "Drives", "", &mut f.side_drives);
    switch_row(ui, &mut rows, Icon::STAR, "Tags", "As soon as there is one", &mut f.side_tags);
    switch_row(ui, &mut rows, Icon::DELETE, "Recycle Bin", "", &mut f.side_bin);
    let about = "Open windows of Files change at once. The view, the preview and hidden files are chosen in Files itself.";
    ui.paragraph(c.cut_top(44.0).inset_xy(4.0, 6.0), about, text::BODY_SMALL, ui.s.on_surface_variant, Align::Start, 2);
    c.y
}

fn notifications(ui: &mut Ui, cx: &mut Cx, mut c: Rect) {
    let quiet = cx.notifications.as_ref().map(|n| n.state().quiet);
    let n = &mut cx.config.notifications;
    let about = match quiet {
        None => "Off. Add the notifications widget under Widgets and layout to see them in Monet.",
        Some(false) if n.banners => {
            "Do Not Disturb is off, so Windows shows its own banners. Turn it on in Windows, and Monet shows them instead."
        }
        Some(_) => "Windows has no way for other programs to replace its banners. Monet can show its own while Do Not Disturb is on.",
    };
    ui.paragraph(c.cut_top(56.0).inset_xy(4.0, 6.0), about, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start, 2);
    let label = "Do Not Disturb in Windows";
    let line = c.cut_top(48.0);
    let w = ui.button_width(label, true);
    if ui.button(id("notify-windows"), rect(line.x, line.y + 4.0, w, 40.0), label, Some(Icon::DO_NOT_DISTURB_ON), Emphasis::Tonal).clicked {
        cx.act(Action::Open("ms-settings:notifications".into()));
    }
    let n = &mut cx.config.notifications;
    heading(ui, &mut c, "Banners");
    let mut rows = group(&mut c, 3, 3.0 * ROW);
    let help = "Also those that Do Not Disturb was meant to keep away";
    switch_row(ui, &mut rows, Icon::NOTIFICATIONS, "Show banners while Do Not Disturb is on", help, &mut n.banners);
    switch_row(ui, &mut rows, Icon::VISIBILITY_OFF, "Hide what they say", "Only the name of the program", &mut n.hide_text);
    switch_row(ui, &mut rows, Icon::VOLUME_UP, "Sound", "The information sound of Windows", &mut n.sound);
    c.cut_top(12.0);
    let corners = [
        (Corner::TopLeft, "Top left"),
        (Corner::TopRight, "Top right"),
        (Corner::BottomLeft, "Bottom left"),
        (Corner::BottomRight, "Bottom right"),
    ];
    let chosen = corners.iter().position(|m| m.0 == n.corner).unwrap_or(3);
    if let Some(i) = ui.choice(id("notify-corner"), c.cut_top(48.0), &corners.map(|m| m.1), chosen) {
        n.corner = corners[i].0;
    }
    c.cut_top(12.0);
    let mut rows = group(&mut c, 1, 84.0);
    let mut seconds = n.seconds as f32;
    slider_row(ui, &mut rows, Icon::TIMER, "Show for", &mut seconds, (2.0, 30.0), 1.0, |v| format!("{v:.0} seconds"));
    n.seconds = seconds as u32;
    if !cx.config.notifications.muted.is_empty() {
        let names = cx.config.notifications.muted.iter().map(|m| cx.app(m).map_or(&m[..], |a| &a.name[..]));
        let muted = format!("No banners from: {}. Change it in the panel.", names.collect::<Vec<_>>().join(", "));
        ui.paragraph(c.cut_top(52.0).inset_xy(4.0, 6.0), &muted, text::BODY_MEDIUM, ui.s.on_surface_variant, Align::Start, 2);
    }
}

fn text_row(ui: &mut Ui, rows: &mut Rows, icon: Icon, title: &str, hint: &str, value: &mut String) {
    let mut inner = row(ui, rows, ROW).inset_xy(16.0, 0.0);
    ui.icon(inner.cut_left(24.0), icon, 24.0, 1.0, ui.s.on_surface_variant);
    inner.cut_left(16.0);
    let w = inner.w * 0.62;
    let field = inner.cut_right(w).centered(w, 44.0);
    ui.text(inner, title, text::BODY_LARGE, ui.s.on_surface, Align::Start);
    ui.fill(field, 22.0, ui.s.surface_container_highest);
    ui.edit(id(("text-row", title)), field.inset_xy(18.0, 0.0), value, hint, text::BODY_LARGE);
}

// ---- layout editor -------------------------------------------------------------------------

pub fn describe(w: Widget) -> (Icon, &'static str) {
    match w {
        Widget::Start => (Icon::GRID_VIEW, "Start"),
        Widget::Search => (Icon::SEARCH, "Search"),
        Widget::Apps => (Icon::APPS, "Apps"),
        Widget::NowPlaying => (Icon::MUSIC_NOTE, "Now playing"),
        Widget::Tray => (Icon::KEYBOARD_ARROW_UP, "Tray icons"),
        Widget::Weather => (Icon::PARTLY_CLOUDY_DAY, "Weather"),
        Widget::Prayer => (Icon::MOSQUE, "Prayer times"),
        Widget::Brightness => (Icon::BRIGHTNESS_MEDIUM, "Brightness"),
        Widget::QuickSettings => (Icon::DISCOVER_TUNE, "Quick settings"),
        Widget::Volume => (Icon::VOLUME_UP, "Volume"),
        Widget::System => (Icon::MONITORING, "CPU and memory"),
        Widget::Timer => (Icon::TIMER, "Timer and stopwatch"),
        Widget::Text => (Icon::TEXT_FIELDS, "Text"),
        Widget::Clipboard => (Icon::CONTENT_PASTE, "Clipboard"),
        Widget::Shelf => (Icon::FOLDER_OPEN, "File shelf"),
        Widget::Notifications => (Icon::NOTIFICATIONS, "Notifications"),
        Widget::Usage => (Icon::SPEED, "Claude and Codex usage"),
        Widget::Clock => (Icon::SCHEDULE, "Clock"),
        Widget::ShowDesktop => (Icon::DESKTOP_WINDOWS, "Show desktop"),
    }
}

const ALL_WIDGETS: [Widget; 19] = [
    Widget::Start,
    Widget::Search,
    Widget::Apps,
    Widget::NowPlaying,
    Widget::Tray,
    Widget::Weather,
    Widget::Prayer,
    Widget::Brightness,
    Widget::Volume,
    Widget::QuickSettings,
    Widget::System,
    Widget::Timer,
    Widget::Text,
    Widget::Clipboard,
    Widget::Shelf,
    Widget::Usage,
    Widget::Notifications,
    Widget::Clock,
    Widget::ShowDesktop,
];

const CHIP: f32 = 52.0;
const NOTE: f32 = 36.0;

/// The columns of the editor are as long as the longest needs to be, with a free slot at the end.
fn zones_height(cx: &Cx) -> f32 {
    let longest = cx.config.taskbar.zones().iter().map(|z| z.len()).max().unwrap_or(0);
    (48.0 + (longest + 1) as f32 * (CHIP + 4.0) + 4.0).max(360.0)
}

/// Removes the widget from every zone and puts it at `to`, when that is a place.
fn place(config: &mut Config, widget: Widget, to: Option<(usize, usize)>) {
    let needed = config.needs_weather();
    let mut zones = config.taskbar.zones_mut();
    for z in &mut zones {
        z.retain(|w| *w != widget);
    }
    // Consent goes with the widget: nobody expects requests for a forecast that is not shown, unless the desktop shows it.
    if widget == Widget::Weather && to.is_none() {
        config.weather.enabled &= needed;
    }
    if let Some((zone, index)) = to {
        let index = index.min(zones[zone].len());
        zones[zone].insert(index, widget);
    }
}

fn layout(ui: &mut Ui, cx: &mut Cx, st: &mut SettingsState, mut c: Rect) {
    let s = ui.s;
    let help = c.cut_top(40.0);
    ui.text(
        help,
        "Drag widgets between the three groups. The taskbar changes as you drop them.",
        text::BODY_MEDIUM,
        s.on_surface_variant,
        Align::Start,
    );
    let mut rows = group(&mut c, 1, ROW);
    let on = &mut cx.config.taskbar.fill;
    switch_row(ui, &mut rows, Icon::OPEN_IN_FULL, "Fill the taskbar", "Widgets grow until no room is left, and show more", on);
    let has_no_room = |w: &&Widget| cx.config.taskbar.shows(**w) && cx.left_out.values().any(|l| l.contains(w));
    let left_out: Vec<&str> = ALL_WIDGETS.iter().filter(has_no_room).map(|w| describe(*w).1).collect();
    let note = c.cut_top(NOTE);
    if !left_out.is_empty() {
        ui.text(note, &format!("No room on the taskbar for: {}", left_out.join(", ")), text::BODY_MEDIUM, s.error, Align::Start);
    }
    let zones = c.cut_top(zones_height(cx));
    let width = (zones.w - 24.0) / 3.0;
    let columns: [Rect; 3] = std::array::from_fn(|i| rect(zones.x + i as f32 * (width + 12.0), zones.y, width, zones.h));
    let pointer = ui.pointer();
    // Where a dragged widget would land.
    let target = st.drag.zip(pointer).and_then(|(_, p)| {
        let zone = columns.iter().position(|c| c.contains(p))?;
        Some((zone, (((p.y - columns[zone].y - 48.0) / (CHIP + 4.0)).max(0.0)) as usize))
    });
    let mut picked: Option<(Widget, Response)> = None;
    for (z, (column, label)) in columns.iter().zip(["Left", "Centre", "Right"]).enumerate() {
        let over = target.is_some_and(|t| t.0 == z);
        let t = ui.spring(id(("zone", z)), 0, f32::from(u8::from(over)), motion::DEFAULT_EFFECTS);
        let base = if s.dark { s.surface_container } else { s.surface_container_high };
        ui.fill(*column, shape::XL, base.lerp(s.primary_container, t * 0.6));
        ui.text(rect(column.x + 20.0, column.y + 6.0, column.w, 40.0), label, text::TITLE_SMALL, s.primary, Align::Start);
        let list = cx.config.taskbar.zones()[z].clone();
        let mut slot = 0;
        for w in list.iter().filter(|w| st.drag.is_none_or(|d| d.0 != **w)) {
            if target == Some((z, slot)) {
                slot += 1;
            }
            let r = rect(column.x + 8.0, column.y + 48.0 + slot as f32 * (CHIP + 4.0), column.w - 16.0, CHIP);
            if let Some(resp) = chip(ui, cx, *w, r, Some(z)) {
                picked = Some((*w, resp));
            }
            slot += 1;
        }
        if list.is_empty() && !over {
            ui.text(
                rect(column.x, column.y + 48.0, column.w, CHIP),
                "Drop widgets here",
                text::BODY_MEDIUM,
                s.on_surface_variant,
                Align::Center,
            );
        }
    }

    heading(ui, &mut c, "Available widgets");
    let unused: Vec<Widget> = ALL_WIDGETS.into_iter().filter(|w| !cx.config.taskbar.zones().iter().any(|z| z.contains(w))).collect();
    let shelf = c.cut_top((CHIP + 8.0) * unused.len().div_ceil(3).max(1) as f32);
    if unused.is_empty() {
        ui.text(shelf, "All widgets are on the taskbar.", text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
    }
    for (i, w) in unused.iter().filter(|w| st.drag.is_none_or(|d| d.0 != **w)).enumerate() {
        let r = rect(shelf.x + (i % 3) as f32 * (width + 12.0), shelf.y + (i / 3) as f32 * (CHIP + 8.0), width, CHIP);
        if let Some(resp) = chip(ui, cx, *w, r, None) {
            picked = Some((*w, resp));
        }
    }
    c.cut_top(16.0);
    let foot = c.cut_top(40.0);
    let label = "Restore default layout";
    let w = ui.button_width(label, true);
    if ui.button(id("layout-reset"), rect(foot.x, foot.y, w, 40.0), label, Some(Icon::UNDO), Emphasis::Tonal).clicked {
        let pinned = cx.config.taskbar.pinned.take();
        let fresh = crate::config::Taskbar::default();
        let t = &mut cx.config.taskbar;
        (t.left, t.center, t.right, t.pinned) = (fresh.left, fresh.center, fresh.right, pinned);
        cx.config.weather.enabled &= cx.config.needs_weather();
    }

    if let (Some((w, resp)), None) = (&picked, st.drag)
        && let Some(p) = resp.drag
    {
        st.drag = Some((*w, p.x - resp.rect.x, p.y - resp.rect.y));
    }
    if let Some((w, dx, dy)) = st.drag {
        // The dragged chip keeps its region, so that it goes on receiving the pointer.
        let at = pointer.map_or(zones.center(), |p| point(p.x - dx, p.y - dy));
        let r = rect(at.x, at.y, columns[0].w - 16.0, CHIP);
        ui.shadow(r, shape::L, 0.8);
        let resp = chip(ui, cx, w, r, None);
        if resp.is_none_or(|r| r.drag.is_none()) {
            if pointer.is_some() {
                place(&mut cx.config, w, target);
            }
            st.drag = None;
            ui.redraw();
        }
    }
}

/// A widget in the editor. Returns the response while it is pressed or was just let go.
fn chip(ui: &mut Ui, cx: &mut Cx, w: Widget, r: Rect, zone: Option<usize>) -> Option<Response> {
    let (icon, name) = describe(w);
    let s = ui.s;
    let key = id(("chip", w));
    let info = Info { role: Role::ListItem, label: name, toggled: None, value: None };
    let resp = ui.interact(key, r, Sense::DRAG, info);
    let held = resp.drag.is_some();
    // Chips slide to a new slot. The dragged one follows the pointer without delay.
    let (x, y) = if held {
        ui.snap(key, 1, r.x);
        ui.snap(key, 2, r.y);
        (r.x, r.y)
    } else {
        (ui.spring(key, 1, r.x, motion::FAST_SPATIAL), ui.spring(key, 2, r.y, motion::FAST_SPATIAL))
    };
    let r = rect(x, y, r.w, r.h);
    let t = ui.spring(key, 0, f32::from(u8::from(held)), motion::DEFAULT_EFFECTS);
    let base = if s.dark { s.surface_container_highest } else { s.surface_bright };
    ui.fill(r, shape::L, base.lerp(s.secondary_container, t));
    ui.state_layer(&resp, r, shape::L, s.on_surface);
    let mut inner = r.inset_xy(14.0, 0.0);
    ui.icon(inner.cut_left(22.0), icon, 22.0, 1.0, s.on_surface_variant);
    inner.cut_left(12.0);
    let end = inner.cut_right(28.0);
    if let Some(zone) = zone {
        let label = format!("Remove {name}");
        if ui.icon_button(id(("remove", w)), end.centered(32.0, 32.0), Icon::CLOSE, &label, Emphasis::Plain, None).clicked {
            place(&mut cx.config, w, None);
        }
        // Without a mouse: arrow keys move the focused widget.
        if resp.focus_visible {
            use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_LEFT, VK_RIGHT, VK_UP};
            let index = cx.config.taskbar.zones()[zone].iter().position(|x| *x == w).unwrap_or(0);
            let to = if ui.take_key(VK_LEFT) {
                Some((zone.saturating_sub(1), index))
            } else if ui.take_key(VK_RIGHT) {
                Some(((zone + 1).min(2), index))
            } else if ui.take_key(VK_UP) {
                Some((zone, index.saturating_sub(1)))
            } else if ui.take_key(VK_DOWN) {
                Some((zone, index + 1))
            } else {
                None
            };
            if to.is_some() {
                place(&mut cx.config, w, to);
            }
        }
    } else if !held
        && ui.icon_button(id(("add", w)), end.centered(32.0, 32.0), Icon::ADD, &format!("Add {name}"), Emphasis::Plain, None).clicked
    {
        place(&mut cx.config, w, Some((2, 0)));
    }
    ui.text(inner, name, text::LABEL_LARGE, s.on_surface, Align::Start);
    (held || resp.released).then_some(resp)
}

// ---- profiles ------------------------------------------------------------------------------

fn profiles(ui: &mut Ui, cx: &mut Cx, st: &mut SettingsState, mut c: Rect) {
    let s = ui.s;
    let help = "Theme, taskbar, wallpaper and widgets under a name. Tasks and what changes Windows itself stay as they are.";
    ui.paragraph(c.cut_top(44.0), help, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, 2);
    let mut line = c.cut_top(56.0).centered(c.w, 44.0);
    let free = cx.profiles.is_free(&st.profile);
    let w = ui.button_width("Save as it is now", true);
    let button = line.cut_right(w);
    line.cut_right(12.0);
    ui.fill(line, shape::S, s.surface_container_highest);
    ui.edit(id("profile-name"), line.inset_xy(14.0, 0.0), &mut st.profile, "Name of a new profile", text::BODY_LARGE);
    let mut add = false;
    ui.with_alpha(if free { 1.0 } else { 0.38 }, |ui| {
        add = ui.button(id("profile-add"), button.centered(w, 40.0), "Save as it is now", Some(Icon::ADD), Emphasis::Filled).clicked;
    });
    let before = cx.profiles.clone();
    if add && free {
        let name = std::mem::take(&mut st.profile);
        cx.profiles.add(&name, &cx.config);
    }
    c.cut_top(16.0);
    let (mut gone, mut chosen) = (None, None);
    for i in 0..cx.profiles.all.len() {
        let mut rows = group(&mut c, 1, ROW);
        let mut r = row(ui, &mut rows, ROW);
        let p = &cx.profiles.all[i];
        let (name, words, shown) = (p.name.clone(), p.rule.words(), cx.profiles.is_shown(i, &cx.config));
        let mut end = r.cut_right(268.0);
        end.cut_right(8.0);
        let mut small = |ui: &mut Ui, icon, label: &str, on| {
            let at = end.cut_right(44.0).centered(40.0, 40.0);
            ui.icon_button(id(("profile", label, i)), at, icon, &format!("{label}: {name}"), Emphasis::Plain, on).clicked
        };
        if small(ui, Icon::DELETE, "Delete", None) {
            gone = Some(i);
        }
        if small(ui, Icon::REFRESH, "Take over how it is now", None) {
            cx.profiles.update(i, &cx.config);
        }
        let open = st.open_profile == Some(i);
        if small(ui, Icon::SCHEDULE, "When it comes by itself", Some(open)) {
            st.open_profile = if open { None } else { Some(i) };
            ui.redraw();
        }
        let label = if shown { "In use" } else { "Use" };
        let emphasis = if shown { Emphasis::Tonal } else { Emphasis::Filled };
        end.cut_right(8.0);
        if ui.button(id(("profile-use", i)), end.cut_right(88.0).centered(88.0, 40.0), label, None, emphasis).clicked && !shown {
            chosen = Some(i);
        }
        ui.row_content(r, Some(Icon::AUTO_AWESOME), &name, Some(&words), s.on_surface, s.on_surface_variant);
        if open {
            rule(ui, &mut c, &mut cx.profiles.all[i].rule);
        }
    }
    if let Some(i) = chosen {
        cx.profiles.choose(i, &mut cx.config, &cx.now);
    }
    if let Some(i) = gone {
        cx.profiles.remove(i, &mut cx.config);
        st.open_profile = None;
        ui.redraw();
    }
    if cx.profiles.has_before() {
        c.cut_top(8.0);
        let foot = c.cut_top(40.0);
        let label = "Back to how it was before";
        let w = ui.button_width(label, true);
        if ui.button(id("profile-back"), rect(foot.x, foot.y, w, 40.0), label, Some(Icon::UNDO), Emphasis::Outlined).clicked {
            cx.profiles.go_back(&mut cx.config, &cx.now);
        }
    }
    if cx.profiles != before {
        cx.profiles.save();
        ui.redraw();
    }
}

fn rule(ui: &mut Ui, c: &mut Rect, rule: &mut crate::profiles::Rule) {
    heading(ui, c, "Comes by itself when all of this is true");
    let timed = rule.hours.is_some();
    let mut rows = group(c, if timed { 5 } else { 3 }, 3.0 * ROW + if timed { 168.0 } else { 0.0 });
    let mut on = timed;
    if switch_row(ui, &mut rows, Icon::SCHEDULE, "At some hours", "", &mut on) {
        // Not now, or everything would change while one is still choosing.
        let hour = u32::from(crate::time::now().wHour);
        rule.hours = on.then_some(((hour + 2) % 24, (hour + 5) % 24));
    }
    if let (true, Some((from, to))) = (timed, &mut rule.hours) {
        for (label, hour) in [("From", from), ("To", to)] {
            let mut value = *hour as f32;
            slider_row(ui, &mut rows, Icon::SCHEDULE, label, &mut value, (0.0, 23.0), 1.0, |v| format!("{v:.0}:00"));
            *hour = value as u32;
        }
    }
    switch_row(ui, &mut rows, Icon::BOLT, "On battery", "", &mut rule.on_battery);
    text_row(ui, &mut rows, Icon::APPS, "While this is in front", "File name, such as game.exe", &mut rule.app);
    c.cut_top(8.0);
}

// ---- automation ----------------------------------------------------------------------------

fn automations(ui: &mut Ui, cx: &mut Cx, st: &mut SettingsState, mut c: Rect) {
    use crate::automation::{Auto, Then, When};
    let s = ui.s;
    let help = "Each rule acts at the moment something happens, and only once. No programs and no scripts can be started.";
    ui.paragraph(c.cut_top(44.0), help, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, 2);
    c.cut_top(8.0);
    let mut gone = None;
    let count = cx.config.automation.len();
    let mut rows = group(&mut c, count, count as f32 * ROW);
    for (i, a) in cx.config.automation.iter_mut().enumerate() {
        let mut r = row(ui, &mut rows, ROW);
        let mut end = r.cut_right(132.0);
        end.cut_right(16.0);
        let (when, then) = (a.when.words(), a.then.words());
        let at = end.cut_right(52.0).centered(52.0, 32.0);
        let resp = ui.interact(id(("auto-on", i)), at, Sense::CLICK, Info::toggle(Role::Switch, &when, !a.off));
        a.off ^= resp.clicked;
        ui.switch_visual(&resp, at, !a.off);
        end.cut_right(8.0);
        let at = end.cut_right(40.0).centered(40.0, 40.0);
        if ui.icon_button(id(("auto-x", i)), at, Icon::DELETE, &format!("Delete: {when}"), Emphasis::Plain, None).clicked {
            gone = Some(i);
        }
        ui.row_content(r, Some(Icon::BOLT), &when, Some(&then), s.on_surface, s.on_surface_variant);
    }
    if let Some(i) = gone {
        cx.config.automation.remove(i);
        ui.redraw();
    }

    let d = &mut st.draft;
    if d.displays == 0.0 {
        (d.hour, d.percent, d.volume, d.displays) = (20.0, 20.0, 30.0, 2.0);
    }
    // Two rows of buttons with one choice.
    let choice = |ui: &mut Ui, c: &mut Rect, name: &str, all: &[&str], now: usize| {
        let mut chosen = now;
        for (n, part) in all.chunks(5).enumerate() {
            let shown = now.checked_sub(n * 5).filter(|i| *i < part.len()).unwrap_or(usize::MAX);
            if let Some(i) = ui.choice(id((name, n)), c.cut_top(52.0).centered(c.w, 48.0), part, shown) {
                chosen = n * 5 + i;
            }
        }
        chosen
    };
    heading(ui, &mut c, "When");
    let all =
        ["Time", "Sunrise", "Sunset", "Battery low", "Unplugged", "Plugged in", "App opens", "App closes", "Sound device", "Displays"];
    d.when = choice(ui, &mut c, "auto-when", &all, d.when);
    let mut rows = group(&mut c, 2, 180.0);
    match d.when {
        0 => {
            slider_row(ui, &mut rows, Icon::SCHEDULE, "Hour", &mut d.hour, (0.0, 23.0), 1.0, |v| format!("{v:.0}"));
            slider_row(ui, &mut rows, Icon::SCHEDULE, "Minute", &mut d.minute, (0.0, 55.0), 5.0, |v| format!("{v:.0}"));
        }
        1 | 2 if cx.config.location.is_none() => {
            let r = row(ui, &mut rows, ROW);
            ui.row_content(
                r,
                Some(Icon::INFO),
                "This needs a place",
                Some("Choose one under Weather or Prayer times"),
                s.on_surface,
                s.error,
            );
        }
        3 => _ = slider_row(ui, &mut rows, Icon::BOLT, "Below", &mut d.percent, (5.0, 95.0), 5.0, |v| format!("{v:.0}%")),
        6 | 7 => text_row(ui, &mut rows, Icon::APPS, "Program", "File name, such as game.exe", &mut d.what),
        8 => text_row(ui, &mut rows, Icon::HEADPHONES, "Its name has in it", "Such as headphones", &mut d.what),
        9 => _ = slider_row(ui, &mut rows, Icon::MONITOR, "How many", &mut d.displays, (1.0, 6.0), 1.0, |v| format!("{v:.0}")),
        _ => {}
    }
    heading(ui, &mut c, "Do");
    let all = ["Dark theme", "Light theme", "Profile", "Show a text", "Volume", "Mute", "Sound output"];
    d.then = choice(ui, &mut c, "auto-then", &all, d.then);
    let mut rows = group(&mut c, 1, 86.0);
    match d.then {
        2 => text_row(ui, &mut rows, Icon::AUTO_AWESOME, "Name", "A profile that you have saved", &mut d.text),
        3 => text_row(ui, &mut rows, Icon::TEXT_FIELDS, "Text", "What to show", &mut d.text),
        4 => _ = slider_row(ui, &mut rows, Icon::VOLUME_UP, "Volume", &mut d.volume, (0.0, 100.0), 5.0, |v| format!("{v:.0}%")),
        6 => text_row(ui, &mut rows, Icon::HEADPHONES, "Its name has in it", "Such as speakers", &mut d.text),
        _ => {}
    }
    let (what, text) = (d.what.trim().to_owned(), d.text.trim().to_owned());
    let when = match d.when {
        0 => Some(When::Time { hour: d.hour as u32, minute: d.minute as u32 }),
        1 | 2 if cx.config.location.is_none() => None,
        1 => Some(When::Sunrise),
        2 => Some(When::Sunset),
        3 => Some(When::BatteryBelow { percent: d.percent as u32 }),
        4 => Some(When::Unplugged),
        5 => Some(When::PluggedIn),
        9 => Some(When::Displays { count: d.displays as usize }),
        _ if what.is_empty() => None,
        6 => Some(When::AppOpens { app: what }),
        7 => Some(When::AppCloses { app: what }),
        _ => Some(When::SoundDevice { name: what }),
    };
    let then = match d.then {
        0 => Some(Then::Dark),
        1 => Some(Then::Light),
        4 => Some(Then::Volume { percent: d.volume as u32 }),
        5 => Some(Then::Mute),
        2 => cx.profiles.all.iter().find(|p| p.name.eq_ignore_ascii_case(&text)).map(|p| Then::Profile { name: p.name.clone() }),
        _ if text.is_empty() => None,
        3 => Some(Then::Notice { text }),
        _ => Some(Then::Output { name: text }),
    };
    let new = when.zip(then).map(|(when, then)| Auto { off: false, when, then });
    let foot = c.cut_top(48.0);
    let w = ui.button_width("Add this rule", true);
    ui.with_alpha(if new.is_some() { 1.0 } else { 0.38 }, |ui| {
        let clicked =
            ui.button(id("auto-add"), rect(foot.x, foot.y + 4.0, w, 40.0), "Add this rule", Some(Icon::ADD), Emphasis::Filled).clicked;
        if let (true, Some(new)) = (clicked, new.clone()) {
            cx.config.automation.push(new);
            (st.draft.what, st.draft.text) = (String::new(), String::new());
            ui.redraw();
        }
    });
}

// ---- start and system ----------------------------------------------------------------------

fn start(ui: &mut Ui, cx: &mut Cx, mut c: Rect) -> f32 {
    heading(ui, &mut c, "Start");
    let mut rows = group(&mut c, 1, ROW);
    switch_row(
        ui,
        &mut rows,
        Icon::KEYBOARD,
        "Open with the Windows key",
        "Replaces the Windows Start menu. Shortcuts such as Win + E keep working",
        &mut cx.config.start.windows_key,
    );
    heading(ui, &mut c, "Size and place");
    let s = &mut cx.config.start;
    let places = [(Place::Button, "Over its button"), (Place::Left, "Left"), (Place::Middle, "Middle")];
    pick(ui, &mut c, "start-place", &places, &mut s.place);
    let mut rows = group(&mut c, 3, 3.0 * 84.0);
    let mut columns = s.columns as f32;
    slider_row(ui, &mut rows, Icon::GRID_VIEW, "Columns", &mut columns, (4.0, 10.0), 1.0, |v| format!("{v:.0}"));
    s.columns = columns as u32;
    slider_row(ui, &mut rows, Icon::OPEN_IN_FULL, "Height", &mut s.height, (420.0, 1200.0), 20.0, |v| format!("{v:.0} dp"));
    slider_row(ui, &mut rows, Icon::APPS, "Size of the icons", &mut s.icon, (24.0, 64.0), 4.0, |v| format!("{v:.0} dp"));
    heading(ui, &mut c, "Apps in Start");
    pick(ui, &mut c, "start-list", &[(false, "Tiles"), (true, "List")], &mut s.list);
    let mut rows = group(&mut c, 5, 5.0 * ROW);
    switch_row(ui, &mut rows, Icon::TEXT_FIELDS, "Names under the icons", "Without them they appear under the mouse", &mut s.names);
    switch_row(ui, &mut rows, Icon::KEEP, "Pinned", "Your choice of apps, at the top", &mut s.show_pinned);
    switch_row(ui, &mut rows, Icon::HISTORY, "Most used", "One row of apps that you started from Monet", &mut s.show_used);
    switch_row(ui, &mut rows, Icon::APPS, "All apps", "The search finds them without it, too", &mut s.show_all);
    switch_row(ui, &mut rows, Icon::SORT, "Under their first letters", "Groups all apps from A to Z", &mut s.letters);
    if !s.hidden.is_empty() {
        c.cut_top(12.0);
        let label = format!("Show {} hidden apps again", s.hidden.len());
        let (w, line) = (ui.button_width(&label, true), c.cut_top(40.0));
        if ui.button(id("start-hidden"), rect(line.x, line.y, w, 40.0), &label, Some(Icon::VISIBILITY), Emphasis::Tonal).clicked {
            s.hidden.clear();
            ui.redraw();
        }
    }
    heading(ui, &mut c, "Around them");
    let mut rows = group(&mut c, 4, 4.0 * ROW);
    switch_row(ui, &mut rows, Icon::SEARCH, "Search field at the bottom", "Nearer to the taskbar", &mut s.search_below);
    switch_row(ui, &mut rows, Icon::ACCOUNT_CIRCLE, "Your account", "Name and picture, with sign out and lock", &mut s.account);
    switch_row(ui, &mut rows, Icon::FOLDER, "Files button", "Opens Monet Files", &mut s.files);
    switch_row(ui, &mut rows, Icon::SETTINGS, "Settings button", "Opens this window", &mut s.settings);
    heading(ui, &mut c, "Search");
    let mut rows = group(&mut c, 3, 3.0 * ROW);
    let files = if cx.files.results().available {
        "Instant results from Everything, which is running"
    } else {
        "Needs the app Everything. It is not running"
    };
    switch_row(ui, &mut rows, Icon::FOLDER, "Files and folders", files, &mut cx.config.search.files);
    switch_row(ui, &mut rows, Icon::CALCULATE, "Calculator", "Type 12 * 7 and see the answer", &mut cx.config.search.calculator);
    switch_row(ui, &mut rows, Icon::SETTINGS, "Windows settings", "Find settings pages by name", &mut cx.config.search.settings);
    let note = c.cut_top(48.0);
    ui.text(
        note.inset_xy(4.0, 0.0),
        "Searches stay on this computer. Monet has no web search and sends nothing.",
        text::BODY_MEDIUM,
        ui.s.on_surface_variant,
        Align::Start,
    );
    c.y
}

fn system(ui: &mut Ui, cx: &mut Cx, st: &mut SettingsState, mut c: Rect) {
    let s = ui.s;
    let card = c.cut_top(132.0);
    ui.fill(card, shape::XL, s.tertiary_container);
    let mut inner = card.inset(24.0);
    ui.icon(inner.cut_left(40.0), Icon::HEALTH_AND_SAFETY, 40.0, 1.0, s.on_tertiary_container);
    inner.cut_left(20.0);
    ui.text(inner.cut_top(30.0), "Something wrong?", text::TITLE_LARGE, s.on_tertiary_container, Align::Start);
    ui.paragraph(
        inner,
        "Press Ctrl + Alt + Shift + R. It brings the Windows taskbar back and closes Monet, even when Monet hangs. A separate program watches over this.",
        text::BODY_MEDIUM,
        s.on_tertiary_container,
        Align::Start,
        3,
    );
    c.cut_top(12.0);
    let foot = c.cut_top(48.0);
    let mut x = foot.x;
    for (label, icon, action) in [
        ("Restart Monet", Icon::RESTART_ALT, Action::Restart),
        ("Exit and restore Windows", Icon::EXIT_TO_APP, Action::Quit),
        ("Open data folder", Icon::FOLDER_OPEN, Action::Open(monet_recovery::state_dir().to_string_lossy().into_owned())),
    ] {
        let w = ui.button_width(label, true);
        if ui.button(id(("system", label)), rect(x, foot.y + 4.0, w, 40.0), label, Some(icon), Emphasis::Tonal).clicked {
            cx.act(action);
        }
        x += w + 8.0;
    }
    let mut on = *st.folders.get_or_insert_with(|| monet_platform::folders::program().is_some());
    c.cut_top(12.0);
    let mut rows = group(&mut c, 1, ROW);
    let about = "Folders, drives, Win + E, This PC and the Recycle Bin, in all programs";
    if switch_row(ui, &mut rows, Icon::FOLDER_OPEN, "Replace File Explorer with Monet Files", about, &mut on) {
        let done = if on {
            std::env::current_exe().map_err(Into::into).and_then(|exe| monet_platform::folders::take(&exe))
        } else {
            monet_platform::folders::give_back()
        };
        if let Err(error) = done {
            monet_recovery::log(&format!("the program for folders: {error}"));
        }
        st.folders = None;
        ui.redraw();
    }
    let startup = *st.startup.get_or_insert_with(|| {
        let places = crate::setup::engine::Places::find()?;
        // A copy in another folder is not what the shortcut would start.
        let here = std::env::current_exe().ok()?.canonicalize().ok()?;
        (places.exe().canonicalize().ok()? == here).then(|| places.starts_with_windows())
    });
    if let Some(mut on) = startup {
        c.cut_top(12.0);
        let mut rows = group(&mut c, 1, ROW);
        if switch_row(ui, &mut rows, Icon::BOLT, "Start with Windows", "A shortcut in your Startup folder", &mut on)
            && let Some(places) = crate::setup::engine::Places::find()
        {
            if let Err(error) = places.start_with_windows(on) {
                monet_recovery::log(&format!("start with Windows: {error}"));
            }
            st.startup = None;
            ui.redraw();
        }
    }
    heading(ui, &mut c, "About");
    let version = concat!("Version ", env!("CARGO_PKG_VERSION"), ", an early development build");
    let about = [
        (
            Icon::AUTO_AWESOME,
            "Monet Shell",
            if cx.safe_mode { "Safe mode: started with default settings after repeated crashes" } else { version },
            None,
        ),
        (Icon::SHIELD, "Privacy", "No account and no telemetry. Weather, lyrics and covers use the network, once you allow each", None),
        (Icon::DESCRIPTION, "Fonts and model", "Google Sans Flex (OFL 1.1), Material Symbols and U²-Net (Apache 2.0)", None),
        (
            Icon::PUBLIC,
            "Data",
            "Open-Meteo, CAMS and GeoNames, CC BY 4.0. Rounded and shortened",
            Some("https://creativecommons.org/licenses/by/4.0/"),
        ),
    ];
    let mut rows = group(&mut c, about.len(), about.len() as f32 * ROW);
    for (i, (icon, title, sub, link)) in about.into_iter().enumerate() {
        let mut r = row(ui, &mut rows, ROW);
        if let Some(link) = link {
            let info = Info { role: Role::Link, label: "Data licence", toggled: None, value: None };
            let resp = ui.interact(id(("about", i)), r, Sense::CLICK, info);
            ui.state_layer(&resp, r, Ui::group_shape(i, about.len()), s.on_surface);
            ui.icon(r.cut_right(56.0), Icon::OPEN_IN_NEW, 20.0, 0.0, s.on_surface_variant);
            if resp.clicked {
                cx.act(Action::Open(link.into()));
            }
        }
        ui.row_content(r, Some(icon), title, Some(sub), s.on_surface, s.on_surface_variant);
    }
    c.cut_top(16.0);
    let foot = c.cut_top(40.0);
    let label = if st.confirm_reset { "Press again to reset everything" } else { "Reset all settings" };
    let w = ui.button_width(label, true);
    let emphasis = if st.confirm_reset { Emphasis::Filled } else { Emphasis::Outlined };
    let pressed = ui.button(id("reset"), rect(foot.x, foot.y, w, 40.0), label, Some(Icon::UNDO), emphasis).clicked;
    if pressed && !std::mem::replace(&mut st.confirm_reset, true) {
        ui.redraw();
    } else if pressed {
        st.confirm_reset = false;
        let (bar, start) = (cx.config.taskbar.pinned.take(), cx.config.start.pinned.take());
        cx.config = Config::default();
        (cx.config.taskbar.pinned, cx.config.start.pinned) = (bar, start);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_a_widget_keeps_exactly_one_copy() {
        let mut c = Config::default();
        place(&mut c, Widget::Clock, Some((0, 99)));
        assert_eq!(c.taskbar.left.last(), Some(&Widget::Clock));
        assert!(!c.taskbar.right.contains(&Widget::Clock));
        place(&mut c, Widget::Clock, Some((0, 0)));
        assert_eq!(c.taskbar.left.iter().filter(|w| **w == Widget::Clock).count(), 1);
        place(&mut c, Widget::Clock, None);
        assert!(c.taskbar.zones().iter().all(|z| !z.contains(&Widget::Clock)));
        c.weather.enabled = true;
        place(&mut c, Widget::Weather, Some((1, 0)));
        assert!(c.weather.enabled);
        place(&mut c, Widget::Weather, None);
        assert!(!c.weather.enabled);
    }
}
