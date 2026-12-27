//! Lyrics from files that the user has (`.lrc`), and from the open library LRCLIB once the user has allowed that.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use monet_material::{Scheme, motion, text};
use monet_music::lrclib;
use monet_ui::{Align, Info, Rect, Sense, Ui, id, rect};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lyrics {
    /// With the time at which a line begins. All zero when the file has no times.
    pub lines: Vec<(Duration, String)>,
    pub is_timed: bool,
    /// For each line the time of each of its words, or empty.
    pub words: Vec<Vec<(Duration, String)>>,
}

/// How they look and move.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Looks {
    /// 0 to 3.
    pub size: u8,
    pub centered: bool,
    /// Fills word by word where the times are known.
    pub words: bool,
    /// Lines far from the current one fade.
    pub fade: bool,
    /// Milliseconds. More means earlier.
    pub shift: i32,
}

impl Default for Looks {
    fn default() -> Self {
        Self { size: 1, centered: false, words: true, fade: true, shift: 0 }
    }
}

/// `[01:02.50]` or `[01:02]`, in milliseconds.
fn stamp(tag: &str) -> Option<i64> {
    let (minutes, seconds) = tag.split_once(':')?;
    let seconds: f64 = seconds.replace(':', ".").parse().ok()?;
    let minutes: i64 = minutes.trim().parse().ok()?;
    (minutes >= 0 && (0.0..=60.0).contains(&seconds)).then(|| minutes * 60_000 + (seconds * 1000.0).round() as i64)
}

/// No song has more lines, and each one is measured for drawing.
const MOST: usize = 2000;

fn parse(words: &str) -> Lyrics {
    let (mut timed, mut plain, mut shift) = (vec![], vec![], 0i64);
    for line in words.lines().take(MOST) {
        let mut rest = line.trim();
        let mut times = vec![];
        let mut is_note = false;
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            if let Some(time) = stamp(tag) {
                times.push(time);
            } else if let Some((name, value)) = tag.split_once(':') {
                // Who wrote it, and such. A positive shift means earlier.
                is_note = true;
                if name.eq_ignore_ascii_case("offset") {
                    shift = value.trim().parse().unwrap_or(0);
                }
            } else {
                break;
            }
            rest = after.trim_start();
        }
        if times.is_empty() {
            if !is_note {
                plain.push((Duration::ZERO, rest.to_owned()));
            }
        } else {
            timed.extend(times.into_iter().map(|t| (t, rest.to_owned())));
        }
    }
    if timed.is_empty() {
        return Lyrics { lines: plain, ..Default::default() };
    }
    timed.sort_by_key(|l| l.0);
    let lines = timed.into_iter().map(|(t, l)| (Duration::from_millis((t - shift).max(0) as u64), l)).collect();
    Lyrics { lines, is_timed: true, words: vec![] }
}

/// Only letters and digits, small, with one space between words. What is in brackets is often "Live" or "Remastered".
fn plain(name: &str) -> String {
    let mut depth = 0;
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            c if depth == 0 && c.is_alphanumeric() => out.push(c),
            // As in "don't".
            '\'' | '’' => {}
            _ if !out.ends_with(' ') => out.push(' '),
            _ => {}
        }
    }
    out.trim().to_owned()
}

/// How well a file name fits a song. The title has to be in it as whole words.
fn score(file: &str, title: &str, artist: &str) -> u32 {
    let (file, title, artist) = (format!(" {} ", plain(file)), plain(title), plain(artist));
    if title.is_empty() || !file.contains(&format!(" {title} ")) {
        return 0;
    }
    match () {
        () if !artist.is_empty() && file.contains(&format!(" {artist} ")) => 3,
        // Only the title: right when nothing else is in the name.
        () if file.trim() == title => 1,
        () => 0,
    }
}

/// Looks through the folder, three levels deep. Not for the thread of the window.
pub fn find(folder: &Path, title: &str, artist: &str) -> Option<Lyrics> {
    let mut best: Option<(u32, PathBuf)> = None;
    let mut waiting = vec![(folder.to_owned(), 0)];
    let mut seen = 0;
    'all: while let Some((folder, depth)) = waiting.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 50_000 {
                break 'all;
            }
            let path = entry.path();
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if depth < 3 {
                    waiting.push((path, depth + 1));
                }
            } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lrc")) {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                let now = score(&name, title, artist);
                if now > best.as_ref().map_or(0, |b| b.0) {
                    best = Some((now, path));
                }
            }
        }
    }
    let file = best?.1;
    if std::fs::metadata(&file).ok()?.len() > 1 << 20 {
        return None;
    }
    let lyrics = parse(&monet_platform::compare::text_of(&std::fs::read(file).ok()?)?);
    (!lyrics.lines.is_empty()).then_some(lyrics)
}

/// The line that is sung at a time.
fn line_at(lyrics: &Lyrics, time: Duration) -> Option<usize> {
    lyrics.lines.partition_point(|l| l.0 <= time).checked_sub(1).filter(|_| lyrics.is_timed)
}

/// Title and artist as a library knows them. Videos have both in the title, and say what kind of video they are.
pub fn tidy(title: &str, artist: &str) -> (String, String) {
    const NOISE: [&str; 7] = ["official", "video", "audio", "lyric", "visualizer", "visualiser", "remaster"];
    let mut name = title.to_owned();
    for (open, close) in [('(', ')'), ('[', ']')] {
        while let Some(at) = name.char_indices().filter(|c| c.1 == open).map(|c| c.0).find(|at| {
            let inside = name[*at..].split(close).next().unwrap_or("").to_lowercase();
            NOISE.iter().any(|n| inside.contains(n))
        }) {
            let end = name[at..].find(close).map_or(name.len(), |e| at + e + close.len_utf8());
            name.replace_range(at..end, "");
        }
    }
    let artist = artist.strip_suffix(" - Topic").or(artist.strip_suffix("VEVO")).unwrap_or(artist);
    match name.split_once(" - ") {
        // "Artist - Title", which is only sure when the artist is there again or nobody is named.
        Some((a, b)) if artist.is_empty() || plain(a).contains(&plain(artist)) || plain(artist).contains(&plain(a)) => {
            (b.trim().to_owned(), a.trim().to_owned())
        }
        _ => (name.trim().to_owned(), artist.trim().to_owned()),
    }
}

/// Files of the user first, then the library if it is allowed. Waits for both. The error is why the library gave nothing.
pub fn look(
    folder: &Path,
    online: bool,
    (title, artist, album): (&str, &str, &str),
    length: Option<Duration>,
) -> Result<Option<Lyrics>, String> {
    if !folder.as_os_str().is_empty()
        && let Some(found) = find(folder, title, artist)
    {
        return Ok(Some(found));
    }
    if !online || title.is_empty() {
        return Ok(None);
    }
    let (name, by) = tidy(title, artist);
    let mut found = lrclib::find(&name, &by, album, length).map_err(|e| e.to_string())?;
    if found.is_none()
        && let Some((a, b)) = name.split_once(" - ")
    {
        found = lrclib::find(b, a, "", length).map_err(|e| e.to_string())?;
    }
    Ok(found.and_then(from_library))
}

fn from_library(found: lrclib::Found) -> Option<Lyrics> {
    if !found.words.is_empty() {
        let lines =
            found.words.iter().take(MOST).map(|l| (l[0].0, l.iter().map(|w| &*w.1).collect::<String>().trim().to_owned())).collect();
        return Some(Lyrics { lines, is_timed: true, words: found.words });
    }
    let lyrics = parse(if found.synced.is_empty() { &found.plain } else { &found.synced });
    (!lyrics.lines.is_empty()).then_some(lyrics)
}

/// How much of a word is sung, from 0 to 1.
fn sung(words: &[(Duration, String)], i: usize, end: Duration, now: Duration) -> f32 {
    let start = words[i].0;
    let next = words.get(i + 1).map_or(end, |w| w.0);
    // The last word of a line must not stretch over the pause after it.
    let length = next.saturating_sub(start).clamp(Duration::from_millis(80), Duration::from_millis(1500));
    (now.saturating_sub(start).as_secs_f32() / length.as_secs_f32()).clamp(0.0, 1.0)
}

/// Where the words of a line go: row and distance from the left, and the width of each row.
fn wrap(widths: &[f32], room: f32) -> (Vec<(usize, f32)>, Vec<f32>) {
    let (mut places, mut rows) = (vec![], vec![0.0]);
    for w in widths {
        if *rows.last().unwrap() > 0.0 && rows.last().unwrap() + w > room {
            rows.push(0.0);
        }
        let row = rows.len() - 1;
        places.push((row, rows[row]));
        rows[row] += w;
    }
    (places, rows)
}

/// The song that they belong to.
pub struct At {
    pub position: Duration,
    pub playing: bool,
    pub can_seek: bool,
}

/// Draws them and follows the song. Returns the time that was clicked.
pub fn view(ui: &mut Ui, key: &str, lyrics: &Lyrics, at: &At, looks: Looks, s: &Scheme, r: Rect) -> Option<Duration> {
    let style =
        [text::TITLE_MEDIUM, text::TITLE_LARGE, text::HEADLINE_SMALL, text::HEADLINE_LARGE][usize::from(looks.size.min(3))].emphasized();
    let shift = Duration::from_millis(u64::from(looks.shift.unsigned_abs()));
    let position = if looks.shift < 0 { at.position.saturating_sub(shift) } else { at.position + shift };
    let align = if looks.centered { Align::Center } else { Align::Start };
    let words_of = |i: usize| lyrics.words.get(i).filter(|w| !w.is_empty() && looks.words);
    let room = r.w - 24.0;
    let row_height = ui.paragraph_height(room, "Ay", style, 1);
    // Lines keep their height while they are sung, so both ways of drawing have to agree on it.
    let layout = |ui: &Ui, i: usize| {
        words_of(i).map(|words| {
            let widths: Vec<f32> = words.iter().map(|w| ui.gfx.measure(&w.1.replace(' ', "\u{a0}"), style)).collect();
            (wrap(&widths, room), widths)
        })
    };
    let shown = |words: &str| if words.is_empty() { "\u{266a}".to_owned() } else { words.to_owned() };
    let gap = row_height * 0.55;
    let heights: Vec<f32> = (0..lyrics.lines.len())
        .map(|i| {
            let text = match layout(ui, i) {
                Some(((_, rows), _)) => rows.len() as f32 * row_height,
                None => ui.paragraph_height(room, &shown(&lyrics.lines[i].1), style, 4),
            };
            text + gap
        })
        .collect();
    let height: f32 = heights.iter().sum::<f32>() + if lyrics.is_timed { r.h * 0.5 } else { 0.0 };
    let now = line_at(lyrics, position);
    let scroll = id(("lyrics", key));
    // Follows the song, but not while somebody looks at another place.
    let looking = ui.pointer().is_some_and(|p| r.contains(p)) && ui.is_scrolling(scroll);
    if let Some(now) = now
        && !looking
    {
        let top: f32 = heights[..now].iter().sum();
        ui.scroll_to(scroll, (top + heights[now] / 2.0 - r.h * 0.38).clamp(0.0, (height - r.h).max(0.0)));
    }
    let mut chosen = None;
    let mut moves = false;
    ui.scroll(scroll, r, height, |ui, c| {
        let mut y = c.y;
        for (i, ((time, line), h)) in lyrics.lines.iter().zip(&heights).enumerate() {
            let area = rect(c.x, y, r.w, *h);
            y += h;
            if area.bottom() < r.y || area.y > r.bottom() {
                continue;
            }
            let part = id(("lyrics-line", key, i));
            let current = now == Some(i);
            let on = ui.spring(part, 0, if current || !lyrics.is_timed { 1.0 } else { 0.0 }, motion::DEFAULT_EFFECTS).clamp(0.0, 1.0);
            let label = shown(line);
            if lyrics.is_timed && at.can_seek {
                let resp = ui.interact(part, area, Sense::CLICK, Info::button(&label));
                ui.state_layer(&resp, area.inset_xy(0.0, 2.0), monet_material::shape::M, s.on_surface);
                if resp.clicked {
                    chosen = Some(*time);
                }
            }
            let far = now.map_or(0, |n| n.abs_diff(i)) as f32;
            let rest = if looks.fade { (0.62 - far * 0.07).max(0.26) } else { 0.62 };
            let (soft, full) = (s.on_surface.alpha(rest), s.on_surface);
            let inner = rect(area.x + 12.0, area.y + gap / 2.0, room, area.h - gap);
            // The line that is sung comes a little closer.
            let origin = if looks.centered { inner.center() } else { monet_ui::point(inner.x, inner.center().y) };
            ui.with_scale(1.0 - 0.04 * (1.0 - on), origin, |ui| match layout(ui, i).filter(|_| lyrics.is_timed) {
                Some(((places, rows), widths)) => {
                    let words = &lyrics.words[i];
                    let end = lyrics.lines.get(i + 1).map_or(*time + Duration::from_secs(5), |l| l.0);
                    for (w, ((row, x), width)) in places.iter().zip(&widths).enumerate() {
                        let left = if looks.centered { (room - rows[*row]) / 2.0 } else { 0.0 };
                        // A little wider, or rounding would cut the word.
                        let spot = rect(inner.x + left + x, inner.y + *row as f32 * row_height, width + 2.0, row_height);
                        let word = words[w].1.replace(' ', "\u{a0}");
                        ui.text(spot, &word, style, soft, Align::Start);
                        let done = if current { sung(words, w, end, position) } else { 0.0 };
                        moves |= current && done < 1.0;
                        if done > 0.0 && on > 0.0 {
                            ui.with_clip(rect(spot.x, spot.y, width * done, spot.h), |ui| {
                                ui.text(spot, &word, style, full.alpha(on), Align::Start);
                            });
                        }
                    }
                }
                None => {
                    ui.paragraph(inner, &label, style, soft.lerp(full, on), align, 4);
                }
            });
        }
    });
    if at.playing && lyrics.is_timed {
        if moves && !ui.motion.reduced {
            ui.wake_after(Duration::from_millis(16));
        } else if let Some(next) = lyrics.lines.iter().map(|l| l.0).find(|t| *t > position) {
            ui.wake_after((next - position).min(Duration::from_secs(1)));
        }
    }
    chosen.map(|t| if looks.shift < 0 { t + shift } else { t.saturating_sub(shift) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_with_and_without_times() {
        let l = parse("[ar:Somebody]\n[offset:500]\n[00:02.50][00:10.00]Again\n[00:01]First\n\n[00:04.00]\n");
        let ms = |l: &Lyrics| l.lines.iter().map(|(t, w)| (t.as_millis(), w.clone())).collect::<Vec<_>>();
        assert!(l.is_timed);
        assert_eq!(ms(&l), [(500, "First".into()), (2000, "Again".into()), (3500, String::new()), (9500, "Again".into())]);
        assert_eq!(
            (line_at(&l, Duration::ZERO), line_at(&l, Duration::from_secs(3)), line_at(&l, Duration::from_secs(99))),
            (None, Some(1), Some(3))
        );
        let l = parse("One\n[Chorus]\nTwo");
        assert!(!l.is_timed && l.lines.len() == 3 && line_at(&l, Duration::from_secs(1)).is_none());
    }

    #[test]
    fn names_of_videos() {
        let n = |a, b| tidy(a, b);
        assert_eq!(n("Some Body - Song (Official Video)", "Some Body"), ("Song".into(), "Some Body".into()));
        assert_eq!(n("Song [Lyric Video]", "Some Body - Topic"), ("Song".into(), "Some Body".into()));
        assert_eq!(n("Song (Live) - Part 2", "X"), ("Song (Live) - Part 2".into(), "X".into()));
        assert_eq!(n("Song (Official", "X"), ("Song".into(), "X".into()));
    }

    #[test]
    fn words_fill_one_after_the_other() {
        let ms = Duration::from_millis;
        let words = vec![(ms(1000), "a ".to_owned()), (ms(1400), "b".into())];
        let at = |i, now| sung(&words, i, ms(9000), ms(now));
        assert_eq!((at(0, 900), at(0, 1200), at(0, 1500), at(1, 1300), at(1, 2150), at(1, 3000)), (0.0, 0.5, 1.0, 0.0, 0.5, 1.0));
        assert_eq!(wrap(&[50.0, 40.0, 30.0], 100.0), (vec![(0, 0.0), (0, 50.0), (1, 0.0)], vec![90.0, 30.0]));
        let l = from_library(lrclib::Found { words: vec![words], ..Default::default() }).unwrap();
        assert_eq!((l.lines[0].clone(), l.is_timed), ((ms(1000), "a b".into()), true));
        assert_eq!(from_library(lrclib::Found { instrumental: true, ..Default::default() }), None);
    }

    #[test]
    fn the_right_file_is_found() {
        assert_eq!(score("Somebody - Don't Stop (Live)", "Don’t Stop", "Somebody"), 3);
        assert_eq!((score("Don't Stop", "Don't stop [Remastered]", "X"), score("Other - Stop", "Stop", "X")), (1, 0));
        assert_eq!((score("X - Stopping", "Stop", "X"), score("X - Y", "", "X")), (0, 0));
        let base = std::env::temp_dir().join(format!("monet lyrics {}", std::process::id()));
        std::fs::create_dir_all(base.join("X")).unwrap();
        std::fs::write(base.join("Stop.lrc"), "wrong").unwrap();
        std::fs::write(base.join("X").join("X - Stop.lrc"), "[00:01]right").unwrap();
        assert_eq!(find(&base, "Stop", "X").unwrap().lines[0].1, "right");
        assert_eq!(find(&base, "Go", "X"), None);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
