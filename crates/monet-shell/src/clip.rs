//! Clipboard history: taskbar widget and panel.

use monet_material::{Color, motion, shape, text};
use monet_platform::{
    clipboard::{Content, Entry, Rules},
    icons::IconSource,
    transfer,
};
use monet_ui::{Align, Emphasis, Icon, Info, Point, Rect, Sense, Ui, id, rect};
use windows::Win32::UI::{
    Input::KeyboardAndMouse::*,
    WindowsAndMessaging::{GetSystemMetrics, SM_CXDRAG},
};

use crate::{
    app::double_click_time,
    bar::{WIDE, pill, wide},
    config::Clipboard,
    cx::{Action, Cx, Panel},
    panels::empty,
    settings::Page,
    time,
};

pub fn rules(c: &Clipboard) -> Rules {
    let excluded = c.excluded.split(',').map(|e| e.trim().to_owned()).filter(|e| !e.is_empty()).collect();
    Rules { size: c.size as usize, keep_hours: c.keep_hours, paused: c.private, excluded, skip_secrets: c.skip_secrets }
}

fn entries(cx: &Cx) -> std::sync::Arc<Vec<Entry>> {
    cx.clipboard.as_ref().map(|c| c.entries()).unwrap_or_default()
}

// ---- widget --------------------------------------------------------------------------------

pub fn widget_width(cx: &Cx) -> f32 {
    if entries(cx).is_empty() || cx.config.clipboard.private { 44.0 } else { 68.0 }
}

pub fn widget(ui: &mut Ui, cx: &mut Cx, r: Rect) {
    let count = entries(cx).len();
    let private = cx.config.clipboard.private;
    let label = if private { "Clipboard: private mode".to_owned() } else { format!("Clipboard: {count} entries") };
    let resp = ui.interact(id("clipboard"), r, Sense::CLICK, Info::button(&label));
    pill(ui, cx, &resp, r, "clipboard", Color::TRANSPARENT);
    let color = ui.s.on_surface;
    if r.w >= WIDE {
        // Never what is in it: others can see the taskbar.
        let (icon, sub) = match count {
            _ if private => (Icon::VISIBILITY_OFF, "Private mode".to_owned()),
            0 => (Icon::CONTENT_PASTE, "Empty".to_owned()),
            1 => (Icon::CONTENT_PASTE, "1 entry".to_owned()),
            n => (Icon::CONTENT_PASTE, format!("{n} entries")),
        };
        wide(ui, r, icon, f32::from(u8::from(count > 0 && !private)), "Clipboard", &sub);
    } else if private {
        ui.icon(r, Icon::VISIBILITY_OFF, 22.0, 0.0, color);
    } else if count == 0 {
        ui.icon(r, Icon::CONTENT_PASTE, 22.0, 0.0, color);
    } else {
        let mut inner = r.inset_xy(11.0, 0.0);
        ui.icon(inner.cut_left(22.0), Icon::CONTENT_PASTE, 22.0, 1.0, color);
        ui.text(inner, &count.to_string(), text::LABEL_LARGE, color, Align::End);
    }
    cx.tip(resp.id, label);
    if resp.clicked {
        cx.act(Action::Toggle(Panel::Clipboard, r));
    }
}

// ---- panel ---------------------------------------------------------------------------------

#[derive(Default)]
pub struct ClipState {
    query: String,
    /// "Clear" was pressed once.
    sure: bool,
    grab: Grab,
    /// Row that the arrow keys have reached.
    selected: Option<usize>,
    /// Entries that match, with the words and the list they were found for. Long texts take a while to search.
    found: (String, std::sync::Arc<Vec<Entry>>, Vec<usize>),
}

/// Tells a drag to another program from a click.
#[derive(Default)]
pub struct Grab(Option<(u64, Point)>);

impl Grab {
    /// `drag` is where the mouse is while a button that went down on this row is held. Returns whether a drag begins.
    pub fn begins(&mut self, row: u64, drag: Option<Point>) -> bool {
        let Some(p) = drag else {
            self.0 = self.0.filter(|g| g.0 != row);
            return false;
        };
        let from = self.0.filter(|g| g.0 == row).map_or(p, |g| g.1);
        self.0 = Some((row, from));
        // SAFETY: plain query. Twice the distance of Windows, because a click on a row is common.
        let far = unsafe { GetSystemMetrics(SM_CXDRAG) } as f32 * 2.0;
        let begins = (p.x - from.x).hypot(p.y - from.y) > far;
        if begins {
            self.0 = None;
        }
        begins
    }
}

const PAD: f32 = 20.0;

fn row_height(c: &Clipboard) -> f32 {
    if c.compact { 44.0 } else { (if c.details { 28.0 } else { 16.0 } + 20.0 * c.lines as f32).max(48.0) }
}

pub fn panel_size(cx: &Cx) -> (f32, f32) {
    let c = &cx.config.clipboard;
    let list = match entries(cx).len() {
        0 => 200.0,
        n => 60.0 + n.min(c.rows as usize) as f32 * (row_height(c) + 2.0) + 52.0,
    };
    (c.width, 2.0 * PAD + 48.0 + list)
}

/// Copies the entry, and puts it into the program that was in front if that is wanted.
fn take(cx: &mut Cx, e: &Entry, plain: bool) {
    if cx.config.clipboard.paste {
        cx.act(Action::Paste(e.content.clone(), plain));
    } else {
        transfer::copy(e.content.clone(), plain);
        cx.act(Action::ClosePanel);
    }
}

/// The first words on one line. Long texts are cut before they are measured.
fn words(text: &str) -> String {
    text.chars().take(600).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_link(text: &str) -> bool {
    let t = text.trim();
    (t.starts_with("https://") || t.starts_with("http://")) && !t.contains(char::is_whitespace) && t.len() < 2000
}

fn describe(e: &Entry) -> String {
    match &e.content {
        Content::Text { text, .. } => words(text),
        Content::Picture { width, height, .. } => format!("Picture, {width} × {height}"),
        Content::Files(files) => {
            let name = |f: &std::path::PathBuf| f.file_name().unwrap_or(f.as_os_str()).to_string_lossy().into_owned();
            files.iter().take(12).map(name).collect::<Vec<_>>().join(", ")
        }
    }
}

fn matches(e: &Entry, query: &str) -> bool {
    let inside = |t: &str| t.to_lowercase().contains(query);
    query.is_empty()
        || match &e.content {
            Content::Text { text, .. } => inside(text),
            _ => inside(&describe(e)),
        }
        || e.app.as_deref().is_some_and(|a| inside(&app_name(a)))
}

fn app_name(exe: &std::path::Path) -> String {
    let stem = exe.file_stem().unwrap_or_default().to_string_lossy();
    let mut letters = stem.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

pub fn ago(seconds: i64) -> String {
    match seconds {
        s if s < 60 => "now".to_owned(),
        s if s < 3600 => format!("{} min ago", s / 60),
        s if s < 86_400 => format!("{} h ago", s / 3600),
        s => format!("{} d ago", s / 86_400),
    }
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, st: &mut ClipState, r: Rect) {
    let s = ui.s;
    let mut area = r.inset(PAD);
    let mut head = area.cut_top(48.0);
    head.h -= 8.0;
    let all = entries(cx);
    let private = cx.config.clipboard.private;
    if ui.icon_button(id("clip-settings"), head.cut_right(40.0), Icon::SETTINGS, "Clipboard settings", Emphasis::Plain, None).clicked {
        cx.act(Action::Settings(Page::Clipboard));
        cx.act(Action::ClosePanel);
    }
    head.cut_right(4.0);
    if ui
        .icon_button(id("clip-private"), head.cut_right(40.0), Icon::VISIBILITY_OFF, "Private mode", Emphasis::Tonal, Some(private))
        .clicked
    {
        cx.config.clipboard.private = !private;
        cx.act(Action::ConfigChanged);
    }
    ui.text(head, if private { "Clipboard, not recording" } else { "Clipboard" }, text::TITLE_LARGE, s.on_surface, Align::Start);
    if all.is_empty() {
        let help = "What you copy from now on is kept here, in memory only, until Monet quits or it gets too old.";
        return empty(ui, area, Icon::CONTENT_PASTE, "Nothing copied yet", help);
    }
    // Typing searches at once, and these keys belong to the list.
    if ui.mem.focus == 0 {
        ui.mem.focus = id("clip-search");
    }
    let row_h = row_height(&cx.config.clipboard);
    let count = st.found.2.len();
    let mut moved = false;
    for (key, step) in [(VK_DOWN, 1), (VK_UP, count.max(1) - 1)] {
        if count > 0 && ui.take_key(key) {
            let first = if key == VK_DOWN { 0 } else { count - 1 };
            st.selected = Some(st.selected.map_or(first, |i| (i + step) % count));
            moved = true;
        }
    }
    let plain = ui.mem.keys.iter().any(|k| k.code == VK_RETURN && k.shift);
    let enter = ui.take_key(VK_RETURN);
    let forget = st.query.is_empty() && st.selected.is_some() && ui.take_key(VK_DELETE);
    if ui.search_bar(id("clip-search"), area.cut_top(48.0), &mut st.query, "Search") {
        st.selected = None;
        ui.scroll_to(id("clip-list"), 0.0);
    }
    area.cut_top(12.0);
    let mut foot = area.cut_bottom(52.0);
    foot.cut_top(12.0);
    let label = if st.sure { "Forget all but the pinned ones" } else { "Clear" };
    let w = ui.button_width(label, true);
    let style = if st.sure { Emphasis::Filled } else { Emphasis::Plain };
    if ui.button(id("clip-clear"), foot.cut_right(w), label, Some(Icon::DELETE), style).clicked {
        if let (true, Some(service)) = (st.sure, &cx.clipboard) {
            service.clear();
        }
        st.sure = !st.sure;
        ui.ignore_presses(std::time::Duration::from_millis(double_click_time()));
    }
    ui.text(
        foot,
        if cx.config.clipboard.paste { "Click to paste, or drag it out" } else { "Click to copy, or drag it out" },
        text::BODY_SMALL,
        s.on_surface_variant,
        Align::Start,
    );

    let query = st.query.trim().to_lowercase();
    if st.found.0 != query || !std::sync::Arc::ptr_eq(&st.found.1, &all) {
        let mut hits: Vec<usize> = (0..all.len()).filter(|i| matches(&all[*i], &query)).collect();
        if cx.config.clipboard.pinned_first {
            hits.sort_by_key(|i| !all[*i].pinned);
        }
        st.found = (query, all.clone(), hits);
    }
    let found: Vec<&Entry> = st.found.2.iter().map(|i| &all[*i]).collect();
    if found.is_empty() {
        ui.text(area, "Nothing found", text::BODY_MEDIUM, s.on_surface_variant, Align::Center);
        return;
    }
    let now = time::unix_now();
    let count = found.len();
    st.selected = st.selected.map(|i| i.min(count - 1));
    if let Some(e) = found.get(st.selected.unwrap_or(0)).filter(|_| enter) {
        take(cx, e, plain);
    }
    if let (true, Some(i), Some(service)) = (forget, st.selected, &cx.clipboard) {
        service.remove(found[i].id);
        ui.redraw();
    }
    if moved && let Some(i) = st.selected {
        let top = i as f32 * (row_h + 2.0);
        ui.scroll_into_view(id("clip-list"), area.h, top, top + row_h);
        ui.redraw();
    }
    let selected = st.selected;
    ui.scroll(id("clip-list"), area, count as f32 * (row_h + 2.0), |ui, c| {
        for (i, e) in found.iter().enumerate() {
            let r = rect(c.x, c.y + i as f32 * (row_h + 2.0), c.w, row_h);
            // Hundreds of long texts would be measured otherwise.
            if r.bottom() >= area.y && r.y <= area.bottom() {
                entry(ui, cx, st, e, r, Ui::group_shape(i, count), now, selected == Some(i));
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn entry(ui: &mut Ui, cx: &mut Cx, st: &mut ClipState, e: &Entry, r: Rect, corners: monet_ui::Corners, now: i64, selected: bool) {
    let s = ui.s;
    let title = describe(e);
    let key = id(("clip", e.id));
    let resp = ui.interact(key, r, Sense::CLICK | Sense::DRAG, Info::button(&format!("Copy {title}")));
    let on = ui.spring(key, 2, f32::from(u8::from(selected)), motion::DEFAULT_EFFECTS);
    ui.fill(r, corners, s.surface_container_highest.alpha(0.55).lerp(s.secondary_container, on));
    ui.state_layer(&resp, r, corners, s.on_surface);
    let mut inner = r.inset_xy(12.0, 0.0);
    let small = r.h < 60.0;
    let size = if small { 32.0 } else { 44.0 };
    let face = inner.cut_left(size).centered(size, size);
    inner.cut_left(12.0);
    match &e.content {
        Content::Picture { preview, .. } => {
            if !cx.clip_bitmaps.contains_key(&e.id)
                && let Some(bitmap) = ui.gfx.bitmap(preview.width, preview.height, &preview.bgra)
            {
                cx.clip_bitmaps.insert(e.id, bitmap);
            }
            if let Some(bitmap) = cx.clip_bitmaps.get(&e.id) {
                ui.image(bitmap, face, shape::S, 1.0);
            }
        }
        Content::Files(files) => cx.draw_icon(ui, &IconSource::Path(files[0].clone()), face.centered(size - 8.0, size - 8.0)),
        Content::Text { text, .. } => {
            ui.fill(face, shape::M, s.secondary_container);
            match &e.app {
                _ if is_link(text) => ui.icon(face, Icon::LINK, size / 2.0, 1.0, s.on_secondary_container),
                Some(app) => cx.draw_icon(ui, &IconSource::Path(app.clone()), face.centered(size * 0.6, size * 0.6)),
                None => ui.icon(face, Icon::DESCRIPTION, size / 2.0, 1.0, s.on_secondary_container),
            }
        }
    }
    let mut button = |ui: &mut Ui, icon: Icon, label: &str, on: Option<bool>| {
        let at = inner.cut_right(32.0).centered(32.0, 32.0);
        ui.icon_button(id((label, e.id)), at, icon, &format!("{label}: {title}"), Emphasis::Plain, on).clicked
    };
    if button(ui, Icon::CLOSE, "Forget", None)
        && let Some(service) = &cx.clipboard
    {
        service.remove(e.id);
        // Another entry lies under the pointer now.
        ui.ignore_presses(std::time::Duration::from_millis(double_click_time()));
        ui.redraw();
    }
    if button(ui, Icon::PUSH_PIN, "Pin", Some(e.pinned))
        && let Some(service) = &cx.clipboard
    {
        service.set_pinned(e.id, !e.pinned);
        ui.redraw();
    }
    let link = if let Content::Text { text, .. } = &e.content { Some(text.trim()).filter(|t| is_link(t)) } else { None };
    let rich = matches!(&e.content, Content::Text { html, rtf, .. } if html.is_some() || rtf.is_some());
    if let Some(link) = link {
        if button(ui, Icon::OPEN_IN_NEW, "Open", None) {
            cx.act(Action::Open(link.to_owned()));
            cx.act(Action::ClosePanel);
        }
    } else if rich && button(ui, Icon::TEXT_FIELDS, "Without its look", None) {
        take(cx, e, true);
    }
    inner.cut_right(8.0);
    let sub = e.app.as_deref().map_or_else(|| ago(now - e.at), |a| format!("{} · {}", app_name(a), ago(now - e.at)));
    let c = &cx.config.clipboard;
    let (lines, details) = if c.compact { (1, false) } else { (c.lines, c.details) };
    let low = ui.paragraph_height(inner.w, &title, text::BODY_MEDIUM, lines);
    let b = inner.centered(inner.w, low + if details { 16.0 } else { 0.0 });
    ui.paragraph(rect(b.x, b.y, b.w, low), &title, text::BODY_MEDIUM, s.on_surface, Align::Start, lines);
    if details {
        ui.text(rect(b.x, b.y + low, b.w, 16.0), &sub, text::BODY_SMALL, s.on_surface_variant, Align::Start);
    }
    let shown = ui.spring(key, 1, f32::from(u8::from(e.pinned)), motion::DEFAULT_EFFECTS);
    ui.fill(rect(r.x, r.y + 14.0, 3.0, r.h - 28.0), 1.5, s.primary.alpha(shown));
    if st.grab.begins(e.id, resp.drag) {
        cx.act(Action::DragOut(e.content.clone()));
    } else if resp.clicked {
        take(cx, e, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_and_odd_texts_become_one_line() {
        assert_eq!(words("  a\r\n\tb   c "), "a b c");
        assert_eq!(words(&"é".repeat(5000)).chars().count(), 600);
        assert!(is_link(" https://example.org/a?b=c "));
        assert!(!is_link("https://example.org and more") && !is_link("ftp://x") && !is_link(""));
        assert_eq!((ago(59), ago(3599), ago(7200), ago(200_000)), ("now".into(), "59 min ago".into(), "2 h ago".into(), "2 d ago".into()));
        assert_eq!(app_name(std::path::Path::new(r"C:\x\chrome.exe")), "Chrome");
    }

    #[test]
    fn excluded_programs_come_from_one_line_of_text() {
        let c = Clipboard { excluded: " a.exe,, b.exe , ".into(), ..Default::default() };
        assert_eq!(rules(&c).excluded, ["a.exe", "b.exe"]);
    }

    #[test]
    fn a_drag_needs_some_distance() {
        let at = |x| Some(monet_ui::point(x, 0.0));
        let mut g = Grab::default();
        assert!(!g.begins(1, at(10.0)) && !g.begins(1, at(12.0)));
        assert!(!g.begins(2, None), "other rows do not end it");
        assert!(g.begins(1, at(60.0)));
        assert!(!g.begins(1, None) && !g.begins(1, at(60.0)));
    }
}
