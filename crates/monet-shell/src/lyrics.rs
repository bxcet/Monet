//! Lyrics from files that the user has (`.lrc`). Nothing is looked for on the internet: texts of songs belong to somebody, and
//! what is free there has rarely been allowed.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use monet_material::{Scheme, motion, text};
use monet_media::now_playing::{Command, NowPlaying};
use monet_ui::{Align, Info, Rect, Sense, Ui, id, rect};

use crate::cx::Cx;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lyrics {
    /// With the time at which a line begins. All zero when the file has no times.
    pub lines: Vec<(Duration, String)>,
    pub is_timed: bool,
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
        return Lyrics { lines: plain, is_timed: false };
    }
    timed.sort_by_key(|l| l.0);
    let lines = timed.into_iter().map(|(t, l)| (Duration::from_millis((t - shift).max(0) as u64), l)).collect();
    Lyrics { lines, is_timed: true }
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

/// In the place of the cover. A click on a line goes to it.
pub fn view(ui: &mut Ui, cx: &Cx, lyrics: &Lyrics, track: &NowPlaying, s: &Scheme, r: Rect) {
    let style = text::TITLE_MEDIUM;
    let line = |ui: &Ui, words: &str| ui.paragraph_height(r.w - 8.0, if words.is_empty() { "♪" } else { words }, style, 3) + 12.0;
    let heights: Vec<f32> = lyrics.lines.iter().map(|l| line(ui, &l.1)).collect();
    let height: f32 = heights.iter().sum();
    let position = track.position_now();
    let now = line_at(lyrics, position);
    let key = id(("lyrics", &track.title));
    // Follows the song, but not while somebody looks at another place.
    if let Some(now) = now
        && !ui.pointer().is_some_and(|p| r.contains(p))
    {
        let top: f32 = heights[..now].iter().sum();
        ui.scroll_to(key, (top + heights[now] / 2.0 - r.h / 2.0).clamp(0.0, (height - r.h).max(0.0)));
    }
    ui.scroll(key, r, height, |ui, c| {
        let mut y = c.y;
        for (i, ((time, words), h)) in lyrics.lines.iter().zip(&heights).enumerate() {
            let at = rect(c.x, y, r.w - 8.0, *h);
            y += h;
            if at.bottom() < r.y || at.y > r.bottom() {
                continue;
            }
            let part = id(("lyrics-line", i));
            let on = ui.spring(part, 0, if now == Some(i) || !lyrics.is_timed { 1.0 } else { 0.0 }, motion::DEFAULT_EFFECTS);
            let shown = if words.is_empty() { "♪" } else { words };
            let color = s.on_surface_variant.alpha(0.6).lerp(s.on_surface, on.clamp(0.0, 1.0));
            if lyrics.is_timed && track.can_seek && ui.interact(part, at, Sense::CLICK, Info::button(shown)).clicked {
                cx.media.command(Command::Seek(*time));
            }
            ui.paragraph(rect(at.x, at.y + 6.0, at.w, at.h - 12.0), shown, style, color, Align::Start, 3);
        }
    });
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
