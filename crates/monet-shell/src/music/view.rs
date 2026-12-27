//! What the window of Monet Music looks like.

use std::{
    sync::{Arc, LazyLock, atomic::Ordering},
    time::{Duration, Instant},
};

use monet_material::{Scheme, motion, shape, text};
use monet_media::now_playing::{Command, Repeat};
use monet_music::{LIKED, Playlist, Service, Track, auth, spotify, sync, youtube};
use monet_platform::apps;
use monet_ui::{Align, Emphasis, Icon, Info, Point, Rect, Role, Sense, Ui, id, point, rect};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use super::{Act, Load, Music, Naming, News, Now, Page, Pick, RECENT, Sort, TOP, Way, arrange};
use crate::{
    apart::{Menu, Win, item, menu, rail_item, title_bar},
    cx::duration_text,
    lyrics,
    panels::empty,
    settings::{ROW, Rows, group, heading, row, slider_row, switch_row},
};

const RAIL: f32 = 240.0;
const BAR: f32 = 88.0;
const SEARCH: &str = "music-search";

pub fn draw(ui: &mut Ui, st: &mut Music, win: &mut Win) {
    let s = ui.s;
    ui.fill(ui.bounds, 0.0, if s.dark { s.surface_container_low } else { s.surface_container });
    let now = st.now();
    let mut area = ui.bounds;
    let mut bar = area.cut_top(56.0);
    title_bar(ui, win, &mut bar);
    bar.cut_left(20.0);
    ui.text(bar.cut_left(RAIL - 20.0), "Monet Music", text::TITLE_LARGE, s.on_surface, Align::Start);
    top(ui, st, bar);
    if now.is_some() {
        player_bar(ui, st, area.cut_bottom(BAR), now.as_ref());
    }
    let left = area.cut_left(RAIL).inset(12.0);
    rail(ui, st, left);
    area.cut_right(12.0);
    area.cut_bottom(12.0);
    match (st.opened.clone(), st.prefs.page) {
        (Some(list), _) => list_page(ui, st, area, &list),
        (None, Page::Playing) => playing_page(ui, st, area, now.as_ref()),
        (None, Page::Search) => search_page(ui, st, area),
        (None, Page::Library) => library_page(ui, st, area),
        (None, Page::Albums) => albums_page(ui, st, area),
        (None, Page::Recent) => simple_page(ui, st, area, RECENT, "Played lately"),
        (None, Page::Top) => simple_page(ui, st, area, TOP, "Played most"),
        (None, Page::Queue) => queue_page(ui, st, area),
        (None, Page::Sync) => sync_page(ui, st, area),
        (None, Page::Settings) => settings_page(ui, st, area),
    }
    st.notice.draw(ui);
    naming(ui, st);
    pick(ui, st);
    if let Some(act) = menu(ui, &mut st.menu) {
        st.act(act);
        ui.redraw();
    }
    keys(ui, st, now.as_ref());
}

fn keys(ui: &mut Ui, st: &mut Music, now: Option<&Now>) {
    let typing = ui.is_typing();
    for k in std::mem::take(&mut ui.mem.keys) {
        match (k.code, k.ctrl) {
            (VK_F, true) => ui.mem.focus = id(SEARCH),
            (VK_L, true) => st.prefs.lyrics_shown = !st.prefs.lyrics_shown,
            (VK_RIGHT, true) if !typing => st.command(Command::Next),
            (VK_LEFT, true) if !typing => st.command(Command::Previous),
            (VK_SPACE, false) if !typing && now.is_some() => st.toggle(),
            (VK_ESCAPE, _) if !st.search.is_empty() => st.search.clear(),
            (VK_ESCAPE, _) if st.opened.is_some() => st.opened = None,
            (VK_F5, _) => st.refresh(),
            _ => {
                ui.mem.keys.push(k);
                continue;
            }
        }
        ui.redraw();
    }
}

fn top(ui: &mut Ui, st: &mut Music, mut bar: Rect) {
    let more = bar.cut_right(40.0).centered(40.0, 40.0);
    if ui.icon_button(id("music-more"), more, Icon::MORE_HORIZ, "More", Emphasis::Plain, None).clicked {
        let check = |on| if on { Icon::CHECK } else { Icon::CIRCLE };
        let sorts = [
            (Sort::Own, "Own order"),
            (Sort::Title, "By title"),
            (Sort::Artist, "By artist"),
            (Sort::Album, "By album"),
            (Sort::Length, "By length"),
        ];
        let left = st.sleep.map(|s| s.1.saturating_duration_since(Instant::now()).as_secs().div_ceil(60));
        let mut sleep: Vec<_> =
            [15, 30, 60].into_iter().map(|m| item(Icon::BEDTIME, format!("Pause after {m} minutes"), Act::Sleep(m))).collect();
        sleep.extend(left.map(|m| item(Icon::BEDTIME_OFF, format!("Do not pause in {m} minutes"), Act::Sleep(0))));
        st.menu = Some(Menu {
            at: point(more.right() - 260.0, more.bottom() + 4.0),
            groups: vec![sorts.map(|(sort, label)| item(check(st.prefs.sort == sort), label, Act::Sort(sort))).into(), sleep],
        });
    }
    if ui
        .icon_button(id("music-refresh"), bar.cut_right(40.0).centered(40.0, 40.0), Icon::REFRESH, "Load again", Emphasis::Plain, None)
        .clicked
    {
        st.refresh();
    }
    bar.cut_right(8.0);
    let field = rect(bar.x, bar.y + 8.0, bar.w.min(460.0), 40.0);
    if st.opened.is_none() && matches!(st.prefs.page, Page::Playing | Page::Queue | Page::Sync | Page::Settings) {
        return;
    }
    let on_search = st.prefs.page == Page::Search && st.opened.is_none();
    let enter = on_search && ui.is_focused(id(SEARCH)) && ui.take_key(VK_RETURN);
    ui.search_bar(id(SEARCH), field, &mut st.search, if on_search { "Songs and artists, then Enter" } else { "Search in this list" });
    if enter {
        st.find();
    }
}

fn rail(ui: &mut Ui, st: &mut Music, mut r: Rect) {
    let spotify = st.accounts.contains_key(&Service::Spotify);
    let pages = [
        (Page::Playing, Icon::PLAY_CIRCLE, "Now playing", true),
        (Page::Search, Icon::SEARCH, "Search", true),
        (Page::Library, Icon::LIBRARY_MUSIC, "Playlists", true),
        (Page::Albums, Icon::ALBUM, "Albums", spotify),
        (Page::Recent, Icon::MUSIC_HISTORY, "Played lately", spotify),
        (Page::Top, Icon::STAR, "Played most", spotify),
        (Page::Queue, Icon::QUEUE_MUSIC, "Queue", spotify),
        (Page::Sync, Icon::SYNC, "Bring together", true),
        (Page::Settings, Icon::SETTINGS, "Settings", true),
    ];
    let count = pages.iter().filter(|p| p.3).count() as f32;
    let h = ((r.h - count * 2.0) / count).clamp(28.0, 44.0);
    for (page, icon, label, _) in pages.into_iter().filter(|p| p.3) {
        if rail_item(ui, r.cut_top(h), icon, label, st.prefs.page == page) {
            st.go(page);
            ui.redraw();
        }
        r.cut_top(2.0);
    }
}

fn card(ui: &mut Ui, r: Rect) {
    let s = ui.s;
    ui.fill(r, shape::L_INCREASED, if s.dark { s.surface_container } else { s.surface_bright });
}

/// The cover at an address, or a place for it.
fn cover(ui: &mut Ui, st: &mut Music, r: Rect, address: Option<&str>, icon: Icon, round: f32) {
    let s = ui.s;
    match address.filter(|_| st.prefs.covers).and_then(|a| st.covers.get(a)) {
        Some((bitmap, _)) => ui.image(&bitmap, r, round, 1.0),
        None => {
            ui.fill(r, round, s.secondary_container);
            ui.icon(r, icon, r.h * 0.45, 1.0, s.on_secondary_container);
        }
    }
}

fn service_icon(service: Service) -> Icon {
    if service == Service::Spotify { Icon::MUSIC_NOTE } else { Icon::SMART_DISPLAY }
}

/// Draws the content when it is there, or says why it is not.
fn loaded<T>(ui: &mut Ui, r: Rect, load: &Load<T>) -> Option<Arc<T>> {
    match load {
        Load::Ready(it) => return Some(it.clone()),
        Load::Failed(why) => empty(ui, r.inset(24.0), Icon::ERROR, "This could not be loaded", why),
        Load::Waiting => spinner(ui, r.center()),
        Load::Not => {}
    }
    None
}

fn spinner(ui: &mut Ui, at: Point) {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    let t = START.elapsed().as_secs_f32();
    ui.arc(at, 20.0, t * 0.8 % 1.0, t * 0.8 % 1.0 + 0.55 + 0.25 * (t * 2.0).sin(), 4.0, ui.s.primary);
    ui.wake_after(Duration::from_millis(16));
}

fn sign_in_first(ui: &mut Ui, st: &mut Music, r: Rect) {
    empty(
        ui,
        r.inset(24.0),
        Icon::LOGIN,
        "Nobody is signed in",
        "Monet Music shows your playlists after you sign in to Spotify or YouTube Music.",
    );
    let w = ui.button_width("Settings", true);
    let c = r.center();
    if ui
        .button(id("music-to-settings"), rect(c.x - w / 2.0, c.y + 92.0, w, 40.0), "Settings", Some(Icon::SETTINGS), Emphasis::Filled)
        .clicked
    {
        st.go(Page::Settings);
    }
}

// ---- songs ---------------------------------------------------------------------------------------

/// A list of songs. `list` is the playlist that they are in.
fn songs(ui: &mut Ui, st: &mut Music, r: Rect, key: &str, service: Service, songs: &Arc<Vec<Track>>, list: Option<&Playlist>) {
    let s = ui.s;
    card(ui, r);
    let order = arrange(songs, if st.prefs.page == Page::Search && list.is_none() { "" } else { &st.search }, st.prefs.sort);
    if order.is_empty() {
        return empty(ui, r.inset(24.0), Icon::MUSIC_NOTE, "No songs", "There is nothing here, or nothing that fits the search.");
    }
    let is_own = st.prefs.sort == Sort::Own && order.len() == songs.len();
    let line = if st.prefs.compact { 40.0 } else { 56.0 };
    let playing = st.now().map(|n| (n.title, n.artist, n.playing));
    let view = r.inset_xy(8.0, 8.0);
    ui.scroll(id(("songs", key)), view, order.len() as f32 * line, |ui, c| {
        let first = ((view.y - c.y) / line).max(0.0) as usize;
        for (n, i) in order.iter().enumerate().skip(first).take((view.h / line) as usize + 2) {
            let t = &songs[*i];
            let at = rect(c.x, c.y + n as f32 * line, c.w, line);
            let row_id = id(("song", key, n));
            let label = format!("{}, {}", t.title, t.artist);
            let resp = ui.interact(row_id, at, Sense::CLICK, Info::button(&label));
            let on = playing.as_ref().is_some_and(|p| p.0 == t.title && (p.1 == t.artist || t.artist.starts_with(&p.1)));
            if on {
                ui.fill(at, shape::M, s.secondary_container);
            }
            ui.state_layer(&resp, at, shape::M, s.on_surface);
            let mut inner = at.inset_xy(8.0, 0.0);
            let side = line - 14.0;
            let square = inner.cut_left(side).centered(side, side);
            cover(ui, st, square, t.art.as_deref(), Icon::MUSIC_NOTE, shape::S);
            if resp.hovered {
                ui.fill(square, shape::S, s.scrim.alpha(0.4));
                ui.icon(square, Icon::PLAY_ARROW, 24.0, 1.0, s.primary_fixed);
            }
            inner.cut_left(14.0);
            // The menu for those who do not know that a right click opens it.
            let more = inner.cut_right(36.0).centered(32.0, 32.0);
            let button = ui.interact(id(("song-more", key, n)), more, Sense::CLICK, Info::button("More"));
            if resp.hovered || button.hovered || button.focus_visible {
                ui.state_layer(&button, more, shape::FULL, s.on_surface);
                ui.icon(more, Icon::MORE_VERT, 20.0, 0.0, s.on_surface_variant);
            }
            let length = inner.cut_right(56.0);
            if let Some(d) = t.duration {
                ui.text(length, &duration_text(d), text::BODY_MEDIUM, s.on_surface_variant, Align::End);
            }
            let color = if on { s.on_secondary_container } else { s.on_surface };
            if inner.w > 520.0 && !t.album.is_empty() {
                ui.text(inner.cut_right(inner.w * 0.38), &t.album, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
                inner.cut_right(12.0);
            }
            if st.prefs.compact {
                ui.text(inner, &format!("{} \u{2013} {}", t.title, t.artist), text::BODY_LARGE, color, Align::Start);
            } else {
                let block = inner.centered(inner.w, 40.0);
                ui.text(rect(block.x, block.y, block.w, 22.0), &t.title, text::BODY_LARGE, color, Align::Start);
                ui.text(rect(block.x, block.y + 21.0, block.w, 18.0), &t.artist, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
            }
            if resp.clicked {
                // In its own order the service knows the list itself, and plays it to the end.
                let (all, first) =
                    if is_own { (songs.clone(), *i) } else { (Arc::new(order.iter().map(|i| songs[*i].clone()).collect()), n) };
                let known = list.filter(|l| is_own && l.id != RECENT && l.id != TOP).map(|l| l.id.clone());
                st.act(Act::Play(service, known, all, first));
            }
            if resp.right_clicked || button.clicked {
                st.menu = Some(song_menu(service, t, list, ui.pointer().unwrap_or(more.center())));
                ui.redraw();
            }
        }
    });
}

fn song_menu(service: Service, t: &Track, list: Option<&Playlist>, at: Point) -> Menu<Act> {
    let words = format!("{} {}", t.title, t.artist);
    let mut change = vec![item(Icon::PLAYLIST_ADD, "Add to a playlist", Act::Add(service, t.clone()))];
    let liked = list.is_some_and(|l| l.id == LIKED);
    if !liked {
        change.push(item(Icon::HEART_PLUS, "Like", Act::Like(service, t.clone(), true)));
    }
    if let Some(list) = list.filter(|l| l.own) {
        change.push(item(Icon::PLAYLIST_REMOVE, format!("Remove from {}", list.name), Act::Remove(list.clone(), t.clone())));
    }
    let link = if service == Service::Spotify { spotify::address(&t.id, false, true) } else { youtube::address(&t.id, None) };
    // Pages of YouTube Music cannot be told what comes next.
    let next = if service == Service::Spotify { vec![item(Icon::QUEUE_MUSIC, "Play next", Act::Later(t.clone()))] } else { vec![] };
    Menu {
        at,
        groups: vec![
            next,
            change,
            vec![
                item(Icon::ARTIST, "More by this artist", Act::Find(t.artist.split(", ").next().unwrap_or("").into())),
                item(Icon::SEARCH, "Find in both services", Act::Find(words)),
            ],
            vec![
                item(Icon::OPEN_IN_NEW, format!("Open in {}", service.name()), Act::There(service, t.id.clone(), false)),
                item(Icon::LINK, "Copy link", Act::Copy(link)),
            ],
        ],
    }
}

fn list_page(ui: &mut Ui, st: &mut Music, mut r: Rect, list: &Playlist) {
    let s = ui.s;
    let mut head = r.cut_top(108.0);
    if ui.icon_button(id("list-back"), head.cut_left(48.0).centered(40.0, 40.0), Icon::ARROW_BACK, "Back", Emphasis::Plain, None).clicked {
        st.opened = None;
        ui.redraw();
        return;
    }
    let square = head.cut_left(96.0).centered(88.0, 88.0);
    let icon = if list.id == LIKED { Icon::FAVORITE } else { Icon::QUEUE_MUSIC };
    cover(ui, st, square, list.art.as_deref(), icon, shape::L);
    head.cut_left(16.0);
    let load = st.songs.get(&Music::key(list.service, &list.id)).cloned().unwrap_or_default();
    let all = load.ready();
    let mut line = rect(head.x, head.bottom() - 52.0, head.w, 40.0);
    ui.text(rect(head.x, head.y + 6.0, head.w, 28.0), &list.name, text::TITLE_LARGE.emphasized(), s.on_surface, Align::Start);
    let about = all.as_ref().map_or(list.service.name().to_owned(), |all| {
        let time: Duration = all.iter().filter_map(|t| t.duration).sum();
        format!("{} \u{b7} {} songs \u{b7} {}", list.service.name(), all.len(), duration_text(time))
    });
    ui.text(rect(head.x, head.y + 33.0, head.w, 18.0), &about, text::BODY_MEDIUM, s.on_surface_variant, Align::Start);
    if let Some(all) = all.as_ref().filter(|a| !a.is_empty()) {
        let w = ui.button_width("Play", true);
        if ui.button(id("list-play"), line.cut_left(w), "Play", Some(Icon::PLAY_ARROW), Emphasis::Filled).clicked {
            st.act(Act::Play(list.service, Some(list.id.clone()), all.clone(), 0));
        }
        line.cut_left(8.0);
    }
    if !list.id.starts_with("album:") {
        let other = if list.service == Service::Spotify { Service::YouTube } else { Service::Spotify };
        let label = format!("Copy to {}", other.name());
        let w = ui.button_width(&label, true);
        if line.w > w + 90.0 && ui.button(id("list-copy"), line.cut_left(w), &label, Some(Icon::SYNC), Emphasis::Tonal).clicked {
            st.act(Act::CopyList(list.clone()));
        }
        line.cut_left(8.0);
    }
    if list.own
        && list.id != LIKED
        && ui.icon_button(id("list-rename"), line.cut_left(40.0), Icon::EDIT, "Rename", Emphasis::Plain, None).clicked
    {
        st.act(Act::Rename(list.clone()));
    }
    let there = format!("Open in {}", list.service.name());
    if ui.icon_button(id("list-there"), line.cut_left(40.0), Icon::OPEN_IN_NEW, &there, Emphasis::Plain, None).clicked {
        st.act(Act::There(list.service, list.id.clone(), true));
    }
    if let Some(all) = loaded(ui, r, &load) {
        songs(ui, st, r, &list.id, list.service, &all, Some(list));
    }
}

fn simple_page(ui: &mut Ui, st: &mut Music, mut r: Rect, list: &str, title: &str) {
    let head = r.cut_top(48.0);
    ui.text(head.inset_xy(8.0, 0.0), title, text::TITLE_LARGE.emphasized(), ui.s.on_surface, Align::Start);
    let load = st.songs.get(&Music::key(Service::Spotify, list)).cloned().unwrap_or_default();
    if matches!(load, Load::Not) {
        return sign_in_first(ui, st, r);
    }
    if let Some(all) = loaded(ui, r, &load) {
        songs(ui, st, r, list, Service::Spotify, &all, None);
    }
}

fn queue_page(ui: &mut Ui, st: &mut Music, mut r: Rect) {
    let head = r.cut_top(48.0);
    ui.text(head.inset_xy(8.0, 0.0), "Next on Spotify", text::TITLE_LARGE.emphasized(), ui.s.on_surface, Align::Start);
    if let Some(all) = loaded(ui, r, &st.spotify_queue.clone()) {
        songs(ui, st, r, "queue", Service::Spotify, &all, None);
    }
}

// ---- playlists -----------------------------------------------------------------------------------

/// Cards with covers. Returns the one that was clicked.
fn grid(ui: &mut Ui, st: &mut Music, r: Rect, key: &str, lists: &[Playlist]) -> Option<Playlist> {
    let s = ui.s;
    let columns = (r.w / 176.0).floor().max(1.0);
    let w = r.w / columns;
    let h = w + 44.0;
    let rows = (lists.len() as f32 / columns).ceil();
    let mut chosen = None;
    ui.scroll(id(("grid", key)), r, rows * h, |ui, c| {
        for (i, list) in lists.iter().enumerate() {
            let at = rect(c.x + (i as f32 % columns) * w, c.y + (i as f32 / columns).floor() * h, w, h).inset(4.0);
            if at.bottom() < r.y || at.y > r.bottom() {
                continue;
            }
            let resp = ui.interact(id(("list-card", key, i)), at, Sense::CLICK, Info::button(&list.name));
            let t = ui.press_morph(&resp, shape::L_INCREASED, shape::M);
            ui.fill(at, t, if s.dark { s.surface_container } else { s.surface_bright });
            ui.state_layer(&resp, at, t, s.on_surface);
            let mut inner = at.inset(10.0);
            let square = inner.cut_top(inner.w);
            let icon = if list.id == LIKED { Icon::FAVORITE } else { Icon::QUEUE_MUSIC };
            cover(ui, st, square, list.art.as_deref(), icon, shape::M);
            // Which service it is from.
            let badge = rect(square.right() - 30.0, square.bottom() - 30.0, 24.0, 24.0);
            ui.fill(badge, 12.0, s.surface);
            ui.icon(badge, service_icon(list.service), 16.0, 1.0, s.primary);
            ui.text(rect(inner.x, inner.y + 5.0, inner.w, 18.0), &list.name, text::LABEL_LARGE, s.on_surface, Align::Start);
            let about = list.count.map_or(list.service.name().to_owned(), |n| format!("{n} songs"));
            ui.text(rect(inner.x, inner.y + 22.0, inner.w, 16.0), &about, text::LABEL_MEDIUM, s.on_surface_variant, Align::Start);
            if resp.clicked {
                chosen = Some(list.clone());
            }
            if resp.right_clicked {
                let mut change = vec![item(Icon::SYNC, "Copy to the other service", Act::CopyList(list.clone()))];
                if list.id.starts_with("album:") {
                    change.clear();
                } else if list.own && list.id != LIKED {
                    change.push(item(Icon::EDIT, "Rename", Act::Rename(list.clone())));
                }
                let there =
                    item(Icon::OPEN_IN_NEW, format!("Open in {}", list.service.name()), Act::There(list.service, list.id.clone(), true));
                st.menu = Some(Menu { at: ui.pointer().unwrap_or(at.center()), groups: vec![change, vec![there]] });
                ui.redraw();
            }
        }
    });
    chosen
}

fn library_page(ui: &mut Ui, st: &mut Music, mut r: Rect) {
    if st.accounts.is_empty() {
        return sign_in_first(ui, st, r);
    }
    let mut head = r.cut_top(56.0);
    let choices = [None, Some(Service::Spotify), Some(Service::YouTube)];
    let at = choices.iter().position(|c| *c == st.prefs.only).unwrap_or(0);
    if let Some(i) = ui.choice(id("music-only"), head.cut_left(360.0).centered(360.0, 40.0), &["All", "Spotify", "YouTube Music"], at) {
        st.prefs.only = choices[i];
    }
    let w = ui.button_width("New playlist", true);
    if head.w > w
        && ui.button(id("music-new"), head.cut_right(w).centered(w, 40.0), "New playlist", Some(Icon::ADD), Emphasis::Tonal).clicked
    {
        let service = st.prefs.only.filter(|s| st.accounts.contains_key(s)).or(st.accounts.keys().copied().next());
        st.naming = service.map(|s| (Naming::New(s, None), String::new()));
        ui.redraw();
    }
    r.cut_top(4.0);
    let mut all: Vec<Playlist> = vec![];
    let mut waiting = false;
    for service in Service::ALL.into_iter().filter(|s| st.prefs.only.is_none_or(|o| o == *s)) {
        match st.lists.get(&service) {
            Some(Load::Ready(lists)) => all.extend(lists.iter().cloned()),
            Some(Load::Waiting) => waiting = true,
            Some(Load::Failed(why)) => {
                let line = r.cut_top(32.0);
                let words = format!("{}: {why}", service.name());
                ui.text(line.inset_xy(8.0, 0.0), &words, text::BODY_MEDIUM, ui.s.error, Align::Start);
            }
            _ => {}
        }
    }
    let search = st.search.trim().to_lowercase();
    all.retain(|l| l.name.to_lowercase().contains(&search));
    if all.is_empty() && waiting {
        return spinner(ui, r.center());
    }
    if let Some(list) = grid(ui, st, r, "library", &all) {
        st.open_list(list);
        ui.redraw();
    }
}

fn albums_page(ui: &mut Ui, st: &mut Music, mut r: Rect) {
    let head = r.cut_top(48.0);
    ui.text(head.inset_xy(8.0, 0.0), "Saved albums", text::TITLE_LARGE.emphasized(), ui.s.on_surface, Align::Start);
    if let Some(all) = loaded(ui, r, &st.albums.clone()) {
        let search = st.search.trim().to_lowercase();
        let all: Vec<Playlist> = all.iter().filter(|l| l.name.to_lowercase().contains(&search)).cloned().collect();
        if let Some(list) = grid(ui, st, r, "albums", &all) {
            st.open_list(list);
            ui.redraw();
        }
    }
}

fn search_page(ui: &mut Ui, st: &mut Music, mut r: Rect) {
    if st.accounts.is_empty() {
        return sign_in_first(ui, st, r);
    }
    let shown: Vec<Service> = Service::ALL.into_iter().filter(|s| st.found.contains_key(s)).collect();
    if shown.is_empty() {
        return empty(ui, r.inset(24.0), Icon::SEARCH, "Search in both services", "YouTube allows about 100 searches in a day.");
    }
    if let Some(albums) = st.found_albums.ready().filter(|a| !a.is_empty() && r.h > 560.0) {
        let strip = r.cut_top(230.0);
        let count = ((strip.w / 176.0).floor() as usize).max(1);
        if let Some(list) = grid(ui, st, strip, "found-albums", &albums[..count.min(albums.len())]) {
            st.open_list(list);
            return ui.redraw();
        }
    }
    let w = (r.w - 12.0 * (shown.len() - 1) as f32) / shown.len() as f32;
    for service in shown {
        let mut part = r.cut_left(w);
        r.cut_left(12.0);
        let head = part.cut_top(40.0);
        ui.text(head.inset_xy(8.0, 0.0), service.name(), text::TITLE_MEDIUM, ui.s.primary, Align::Start);
        let load = st.found.get(&service).cloned().unwrap_or_default();
        if let Some(all) = loaded(ui, part, &load) {
            songs(ui, st, part, &format!("found-{service:?}"), service, &all, None);
        }
    }
}

// ---- the song that plays -------------------------------------------------------------------------

fn playing_page(ui: &mut Ui, st: &mut Music, r: Rect, now: Option<&Now>) {
    let Some(now) = now else {
        return empty(ui, r.inset(24.0), Icon::MUSIC_NOTE, "Nothing plays", "Play a song here, or in any other program on this computer.");
    };
    let own = st.scheme(now.cover.as_ref().map(|c| c.1));
    let s = own.as_ref().unwrap_or(ui.s);
    ui.with_shape(r, shape::XL, |ui| {
        ui.fill(r, shape::XL, s.surface_container);
        ui.glow(point(r.x + r.w * 0.2, r.y + r.h * 0.3), r.w * 0.6, s.primary_container.alpha(0.7));
        ui.glow(point(r.x + r.w * 0.9, r.y + r.h), r.w * 0.5, s.tertiary_container.alpha(0.6));
    });
    let mut inner = r.inset(28.0);
    let switch = rect(r.right() - 52.0, r.y + 12.0, 40.0, 40.0);
    let with_words = st.prefs.lyrics_shown;
    let mut left = if !with_words {
        inner
    } else if inner.w > 720.0 {
        let left = inner.cut_left(inner.w * 0.44);
        inner.cut_left(28.0);
        left
    } else {
        inner.cut_top(inner.h * 0.42)
    };
    let words = rect(left.x, left.bottom() - 60.0, left.w, 60.0);
    left.cut_bottom(76.0);
    let side = left.w.min(left.h).max(0.0);
    let grow = ui.spring(id("music-cover"), 0, if now.playing { 1.0 } else { 0.94 }, motion::SLOW_SPATIAL);
    let place = left.centered(side * grow, side * grow);
    if let Some((bitmap, _)) = &now.cover {
        ui.shadow(place, shape::XL, 0.7);
        ui.image(bitmap, place, shape::XL, 1.0);
    } else {
        ui.fill(place, shape::XL, s.primary_container);
        ui.icon(place, Icon::MUSIC_NOTE, side * 0.35, 1.0, s.on_primary_container);
    }
    ui.text(rect(words.x, words.y, words.w, 32.0), &now.title, text::HEADLINE_SMALL.emphasized(), s.on_surface, Align::Center);
    let by = if now.album.is_empty() { now.artist.clone() } else { format!("{} \u{b7} {}", now.artist, now.album) };
    ui.text(rect(words.x, words.y + 34.0, words.w, 22.0), &by, text::BODY_LARGE, s.on_surface_variant, Align::Center);
    if with_words {
        inner.cut_right(28.0);
        words_part(ui, st, inner, now, s);
    }
    if ui.icon_button(id("music-lyrics"), switch, Icon::LYRICS, "Lyrics", Emphasis::Tonal, Some(with_words)).clicked {
        st.prefs.lyrics_shown = !with_words;
        ui.redraw();
    }
}

fn words_part(ui: &mut Ui, st: &mut Music, r: Rect, now: &Now, s: &Scheme) {
    match &st.lyrics.1 {
        Load::Ready(found) if found.is_some() => {
            let at = lyrics::At { position: now.position, playing: now.playing, can_seek: now.can_seek };
            let words = found.as_ref().as_ref().unwrap();
            if let Some(to) = lyrics::view(ui, &now.title, words, &at, st.prefs.lyrics, s, r) {
                st.command(Command::Seek(to));
            }
        }
        Load::Waiting => spinner(ui, r.center()),
        Load::Failed(why) => empty(ui, r, Icon::LYRICS, "No lyrics now", why),
        _ if !st.prefs.lyrics_online => {
            let c = r.center();
            empty(
                ui,
                rect(r.x, r.y, r.w, r.h - 60.0),
                Icon::LYRICS,
                "Lyrics that move with the song",
                "Monet Music can ask the open library lrclib.net. It then sees the title, the artist and the length of what you play.",
            );
            let w = ui.button_width("Turn on", false);
            if ui.button(id("lyrics-on"), rect(c.x - w / 2.0, c.y + 64.0, w, 40.0), "Turn on", None, Emphasis::Filled).clicked {
                st.prefs.lyrics_online = true;
                st.find_lyrics();
            }
        }
        _ => empty(ui, r, Icon::LYRICS, "No lyrics", "The library does not have this song, or it has no words."),
    }
}

fn player_bar(ui: &mut Ui, st: &mut Music, r: Rect, now: Option<&Now>) {
    let Some(now) = now else { return };
    let own = st.scheme(now.cover.as_ref().map(|c| c.1));
    let s = own.as_ref().unwrap_or(ui.s);
    let r = rect(r.x + 12.0, r.y, r.w - 24.0, r.h - 12.0);
    ui.fill(r, shape::XL, s.surface_container_highest);
    let mut inner = r.inset_xy(12.0, 8.0);
    let side = (r.w * 0.27).clamp(150.0, 320.0);
    let mut left = inner.cut_left(side);
    let mut right = inner.cut_right(side);
    let on = s.on_surface;

    // The song. A click shows it large.
    let resp = ui.interact(id("bar-song"), left, Sense::CLICK, Info::button("Show what plays"));
    ui.state_layer(&resp, left, shape::L, on);
    if resp.clicked {
        st.go(Page::Playing);
        ui.redraw();
    }
    let art = left.cut_left(60.0).centered(52.0, 52.0);
    match &now.cover {
        Some((bitmap, _)) => ui.image(bitmap, art, shape::M, 1.0),
        None => {
            ui.fill(art, shape::M, s.primary);
            ui.icon(art, Icon::MUSIC_NOTE, 26.0, 1.0, s.on_primary);
        }
    }
    left.cut_left(8.0);
    let block = left.centered(left.w, 42.0);
    ui.text(rect(block.x, block.y, block.w, 22.0), &now.title, text::TITLE_SMALL.emphasized(), on, Align::Start);
    ui.text(rect(block.x, block.y + 22.0, block.w, 18.0), &now.artist, text::BODY_MEDIUM, on.alpha(0.78), Align::Start);

    // Buttons and the position.
    let buttons = inner.cut_top(38.0);
    let c = buttons.center();
    let mut button = |ui: &mut Ui, x: f32, icon: Icon, label: &str, enabled: bool, toggled: Option<bool>, command: Option<Command>| {
        let main = x == 0.0;
        let b = rect(c.x + x, c.y, 0.0, 0.0).inset_xy(if main { -28.0 } else { -18.0 }, -18.0);
        let info = toggled.map_or(Info::button(label), |t| Info::toggle(Role::Button, label, t));
        let resp = ui.interact(id(("bar", label)), b, if enabled { Sense::CLICK } else { Sense::HOVER }, info);
        let radius = ui.press_morph(&resp, if main && now.playing { shape::M } else { shape::FULL }, shape::S);
        let (back, front) = if main {
            (s.primary, s.on_primary)
        } else if toggled == Some(true) {
            (s.primary.alpha(0.2), on)
        } else {
            (s.primary.alpha(0.0), on)
        };
        ui.fill(b, radius, back);
        ui.state_layer(&resp, b, radius, front);
        ui.icon(b, icon, 24.0, 1.0, if enabled { front } else { front.alpha(0.38) });
        if resp.clicked
            && let Some(command) = command
        {
            st.command(command);
            ui.redraw();
        }
    };
    let (icon, label) = if now.playing { (Icon::PAUSE, "Pause") } else { (Icon::PLAY_ARROW, "Play") };
    button(ui, 0.0, icon, label, true, None, Some(Command::TogglePlay));
    button(ui, -54.0, Icon::SKIP_PREVIOUS, "Previous", now.can_prev, None, Some(Command::Previous));
    button(ui, 54.0, Icon::SKIP_NEXT, "Next", now.can_next, None, Some(Command::Next));
    let shuffle = now.shuffle.map(|on| Command::SetShuffle(!on));
    button(ui, -98.0, Icon::SHUFFLE, "Shuffle", shuffle.is_some(), now.shuffle, shuffle);
    let repeat = now.repeat.map(|r| {
        Command::SetRepeat(match r {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        })
    });
    let icon = if now.repeat == Some(Repeat::One) { Icon::REPEAT_ONE } else { Icon::REPEAT };
    button(ui, 98.0, icon, "Repeat", repeat.is_some(), now.repeat.map(|r| r != Repeat::Off), repeat);
    position(ui, st, inner, now, s);

    // The rest, as much as there is room for.
    let size = 36.0;
    let small = |ui: &mut Ui, right: &mut Rect, icon: Icon, label: &str, toggled: Option<bool>| {
        right.w >= size
            && ui
                .icon_button(id(("bar-more", label)), right.cut_right(size).centered(size, size), icon, label, Emphasis::Plain, toggled)
                .clicked
    };
    let spotify = st.accounts.contains_key(&Service::Spotify);
    if spotify && small(ui, &mut right, Icon::QUEUE_MUSIC, "Queue", None) {
        st.go(Page::Queue);
        ui.redraw();
    }
    let at = right.right() - size / 2.0;
    if spotify && small(ui, &mut right, Icon::SPEAKER, "Devices of Spotify", None) {
        let at = point(at - 100.0, r.y - 180.0);
        st.with(Service::Spotify, move |account, post| post.send(News::Devices(spotify::devices(account), at)));
    }
    if !st.accounts.is_empty() && small(ui, &mut right, Icon::FAVORITE_BORDER, "Like this song", None) {
        st.act(Act::SaveCurrent);
    }
    right.cut_right(8.0);
    if right.w > 90.0
        && let Some((_, level)) = st.mixer()
    {
        let line = right.cut_right(right.w.min(130.0));
        let mut line = line.centered(line.w, 32.0);
        ui.icon(line.cut_left(28.0), Icon::VOLUME_UP, 20.0, 1.0, on);
        if let Some(level) = ui.slider(id("bar-volume"), line.centered(line.w, 24.0), level, "Volume", None) {
            st.set_volume(level);
        }
    }
}

/// The line with the time at both ends.
fn position(ui: &mut Ui, st: &mut Music, r: Rect, now: &Now, s: &Scheme) {
    let Some(total) = now.length.filter(|d| !d.is_zero()) else { return };
    let color = s.on_surface_variant;
    let mut line = r;
    let (start, end) = (line.cut_left(56.0), line.cut_right(56.0));
    line = line.inset_xy(6.0, 0.0);
    let key = id("bar-position");
    let done = (now.position.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0);
    let info = Info { role: Role::Slider, label: "Position", toggled: None, value: Some(done) };
    let resp = ui.interact(key, line, if now.can_seek { Sense::DRAG } else { Sense::HOVER }, info);
    let mut at = done;
    // The player gets one jump, when the handle is let go.
    if let Some(p) = resp.drag.or(ui.pointer().filter(|_| resp.released)) {
        at = ((p.x - line.x) / line.w).clamp(0.0, 1.0);
        if resp.released && now.can_seek {
            st.command(Command::Seek(total.mul_f32(at)));
            ui.redraw();
        }
    }
    if resp.focus_visible && now.can_seek {
        let step = Duration::from_secs(5);
        for (code, to) in [(VK_LEFT, now.position.saturating_sub(step)), (VK_RIGHT, (now.position + step).min(total))] {
            if ui.take_key(code) {
                st.command(Command::Seek(to));
            }
        }
    }
    let x = line.x + line.w * at;
    let mid = line.center().y;
    let moves = now.playing && resp.drag.is_none() && st.prefs.wave && st.front;
    let calm = ui.spring(key, 1, if moves { 1.0 } else { 0.0 }, motion::DEFAULT_EFFECTS);
    let phase = now.position.as_secs_f32() * -std::f32::consts::PI;
    ui.wave(rect(line.x, line.y, (x - line.x - 5.0).max(0.0), line.h), 2.5 * calm, 28.0, phase, 4.0, s.primary);
    ui.fill(rect(x + 5.0, mid - 2.0, (line.right() - x - 5.0).max(0.0), 4.0), 2.0, s.primary.alpha(0.24));
    ui.fill(rect(x - 2.0, mid - 8.0, 4.0, 16.0), 2.0, s.primary);
    if resp.focus_visible {
        ui.stroke(rect(x - 6.0, mid - 12.0, 12.0, 24.0), 6.0, 2.0, s.secondary);
    }
    let shown = if resp.drag.is_some() { total.mul_f32(at) } else { now.position };
    ui.text(start, &duration_text(shown), text::LABEL_MEDIUM, color, Align::End);
    ui.text(end, &duration_text(total), text::LABEL_MEDIUM, color, Align::Start);
    if now.playing {
        ui.wake_after(Duration::from_millis(if moves && !ui.motion.reduced { 33 } else { 500 }));
    }
}

// ---- bringing playlists together -----------------------------------------------------------------

fn sync_page(ui: &mut Ui, st: &mut Music, mut r: Rect) {
    let s = ui.s;
    let mut head = r.cut_top(48.0);
    ui.text(
        head.cut_left(260.0).inset_xy(8.0, 0.0),
        "Bring playlists together",
        text::TITLE_LARGE.emphasized(),
        s.on_surface,
        Align::Start,
    );
    if let Some((done, all, stop)) = &st.busy {
        let w = ui.button_width("Stop", false);
        if ui.button(id("sync-stop"), head.cut_right(w).centered(w, 40.0), "Stop", None, Emphasis::Tonal).clicked {
            stop.store(true, Ordering::Relaxed);
        }
        head.cut_right(16.0);
        let line = head.cut_right(200.0_f32.min(head.w)).centered(200.0, 4.0);
        let t = ui.spring(id("sync-progress"), 0, *done as f32 / (*all).max(1) as f32, motion::DEFAULT_EFFECTS).clamp(0.0, 1.0);
        ui.fill(line, 2.0, s.secondary_container);
        ui.fill(rect(line.x, line.y, (line.w * t).max(4.0), 4.0), 2.0, s.primary);
        head.cut_right(12.0);
        ui.text(head, &format!("{done} of {all}"), text::BODY_MEDIUM, s.on_surface_variant, Align::End);
    }
    if st.review.is_some() {
        return review(ui, st, r);
    }
    if st.prefs.pairs.is_empty() {
        let help = "Open a playlist and choose \u{201c}Copy to\u{2026}\u{201d}. Songs are added on the other side and never removed.";
        return empty(ui, r.inset(24.0), Icon::SYNC, "No playlists belong together yet", help);
    }
    let mut act = None;
    let count = st.prefs.pairs.len();
    let free = st.busy.is_none();
    ui.scroll(id("sync-pairs"), r, count as f32 * 132.0, |ui, mut c| {
        for (i, pair) in st.prefs.pairs.iter_mut().enumerate() {
            let at = c.cut_top(124.0);
            c.cut_top(8.0);
            card(ui, at);
            let mut inner = at.inset(16.0);
            let mut line = inner.cut_top(40.0);
            let foot = inner.cut_bottom(40.0);
            let remove = line.cut_right(40.0);
            if ui.icon_button(id(("pair-off", i)), remove, Icon::LINK_OFF, "Forget this pair", Emphasis::Plain, None).clicked {
                act = Some((i, 2));
            }
            line.cut_right(8.0);
            let w = ui.button_width("Compare", true);
            let button = line.cut_right(w);
            ui.with_alpha(if free { 1.0 } else { 0.38 }, |ui| {
                if ui.button(id(("pair-go", i)), button, "Compare", Some(Icon::SYNC), Emphasis::Filled).clicked {
                    act = Some((i, 0));
                }
            });
            let names = format!("{}  \u{2013}  {}", pair.spotify_name, pair.youtube_name);
            ui.text(line, &names, text::TITLE_MEDIUM, s.on_surface, Align::Start);
            let mut foot = foot;
            let ways = [Way::ToYouTube, Way::ToSpotify, Way::Both];
            let chosen = ways.iter().position(|w| *w == pair.way).unwrap_or(0);
            let choice = foot.cut_left(400.0_f32.min(foot.w - 200.0));
            if let Some(n) = ui.choice(id(("pair-way", i)), choice, &["To YouTube", "To Spotify", "Both ways"], chosen) {
                pair.way = ways[n];
            }
            let switch = foot.cut_right(52.0).centered(52.0, 32.0);
            ui.switch(id(("pair-auto", i)), switch, "Add new songs by itself", &mut pair.auto);
            foot.cut_right(12.0);
            ui.text(foot, "Add new songs by itself", text::BODY_MEDIUM, s.on_surface_variant, Align::End);
        }
    });
    match act {
        Some((i, 0)) => st.compare(i, false),
        Some((i, _)) if st.busy.is_none() => {
            st.prefs.pairs.remove(i);
        }
        _ => {}
    }
}

/// What was found, for the user to look at before anything is added.
fn review(ui: &mut Ui, st: &mut Music, mut r: Rect) {
    let s = ui.s;
    let Some((_, plans)) = &mut st.review else { return };
    let mut foot = r.cut_bottom(56.0);
    card(ui, r);
    let chosen: usize = plans.iter().flat_map(|p| &p.1.steps).filter(|t| t.on).count();
    let there: usize = plans.iter().map(|p| p.1.there).sum();
    let missing = plans.iter().flat_map(|p| &p.1.steps).filter(|t| t.to.is_none()).count();
    let stopped = plans.iter().find_map(|p| p.1.stopped.clone());
    let rows: Vec<(usize, usize)> = plans.iter().enumerate().flat_map(|(p, plan)| (0..plan.1.steps.len()).map(move |i| (p, i))).collect();
    let view = r.inset(8.0);
    if rows.is_empty() {
        empty(ui, r.inset(24.0), Icon::TASK_ALT, "Nothing is missing", "Every song is on both sides already.");
    }
    ui.scroll(id("sync-review"), view, rows.len() as f32 * 52.0, |ui, c| {
        let first = ((view.y - c.y) / 52.0).max(0.0) as usize;
        for (n, (p, i)) in rows.iter().enumerate().skip(first).take((view.h / 52.0) as usize + 2) {
            let (service, plan) = &mut plans[*p];
            let step = &mut plan.steps[*i];
            let at = rect(c.x, c.y + n as f32 * 52.0, c.w, 52.0);
            let mut inner = at.inset_xy(12.0, 0.0);
            let info = Info::toggle(Role::CheckBox, &step.from.title, step.on);
            let resp = ui.interact(id(("step", n)), at, if step.to.is_some() { Sense::CLICK } else { Sense::HOVER }, info);
            ui.state_layer(&resp, at, shape::M, s.on_surface);
            if resp.clicked {
                step.on = !step.on;
            }
            let tick = inner.cut_left(24.0).centered(22.0, 22.0);
            if step.on {
                ui.fill(tick, shape::XS, s.primary);
                ui.icon(tick, Icon::CHECK, 18.0, 1.0, s.on_primary);
            } else {
                ui.stroke(tick, shape::XS, 2.0, if step.to.is_some() { s.outline } else { s.outline_variant });
            }
            inner.cut_left(14.0);
            let mut two = |r: Rect, title: &str, sub: &str, color| {
                let b = r.centered(r.w, 38.0);
                ui.text(rect(b.x, b.y, b.w, 20.0), title, text::BODY_LARGE, color, Align::Start);
                ui.text(rect(b.x, b.y + 20.0, b.w, 17.0), sub, text::BODY_SMALL, s.on_surface_variant, Align::Start);
            };
            let half = inner.w / 2.0 - 20.0;
            two(inner.cut_left(half), &step.from.title, &step.from.artist, s.on_surface);
            let arrow = inner.cut_left(40.0);
            match &step.to {
                Some((to, sure)) => {
                    let mark = if *sure >= sync::SURE { to.artist.clone() } else { format!("{} \u{b7} not sure", to.artist) };
                    two(inner, &to.title, &mark, s.on_surface);
                }
                None => two(inner, "Not found", service.name(), s.error),
            }
            ui.icon(arrow, Icon::ARROW_FORWARD, 20.0, 0.0, s.on_surface_variant);
        }
    });
    foot.cut_top(12.0);
    let label = format!("Add {chosen} songs");
    let w = ui.button_width(&label, true);
    let (mut go, mut away) = (false, false);
    if chosen > 0 {
        go = ui.button(id("sync-add"), foot.cut_right(w), &label, Some(Icon::PLAYLIST_ADD), Emphasis::Filled).clicked;
        foot.cut_right(8.0);
    }
    let w = ui.button_width("Back", false);
    away |= ui.button(id("sync-back"), foot.cut_right(w), "Back", None, Emphasis::Plain).clicked;
    foot.cut_right(12.0);
    let mut words = format!("{there} songs are there already, {missing} were not found.");
    if let Some(why) = stopped {
        words = format!("{words} Not all were looked for: {why}");
    }
    ui.paragraph(foot.inset_xy(8.0, 0.0), &words, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, 2);
    if away {
        st.review = None;
        ui.redraw();
    } else if go {
        st.add_reviewed();
        ui.redraw();
    }
}

// ---- questions -----------------------------------------------------------------------------------

/// A dialog in the middle. Returns its inside.
fn dialog(ui: &mut Ui, w: f32, h: f32, title: &str) -> Rect {
    let s = ui.s;
    let shade = Info { role: Role::GenericContainer, label: "", toggled: None, value: None };
    ui.interact(id("music-shade"), ui.bounds, Sense::CLICK, shade);
    ui.fill(ui.bounds, 0.0, s.scrim.alpha(0.32));
    let r = ui.bounds.centered(w, h.min(ui.bounds.h - 48.0));
    ui.shadow(r, shape::XL, 1.0);
    ui.fill(r, shape::XL, s.surface_container_high);
    let mut inner = r.inset(24.0);
    ui.text(inner.cut_top(32.0), title, text::HEADLINE_SMALL, s.on_surface, Align::Start);
    inner.cut_top(16.0);
    inner
}

fn naming(ui: &mut Ui, st: &mut Music) {
    let Some((what, mut name)) = st.naming.take() else { return };
    let title = match &what {
        Naming::New(service, _) => format!("New playlist on {}", service.name()),
        Naming::Rename(_) => "Rename the playlist".into(),
    };
    let mut inner = dialog(ui, 440.0, 200.0, &title);
    let field = inner.cut_top(48.0);
    ui.fill(field, 24.0, ui.s.surface_container_highest);
    if ui.mem.focus != id("music-name") && !ui.is_typing() {
        ui.mem.focus = id("music-name");
    }
    let yes_key = ui.take_key(VK_RETURN);
    let no_key = ui.take_key(VK_ESCAPE);
    ui.edit(id("music-name"), field.inset_xy(20.0, 0.0), &mut name, "Name", text::BODY_LARGE);
    let mut foot = inner.cut_bottom(40.0);
    let w = ui.button_width("Save", false);
    let yes = ui.button(id("name-yes"), foot.cut_right(w), "Save", None, Emphasis::Filled).clicked || yes_key;
    foot.cut_right(8.0);
    let w = ui.button_width("Cancel", false);
    let no = ui.button(id("name-no"), foot.cut_right(w), "Cancel", None, Emphasis::Plain).clicked || no_key;
    let trimmed = name.trim().to_owned();
    if yes && !trimmed.is_empty() {
        st.named(what, trimmed);
        ui.redraw();
    } else if no {
        ui.redraw();
    } else {
        st.naming = Some((what, name));
    }
}

fn pick(ui: &mut Ui, st: &mut Music) {
    let Some((what, search)) = st.pick.take() else { return };
    let other = |s: Service| if s == Service::Spotify { Service::YouTube } else { Service::Spotify };
    let title = match &what {
        Pick::Add(..) => "Add to a playlist".to_owned(),
        Pick::Copy(list) => format!("Copy to {}", other(list.service).name()),
    };
    let mut inner = dialog(ui, 480.0, 560.0, &title);
    let only = if let Pick::Copy(list) = &what { Some(other(list.service)) } else { None };
    if let Some(service) = only.filter(|s| !st.accounts.contains_key(s)) {
        st.notice.say(format!("Sign in to {} in the settings first.", service.name()));
        return ui.redraw();
    }
    let lists: Vec<Playlist> = Service::ALL
        .into_iter()
        .filter(|s| only.is_none_or(|o| o == *s))
        .filter_map(|s| st.lists.get(&s)?.ready())
        .flat_map(|l| l.iter().filter(|l| l.own).cloned().collect::<Vec<_>>())
        .collect();
    let mut foot = inner.cut_bottom(40.0);
    inner.cut_bottom(12.0);
    let w = ui.button_width("Cancel", false);
    let no = ui.button(id("pick-no"), foot.cut_right(w), "Cancel", None, Emphasis::Plain).clicked || ui.take_key(VK_ESCAPE);
    let mut chosen: Option<Option<Playlist>> = None;
    let s = ui.s;
    ui.scroll(id("pick-list"), inner, (lists.len() + 1) as f32 * 52.0, |ui, c| {
        for i in 0..=lists.len() {
            let at = rect(c.x, c.y + i as f32 * 52.0, c.w, 52.0);
            if at.bottom() < inner.y || at.y > inner.bottom() {
                continue;
            }
            let list = i.checked_sub(1).map(|i| &lists[i]);
            let name = list.map_or("New playlist", |l| &l.name);
            let resp = ui.interact(id(("pick", i)), at, Sense::CLICK, Info::button(name));
            ui.state_layer(&resp, at, shape::M, s.on_surface);
            let mut line = at.inset_xy(8.0, 0.0);
            let square = line.cut_left(40.0).centered(40.0, 40.0);
            match list {
                Some(l) => cover(ui, st, square, l.art.as_deref(), service_icon(l.service), shape::S),
                None => {
                    ui.fill(square, shape::S, s.primary_container);
                    ui.icon(square, Icon::ADD, 24.0, 1.0, s.on_primary_container);
                }
            }
            line.cut_left(12.0);
            if let Some(l) = list {
                ui.text(line.cut_right(110.0), l.service.name(), text::BODY_MEDIUM, s.on_surface_variant, Align::End);
            }
            ui.text(line, name, text::BODY_LARGE, s.on_surface, Align::Start);
            if resp.clicked {
                chosen = Some(list.cloned());
            }
        }
    });
    match (chosen, what) {
        (Some(to), Pick::Copy(list)) => st.pair(list, to),
        (Some(Some(to)), Pick::Add(from, song)) => st.add_to(from, song, to),
        (Some(None), Pick::Add(from, song)) => st.naming = Some((Naming::New(from, Some(song)), String::new())),
        (None, what) if !no => {
            st.pick = Some((what, search));
            return;
        }
        _ => {}
    }
    ui.redraw();
}

// ---- settings ------------------------------------------------------------------------------------

fn settings_page(ui: &mut Ui, st: &mut Music, r: Rect) {
    let view = rect(r.x, r.y, r.w, r.h);
    let width = r.w.min(760.0);
    let account = |st: &Music, s: Service| {
        if st.accounts.contains_key(&s) { ROW + 2.0 } else { 70.0 + (3 + usize::from(s == Service::YouTube)) as f32 * (ROW + 2.0) }
    };
    let accounts: f32 = Service::ALL.iter().map(|s| account(st, *s) + 48.0).sum();
    let height = accounts + 3.0 * 48.0 + 9.0 * (ROW + 2.0) + 2.0 * 86.0 + 2.0 * (ROW + 2.0) + 40.0;
    ui.scroll(id("music-settings"), view, height, |ui, c| {
        let mut c = rect(c.x + (c.w - width).max(0.0) / 2.0, c.y, width - 12.0, c.h);
        for service in Service::ALL {
            account_part(ui, st, &mut c, service);
        }
        heading(ui, &mut c, "Lyrics");
        let mut rows = group(&mut c, 6, 4.0 * ROW + 2.0 * 84.0);
        let about = "Asks lrclib.net with the title, artist and length of what plays";
        if switch_row(ui, &mut rows, Icon::PUBLIC, "From the open library LRCLIB", about, &mut st.prefs.lyrics_online) {
            st.find_lyrics();
        }
        let l = &mut st.prefs.lyrics;
        switch_row(ui, &mut rows, Icon::ANIMATION, "Fill word by word", "Where the library knows the time of each word", &mut l.words);
        switch_row(ui, &mut rows, Icon::BLUR_ON, "Other lines fade", "", &mut l.fade);
        switch_row(ui, &mut rows, Icon::TUNE, "In the middle", "Instead of at the left", &mut l.centered);
        let mut size = f32::from(l.size);
        let names = ["Small", "Medium", "Large", "Very large"];
        slider_row(ui, &mut rows, Icon::TEXT_FIELDS, "Size", &mut size, (0.0, 3.0), 1.0, |v| names[(v as usize).min(3)].into());
        l.size = size as u8;
        let mut shift = l.shift as f32;
        slider_row(ui, &mut rows, Icon::SCHEDULE, "Earlier or later", &mut shift, (-2000.0, 2000.0), 100.0, |v| match v as i32 {
            0 => "As they are".into(),
            v if v > 0 => format!("{:.1} s earlier", v as f32 / 1000.0),
            v => format!("{:.1} s later", v as f32 / -1000.0),
        });
        l.shift = shift as i32;

        heading(ui, &mut c, "Look");
        let mut rows = group(&mut c, 4, 4.0 * ROW);
        let p = &mut st.prefs;
        switch_row(ui, &mut rows, Icon::IMAGE, "Covers", "Loaded from the servers of the two services", &mut p.covers);
        switch_row(ui, &mut rows, Icon::PALETTE, "Colours of the cover", "For the player and the page of the song", &mut p.cover_colors);
        switch_row(ui, &mut rows, Icon::GRAPHIC_EQ, "Moving wave", "In the line with the position", &mut p.wave);
        switch_row(ui, &mut rows, Icon::VIEW_AGENDA, "Narrow lists", "More songs at once", &mut p.compact);

        heading(ui, &mut c, "Playing");
        let mut rows = group(&mut c, 1, ROW);
        let about = "Songs open in Spotify itself, which needs no Premium";
        switch_row(ui, &mut rows, Icon::OPEN_IN_NEW, "Open songs in Spotify", about, &mut st.prefs.open_there);
    });
}

#[allow(clippy::too_many_arguments)]
fn field_row(ui: &mut Ui, rows: &mut Rows, key: (&str, Service), icon: Icon, title: &str, hint: &str, value: &mut String, secret: bool) {
    let mut inner = row(ui, rows, ROW).inset_xy(16.0, 0.0);
    ui.icon(inner.cut_left(24.0), icon, 24.0, 1.0, ui.s.on_surface_variant);
    inner.cut_left(16.0);
    let w = inner.w * 0.68;
    let field = inner.cut_right(w).centered(w, 44.0);
    ui.text(inner, title, text::BODY_LARGE, ui.s.on_surface, Align::Start);
    ui.fill(field, 22.0, ui.s.surface_container_highest);
    ui.edit_as(id(("account-field", key)), field.inset_xy(18.0, 0.0), value, hint, text::BODY_LARGE, secret);
}

fn account_part(ui: &mut Ui, st: &mut Music, c: &mut Rect, service: Service) {
    let s = ui.s;
    heading(ui, c, service.name());
    if st.accounts.contains_key(&service) {
        let mut rows = group(c, 1, ROW);
        let mut r = row(ui, &mut rows, ROW);
        r.cut_right(16.0);
        let w = ui.button_width("Sign out", true);
        if ui.button(id(("sign-out", service)), r.cut_right(w).centered(w, 40.0), "Sign out", Some(Icon::LOGOUT), Emphasis::Tonal).clicked {
            st.sign_out(service);
        }
        ui.row_content(
            r,
            Some(Icon::ACCOUNT_CIRCLE),
            "Signed in",
            Some("The key is in the Credential Manager of Windows"),
            s.on_surface,
            s.on_surface_variant,
        );
        return;
    }
    let (help, page) = match service {
        Service::Spotify => (
            "Spotify gives access only to programs that are registered there. Make an app on its page for developers, enter the address \
             below as its Redirect URI, choose Web API, and copy the Client ID. Spotify asks for Premium for this.",
            "https://developer.spotify.com/dashboard",
        ),
        Service::YouTube => (
            "Google gives access only to programs that are registered there. Make a project, turn on the YouTube Data API v3, add yourself \
             as a test user, and make an OAuth client of the type Desktop app. Copy its Client ID and its secret.",
            "https://console.cloud.google.com/apis/credentials",
        ),
    };
    ui.paragraph(c.cut_top(70.0).inset_xy(4.0, 0.0), help, text::BODY_MEDIUM, s.on_surface_variant, Align::Start, 4);
    let count = 3 + usize::from(service == Service::YouTube);
    let mut rows = group(c, count, count as f32 * ROW);
    let mut r = row(ui, &mut rows, ROW);
    r.cut_right(16.0);
    let w = ui.button_width("Open", true);
    if ui.button(id(("register", service)), r.cut_right(w).centered(w, 40.0), "Open", Some(Icon::OPEN_IN_NEW), Emphasis::Tonal).clicked {
        let _ = apps::open(page);
    }
    if service == Service::Spotify {
        r.cut_right(8.0);
        let w = ui.button_width("Copy", true);
        if ui.button(id("copy-redirect"), r.cut_right(w).centered(w, 40.0), "Copy", Some(Icon::CONTENT_COPY), Emphasis::Plain).clicked {
            st.act(Act::Copy(auth::REDIRECT.into()));
        }
    }
    let sub = if service == Service::Spotify { auth::REDIRECT } else { "Pages of Google for developers" };
    ui.row_content(r, Some(Icon::APP_REGISTRATION), "Register once", Some(sub), s.on_surface, s.on_surface_variant);
    let fields = st.fields.entry(service).or_default();
    field_row(ui, &mut rows, ("id", service), Icon::VPN_KEY, "Client ID", "Paste it here", &mut fields.0, false);
    if service == Service::YouTube {
        field_row(ui, &mut rows, ("secret", service), Icon::LOCK, "Client secret", "Paste it here", &mut fields.1, true);
    }
    let mut r = row(ui, &mut rows, ROW);
    r.cut_right(16.0);
    let waits = st.signing.as_ref().is_some_and(|w| w.0 == service);
    let label = if waits { "Stop" } else { "Sign in" };
    let w = ui.button_width(label, true);
    let icon = if waits { Icon::CLOSE } else { Icon::LOGIN };
    if ui.button(id(("sign-in", service)), r.cut_right(w).centered(w, 40.0), label, Some(icon), Emphasis::Filled).clicked {
        match &st.signing {
            Some((_, stop)) if waits => stop.store(true, Ordering::Relaxed),
            Some(_) => st.notice.say("Finish the other sign-in first."),
            None => st.sign_in(service),
        }
    }
    let sub = if waits { "Waiting for your browser\u{2026}" } else { "In your browser. Monet never sees your password" };
    ui.row_content(r, Some(Icon::ACCOUNT_CIRCLE), "Sign in", Some(sub), s.on_surface, s.on_surface_variant);
}
