//! Emoji, emoticons and symbols to put into the program in front, in place of Windows + period.

use std::sync::OnceLock;

use monet_material::{TextStyle, motion, shape, text};
use monet_ui::{Align, Emphasis, Icon, Info, Rect, Role, Sense, Ui, id, rect};
use serde::{Deserialize, Serialize};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::{
    config,
    cx::{Action, Cx},
    settings::Page,
};

const FILE: &str = "emoji.toml";
const KEPT: usize = 40;
const TONES: [&str; 6] = ["", "\u{1F3FB}", "\u{1F3FC}", "\u{1F3FD}", "\u{1F3FE}", "\u{1F3FF}"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Emoji,
    /// Emoticons are wide.
    Face,
    Symbol,
}

#[derive(Debug)]
struct Sign {
    /// "~" and "^" stand for the skin tone, see `tools/emoji.py`.
    text: &'static str,
    name: &'static str,
    /// Name and more words in lower case, to search.
    words: String,
    kind: Kind,
}

struct Group {
    title: &'static str,
    signs: Vec<Sign>,
}

fn read(file: &'static str, kind: Kind) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for line in file.lines() {
        let mut parts = line.split('\t');
        let text = parts.next().unwrap_or_default();
        match (parts.next(), groups.last_mut()) {
            (Some(name), Some(group)) => {
                let words = format!("{name} {}", parts.next().unwrap_or_default()).to_lowercase();
                group.signs.push(Sign { text, name, words, kind });
            }
            _ => groups.push(Group { title: text.trim_start_matches('#'), signs: vec![] }),
        }
    }
    groups
}

fn all() -> &'static [Group] {
    static ALL: OnceLock<Vec<Group>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = read(include_str!("../../../assets/emoji.txt"), Kind::Emoji);
        all.extend(read(include_str!("../../../assets/emoticons.txt"), Kind::Face));
        all.extend(read(include_str!("../../../assets/symbols.txt"), Kind::Symbol));
        all
    })
}

impl Sign {
    fn with_tone(&self, tone: usize) -> String {
        if self.kind != Kind::Emoji {
            return self.text.to_owned();
        }
        let tone = TONES[tone.min(5)];
        self.text.replace('~', tone).replace('^', if tone.is_empty() { "\u{FE0F}" } else { tone })
    }
}

/// Finds a sign that was chosen before. Its tone may be another one than now.
fn kind_of(text: &str) -> Kind {
    let is = |k: Kind| all().iter().flat_map(|g| &g.signs).any(|s| s.kind == k && s.text == text);
    if is(Kind::Face) {
        Kind::Face
    } else if is(Kind::Symbol) {
        Kind::Symbol
    } else {
        Kind::Emoji
    }
}

/// Signs whose words begin with all words of the query. Those whose name begins with it come first.
fn search(query: &str) -> Vec<&'static Sign> {
    let query = query.trim().to_lowercase();
    let typed: Vec<&str> = query.split_whitespace().collect();
    let mut hits: Vec<(usize, &Sign)> = all()
        .iter()
        .flat_map(|g| &g.signs)
        .filter(|s| s.text == query || typed.iter().all(|t| s.words.split([' ', '-', ':', '(']).any(|w| w.starts_with(t))))
        .map(|s| {
            let name = s.name.to_lowercase();
            let rank = match () {
                () if name == query => 0,
                () if name.starts_with(&query) => 1,
                () if typed.iter().all(|t| name.contains(t)) => 2,
                () => 3,
            };
            (rank, s)
        })
        .collect();
    hits.sort_by_key(|h| h.0);
    hits.into_iter().map(|h| h.1).collect()
}

#[derive(Default, Serialize, Deserialize)]
struct Recent {
    #[serde(default)]
    recent: Vec<String>,
}

impl Recent {
    fn load() -> Self {
        let file = monet_recovery::state_dir().join(FILE);
        std::fs::read_to_string(file).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    fn add(&mut self, text: &str) {
        self.recent.retain(|r| r != text);
        self.recent.insert(0, text.to_owned());
        self.recent.truncate(KEPT);
    }

    fn save(&self) {
        if let Err(error) = toml::to_string(self).map_err(std::io::Error::other).and_then(|t| config::write_atomic(FILE, &t)) {
            monet_recovery::log(&format!("{FILE}: {error}"));
        }
    }
}

pub fn forget() {
    Recent::default().save();
}

/// One thing to choose, as it is shown.
#[derive(Clone)]
struct Choice {
    text: String,
    name: &'static str,
}

/// A part of the list with cells of one size.
struct Block {
    title: &'static str,
    /// Place on the rail.
    section: usize,
    kind: Kind,
    choices: Vec<Choice>,
}

#[derive(Default)]
pub struct EmojiState {
    query: String,
    recent: Option<Recent>,
    /// What the blocks were made for.
    seen: Option<(String, usize)>,
    blocks: Vec<Block>,
    /// Block and place in it.
    selected: Option<(usize, usize)>,
    /// Chosen but not put in yet.
    chosen: String,
}

/// The rail: an icon or a sign, the name, and the first group of it. Group 0 is what was used last.
const RAIL: [(Result<Icon, &str>, &str); 12] = [
    (Ok(Icon::HISTORY), "Recently used"),
    (Ok(Icon::MOOD), "Smileys"),
    (Ok(Icon::PERSON), "People"),
    (Ok(Icon::PETS), "Animals and nature"),
    (Ok(Icon::RESTAURANT), "Food and drink"),
    (Ok(Icon::DIRECTIONS_CAR), "Travel and places"),
    (Ok(Icon::SPORTS_SOCCER), "Activities"),
    (Ok(Icon::LIGHTBULB), "Objects"),
    (Ok(Icon::EMOJI_SYMBOLS), "Signs"),
    (Ok(Icon::FLAG), "Flags"),
    (Err(":-)"), "Emoticons"),
    (Err("Ω"), "Symbols"),
];

const PAD: f32 = 16.0;
const SIDE: f32 = 56.0;
const COLUMNS: usize = 8;
const TITLE: f32 = 36.0;
const LIST: &str = "emoji-list";
const FIELD: &str = "emoji-search";

fn cell(size: f32, kind: Kind) -> (usize, f32, f32) {
    match kind {
        Kind::Face => (2, size * COLUMNS as f32 / 2.0, 44.0),
        _ => (COLUMNS, size, size),
    }
}

pub fn panel_size(cx: &Cx) -> (f32, f32) {
    (SIDE + cx.config.emoji.size * COLUMNS as f32 + 2.0 * PAD, 2.0 * PAD + 48.0 + 12.0 + RAIL.len() as f32 * 36.0)
}

fn fill(cx: &Cx, st: &mut EmojiState) {
    let tone = cx.config.emoji.tone as usize;
    let seen = (st.query.trim().to_owned(), tone);
    if st.seen.as_ref() == Some(&seen) {
        return;
    }
    let choice = |s: &Sign| Choice { text: s.with_tone(tone), name: s.name };
    st.blocks.clear();
    if seen.0.is_empty() {
        let recent = &st.recent.get_or_insert_with(Recent::load).recent;
        let mut title = RAIL[0].1;
        for face in [false, true] {
            let old = recent.iter().filter(|r| (kind_of(r) == Kind::Face) == face);
            let choices: Vec<_> = old.map(|r| Choice { text: r.clone(), name: "" }).collect();
            if !choices.is_empty() && cx.config.emoji.recent {
                st.blocks.push(Block { title, section: 0, kind: if face { Kind::Face } else { Kind::Emoji }, choices });
                title = "";
            }
        }
        for (i, g) in all().iter().enumerate() {
            let kind = g.signs[0].kind;
            let section = match kind {
                Kind::Emoji => i + 1,
                Kind::Face => RAIL.len() - 2,
                Kind::Symbol => RAIL.len() - 1,
            };
            let title = if kind == Kind::Emoji { RAIL[section].1 } else { g.title };
            st.blocks.push(Block { title, section, kind, choices: g.signs.iter().map(choice).collect() });
        }
    } else {
        let hits = search(&seen.0);
        for (title, kind) in [("Emoji", Kind::Emoji), ("Symbols", Kind::Symbol), ("Emoticons", Kind::Face)] {
            let choices: Vec<_> = hits.iter().filter(|s| s.kind == kind).map(|s| choice(s)).collect();
            if !choices.is_empty() {
                st.blocks.push(Block { title, section: usize::MAX, kind, choices });
            }
        }
    }
    st.selected = (!seen.0.is_empty() && !st.blocks.is_empty()).then_some((0, 0));
    st.seen = Some(seen);
}

/// Where an arrow key leads. `sizes` has the columns and the number of choices of each block.
fn step(at: (usize, usize), key: VIRTUAL_KEY, sizes: &[(usize, usize)]) -> (usize, usize) {
    let (b, i) = at;
    let (columns, count) = sizes[b];
    match key {
        VK_LEFT if i > 0 => (b, i - 1),
        VK_LEFT if b > 0 => (b - 1, sizes[b - 1].1 - 1),
        VK_RIGHT if i + 1 < count => (b, i + 1),
        VK_RIGHT if b + 1 < sizes.len() => (b + 1, 0),
        VK_UP if i >= columns => (b, i - columns),
        VK_UP if b > 0 => {
            let (columns, count) = sizes[b - 1];
            let row = (count - 1) / columns * columns;
            (b - 1, (row + i.min(columns - 1)).min(count - 1))
        }
        VK_DOWN if i / columns < (count - 1) / columns => (b, (i + columns).min(count - 1)),
        VK_DOWN if b + 1 < sizes.len() => (b + 1, (i % columns).min(sizes[b + 1].1 - 1)),
        _ => at,
    }
}

fn choose(cx: &mut Cx, st: &mut EmojiState, text: &str) {
    if cx.config.emoji.recent {
        let recent = st.recent.get_or_insert_with(Recent::load);
        recent.add(text);
        recent.save();
    }
    if cx.config.emoji.collect {
        st.chosen.push_str(text);
    } else {
        cx.act(Action::Insert(text.to_owned()));
    }
}

pub fn panel(ui: &mut Ui, cx: &mut Cx, st: &mut EmojiState, r: Rect) {
    let s = ui.s;
    if ui.mem.focus == 0 {
        ui.mem.focus = id(FIELD);
    }
    fill(cx, st);
    let size = cx.config.emoji.size;
    // The arrows move in the grid and not in the search field.
    let sizes: Vec<_> = st.blocks.iter().map(|b| (cell(size, b.kind).0, b.choices.len())).collect();
    let mut moved = false;
    for key in [VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN] {
        if !sizes.is_empty() && ui.take_key(key) {
            st.selected = Some(st.selected.map_or((0, 0), |at| step(at, key, &sizes)));
            moved = true;
        }
    }
    let height = |b: &Block| {
        let (columns, _, h) = cell(size, b.kind);
        (if b.title.is_empty() { 0.0 } else { TITLE }) + b.choices.len().div_ceil(columns) as f32 * h + 4.0
    };
    let mut tops = vec![0.0];
    for b in &st.blocks {
        tops.push(tops.last().unwrap() + height(b));
    }
    let total = *tops.last().unwrap();

    let mut area = r.inset(PAD);
    let mut head = area.cut_top(48.0);
    area.cut_top(12.0);
    let settings = head.cut_right(40.0).centered(40.0, 40.0);
    if ui.icon_button(id("emoji-settings"), settings, Icon::SETTINGS, "Settings", Emphasis::Plain, None).clicked {
        cx.act(Action::Settings(Page::Keys));
        cx.act(Action::ClosePanel);
    }
    let hand = head.cut_right(44.0).centered(40.0, 40.0);
    let resp = ui.interact(id("emoji-tone"), hand, Sense::CLICK, Info::button("Skin tone"));
    let radius = ui.press_morph(&resp, shape::FULL, shape::M);
    ui.state_layer(&resp, hand, radius, s.on_surface);
    ui.hint(&resp, "Skin tone");
    let emoji = TextStyle { size: 22.0, line: 30.0, ..text::TITLE_LARGE };
    ui.text(hand, &format!("✋{}", TONES[cx.config.emoji.tone as usize]), emoji, s.on_surface, Align::Center);
    if resp.clicked {
        cx.config.emoji.tone = (cx.config.emoji.tone + 1) % 6;
        cx.act(Action::ConfigChanged);
        ui.redraw();
    }
    head.cut_right(4.0);
    if ui.search_bar(id(FIELD), head, &mut st.query, "Search emoji and symbols") {
        ui.scroll_to(id(LIST), 0.0);
        ui.redraw();
    }

    // The rail
    let mut rail = area.cut_left(SIDE);
    rail.w -= 12.0;
    let offset = ui.scroll_target(id(LIST));
    let first = tops.iter().rposition(|t| *t <= offset + 1.0).unwrap_or(0).min(st.blocks.len().saturating_sub(1));
    let current = st.blocks.get(first).map_or(usize::MAX, |b| b.section);
    for (i, (face, name)) in RAIL.into_iter().enumerate() {
        let at = rail.cut_top(36.0).centered(44.0, 34.0);
        let target = st.blocks.iter().position(|b| b.section == i);
        if target.is_none() && i == 0 && st.query.is_empty() {
            continue;
        }
        let resp = ui.interact(id(("emoji-rail", i)), at, Sense::CLICK, Info::toggle(Role::Tab, name, current == i));
        ui.hint(&resp, name);
        let on = ui.spring(resp.id, 0, f32::from(u8::from(current == i)), motion::DEFAULT_EFFECTS);
        ui.fill(at, shape::FULL, s.secondary_container.alpha(on));
        ui.state_layer(&resp, at, shape::FULL, s.on_surface);
        let color = s.on_surface_variant.lerp(s.on_secondary_container, on);
        match face {
            Ok(icon) => ui.icon(at, icon, 22.0, on, color),
            Err(sign) => drop(ui.text(at, sign, text::TITLE_SMALL, color, Align::Center)),
        }
        if resp.clicked {
            if st.query.is_empty() {
                ui.scroll_to(id(LIST), tops[target.unwrap_or(0)]);
            } else {
                // The sections belong to the whole list.
                st.query.clear();
                fill(cx, st);
                let at = st.blocks.iter().position(|b| b.section == i).unwrap_or(0);
                let top = st.blocks[..at].iter().map(height).sum();
                ui.scroll_to(id(LIST), top);
            }
            ui.redraw();
            return;
        }
    }

    // What was collected
    if cx.config.emoji.collect {
        let mut low = area.cut_bottom(52.0);
        low.cut_top(12.0);
        let w = ui.button_width("Insert", true);
        let go = ui.button(id("emoji-insert"), low.cut_right(w), "Insert", Some(Icon::KEYBOARD), Emphasis::Filled).clicked;
        low.cut_right(8.0);
        if !st.chosen.is_empty() {
            if ui.icon_button(id("emoji-back"), low.cut_right(40.0), Icon::BACKSPACE, "Start again", Emphasis::Plain, None).clicked {
                st.chosen.clear();
                ui.redraw();
            }
            ui.text(low, &st.chosen, text::TITLE_LARGE, s.on_surface, Align::Start);
        } else {
            ui.text(low, "Choose several, then insert them", text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
        }
        let send = ui.mem.keys.iter().any(|k| k.code == VK_RETURN && k.ctrl);
        if (go || send) && !st.chosen.is_empty() {
            cx.act(Action::Insert(std::mem::take(&mut st.chosen)));
            return;
        }
    }

    if st.blocks.is_empty() {
        ui.text(area, "Nothing found", text::BODY_MEDIUM, s.on_surface_variant, Align::Center);
        return;
    }
    if moved && let Some((b, i)) = st.selected {
        let (columns, _, h) = cell(size, st.blocks[b].kind);
        let top = tops[b] + if st.blocks[b].title.is_empty() { 0.0 } else { TITLE } + (i / columns) as f32 * h;
        ui.scroll_into_view(id(LIST), area.h, (top - TITLE).max(0.0), top + h + 8.0);
        ui.redraw();
    }
    let mut picked = ui.take_key(VK_RETURN).then_some(st.selected).flatten();
    ui.scroll(id(LIST), area, total, |ui, c| {
        for (n, b) in st.blocks.iter().enumerate() {
            let mut y = c.y + tops[n];
            if y > area.bottom() || c.y + tops[n + 1] < area.y {
                continue;
            }
            if !b.title.is_empty() {
                let title = rect(c.x + 6.0, y, c.w, TITLE);
                ui.text(title, b.title, text::TITLE_SMALL, s.primary, Align::Start);
                y += TITLE;
            }
            let (columns, w, h) = cell(size, b.kind);
            // Only the rows that can be seen.
            let from = ((area.y - y) / h).floor().max(0.0) as usize * columns;
            let to = (((area.bottom() - y) / h).ceil().max(0.0) as usize * columns).min(b.choices.len());
            for i in from..to.max(from) {
                let choice = &b.choices[i];
                let at = rect(c.x + (i % columns) as f32 * w, y + (i / columns) as f32 * h, w, h).inset(1.0);
                let name = if choice.name.is_empty() { &choice.text } else { choice.name };
                let resp = ui.interact(id(("emoji", n, i)), at, Sense::CLICK, Info::button(name));
                if st.selected == Some((n, i)) {
                    ui.fill(at, shape::M, s.secondary_container);
                }
                ui.state_layer(&resp, at, shape::M, s.on_surface);
                let style = match b.kind {
                    Kind::Emoji => TextStyle { size: w * 0.58, line: w * 0.78, ..text::TITLE_LARGE },
                    Kind::Symbol => text::TITLE_LARGE,
                    Kind::Face => text::BODY_MEDIUM,
                };
                let grown = ui.spring(resp.id, 1, if resp.pressed { 0.85 } else { 1.0 }, motion::FAST_SPATIAL);
                ui.with_scale(grown, at.center(), |ui| ui.text(at, &choice.text, style, s.on_surface, Align::Center));
                if !choice.name.is_empty() {
                    ui.hint(&resp, choice.name);
                }
                if resp.clicked {
                    picked = Some((n, i));
                }
            }
        }
    });
    if let Some((b, i)) = picked {
        let text = st.blocks[b].choices[i].text.clone();
        choose(cx, st, &text);
        ui.redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_fit_the_rail() {
        let count = |k| all().iter().filter(|g| g.signs[0].kind == k).count();
        assert_eq!(count(Kind::Emoji), RAIL.len() - 3);
        assert!(count(Kind::Face) > 3 && count(Kind::Symbol) > 5);
        assert!(all().iter().flat_map(|g| &g.signs).all(|s| !s.text.is_empty() && !s.name.is_empty()));
    }

    #[test]
    fn skin_tones_go_where_they_belong() {
        let of = |name: &str, tone| all().iter().flat_map(|g| &g.signs).find(|s| s.name == name).unwrap().with_tone(tone);
        assert_eq!(of("waving hand", 0), "\u{1F44B}");
        assert_eq!(of("waving hand", 5), "\u{1F44B}\u{1F3FF}");
        assert_eq!(of("index pointing up", 0), "\u{261D}\u{FE0F}");
        assert_eq!(of("index pointing up", 1), "\u{261D}\u{1F3FB}");
        assert_eq!(of("grinning face", 5), "\u{1F600}");
        // Tildes and carets of emoticons are their own.
        assert_eq!(kind_of("(^_^)"), Kind::Face);
        assert_eq!(all().iter().flat_map(|g| &g.signs).find(|s| s.text == "(^_^)").unwrap().with_tone(5), "(^_^)");
    }

    #[test]
    fn words_find_signs() {
        let first = |q: &str| search(q).first().map(|s| s.text);
        assert_eq!(first("pizza"), Some("🍕"));
        assert!(search("shrug").iter().any(|s| s.kind == Kind::Face));
        assert!(search("euro").iter().any(|s| s.text == "€"));
        assert!(search("lol").iter().any(|s| s.text == "😂"), "words beside the name count");
        assert_eq!(first("no such thing at all"), None);
    }

    #[test]
    fn arrows_cross_from_block_to_block() {
        let sizes = [(8, 10), (2, 3), (8, 1)];
        assert_eq!(step((0, 1), VK_DOWN, &sizes), (0, 9));
        assert_eq!(step((0, 9), VK_DOWN, &sizes), (1, 1));
        assert_eq!(step((1, 1), VK_UP, &sizes), (0, 9));
        assert_eq!(step((1, 1), VK_DOWN, &sizes), (1, 2));
        assert_eq!(step((1, 2), VK_RIGHT, &sizes), (2, 0));
        assert_eq!(step((2, 0), VK_DOWN, &sizes), (2, 0));
        assert_eq!(step((0, 0), VK_LEFT, &sizes), (0, 0));
        assert_eq!(step((2, 0), VK_LEFT, &sizes), (1, 2));
    }
}
