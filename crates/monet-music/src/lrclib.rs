//! Lyrics from LRCLIB, an open library without accounts and keys. It gets the title, the artist and the length of a song.

use std::time::Duration;

use monet_weather::http::{Request, escape, send};
use serde_json::Value;

use crate::{Error, Result, read};

const HOST: &str = "lrclib.net";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// Text in the LRC format, or empty.
    pub synced: String,
    pub plain: String,
    /// Lines with a time for each word, where the library has them.
    pub words: Vec<Vec<(Duration, String)>>,
    pub instrumental: bool,
}

impl Found {
    pub fn is_empty(&self) -> bool {
        self.synced.is_empty() && self.plain.is_empty() && self.words.is_empty() && !self.instrumental
    }
}

fn ask(path: &str) -> Result<Value> {
    read(send(&Request { method: "GET", host: HOST, path, headers: &[("Accept", "application/json")], body: &[] }))
}

/// `Ok(None)` when the library does not have the song.
pub fn find(title: &str, artist: &str, album: &str, length: Option<Duration>) -> Result<Option<Found>> {
    let seconds = length.map(|d| d.as_secs_f64().round() as i64).filter(|s| *s > 0);
    let names = format!("track_name={}&artist_name={}", escape(title), escape(artist));
    let mut exact = None;
    if let Some(seconds) = seconds {
        let album = if album.is_empty() { String::new() } else { format!("&album_name={}", escape(album)) };
        match ask(&format!("/api/get?{names}{album}&duration={seconds}")) {
            Ok(value) => exact = Some(parse(&value)).filter(|f| !f.is_empty()),
            // It says 404 for a song that it does not have.
            Err(Error::Refused(_)) => {}
            Err(error) => return Err(error),
        }
        if exact.as_ref().is_some_and(|f| !f.words.is_empty() || f.instrumental) {
            return Ok(exact);
        }
    }
    // Another entry of the same recording may have the times of the words.
    let found = match ask(&format!("/api/search?{names}")) {
        Ok(list) => best(&list, seconds).map(parse).filter(|f| !f.is_empty()),
        Err(Error::Refused(_)) => None,
        Err(error) => return if exact.is_some() { Ok(exact) } else { Err(error) },
    };
    Ok(match exact {
        Some(exact) if found.as_ref().is_none_or(|f| f.words.is_empty()) => Some(exact),
        _ => found,
    })
}

/// The one with times whose length fits best. Another recording would run at another speed.
fn best(list: &Value, seconds: Option<i64>) -> Option<&Value> {
    let off = |v: &Value| seconds.map_or(0, |s| (v["duration"].as_f64().unwrap_or(0.0).round() as i64 - s).abs());
    let timed = |v: &Value| v["syncedLyrics"].as_str().is_some_and(|t| !t.is_empty());
    let all = || list.as_array().into_iter().flatten();
    let words = all().filter(|v| v["hasWordSync"] == true && off(v) <= 2).min_by_key(|v| off(v));
    words.or_else(|| all().filter(|v| timed(v) && off(v) <= 3).min_by_key(|v| off(v))).or_else(|| all().find(|v| off(v) <= 10))
}

fn parse(value: &Value) -> Found {
    let of = |name: &str| value[name].as_str().unwrap_or("").to_owned();
    Found {
        synced: of("syncedLyrics"),
        plain: of("plainLyrics"),
        words: if value["hasWordSync"] == true { words(&of("lyricsfile")) } else { vec![] },
        instrumental: value["instrumental"] == true,
    }
}

/// The times of the words in a "lyricsfile". It is YAML, but written in one simple way, so this reads only `lines`, `words`,
/// `text` and `start_ms`. Whatever looks different gives no words, and the lines are used instead.
fn words(file: &str) -> Vec<Vec<(Duration, String)>> {
    let mut lines: Vec<Vec<(Duration, String)>> = vec![];
    let (mut inside, mut depth) = (false, 0);
    let (mut word, mut start) = (None::<String>, None::<u64>);
    let finish = |lines: &mut Vec<Vec<(Duration, String)>>, word: &mut Option<String>, start: &mut Option<u64>| {
        if let (Some(text), Some(ms), Some(line)) = (word.take(), start.take(), lines.last_mut()) {
            line.push((Duration::from_millis(ms), text));
        }
        (*word, *start) = (None, None);
    };
    for raw in file.lines() {
        let indent = raw.len() - raw.trim_start().len();
        let mut line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let item = line.starts_with("- ");
        if inside && (indent < depth || indent == depth && !item) {
            finish(&mut lines, &mut word, &mut start);
            inside = false;
        }
        if line == "words:" {
            (inside, depth) = (true, indent);
            lines.push(vec![]);
            continue;
        }
        if !inside {
            continue;
        }
        if item {
            finish(&mut lines, &mut word, &mut start);
            line = line[2..].trim_start();
        }
        let Some((name, value)) = line.split_once(':') else { continue };
        let value = value.strip_prefix(' ').unwrap_or(value);
        match name {
            "text" => word = Some(unquote(value)),
            "start_ms" => start = value.trim().parse().ok(),
            _ => {}
        }
    }
    finish(&mut lines, &mut word, &mut start);
    lines.retain(|l| !l.is_empty());
    // Times that go back mean that this has misread something.
    let flat: Vec<Duration> = lines.iter().flatten().map(|w| w.0).collect();
    if flat.is_sorted() { lines } else { vec![] }
}

fn unquote(value: &str) -> String {
    let v = value.trim_end();
    if let Some(inner) = v.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
        // The same rules as in JSON for what occurs in lyrics.
        return serde_json::from_str(v).unwrap_or_else(|_| inner.to_owned());
    }
    match v.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')) {
        Some(inner) => inner.replace("''", "'"),
        None => value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_same_recording_is_chosen() {
        let list = json!([
            {"duration": 180.0, "syncedLyrics": null, "plainLyrics": "a"},
            {"duration": 240.0, "syncedLyrics": "[00:01.00]live"},
            {"duration": 181.6, "syncedLyrics": "[00:01.00]right"},
        ]);
        assert_eq!(parse(best(&list, Some(180)).unwrap()).synced, "[00:01.00]right");
        assert_eq!(parse(best(&list, Some(175)).unwrap()).plain, "a");
        let mut list = list;
        list[0]["hasWordSync"] = json!(true);
        assert_eq!(parse(best(&list, Some(181)).unwrap()).plain, "a");
        assert!(best(&list, Some(400)).is_none() && best(&json!([]), None).is_none());
        assert!(parse(&json!({"instrumental": true})).instrumental);
    }

    #[test]
    fn times_of_words() {
        let file = "version: '1.0'\nlines:\n- text: Hello my world\n  start_ms: 1000\n  words:\n  - text: 'Hello '\n    start_ms: 1000\n    end_ms: 1200\n  - text: \"my \"\n    start_ms: 1200\n  - text: world\n    start_ms: 1500\n- text: It's\n  start_ms: 3000\n  words:\n    - start_ms: 3000\n      text: 'It''s'\nplain: |\n  text: no\n";
        let w = words(file);
        let ms = |l: &[(Duration, String)]| l.iter().map(|w| (w.0.as_millis(), w.1.clone())).collect::<Vec<_>>();
        assert_eq!(ms(&w[0]), [(1000, "Hello ".into()), (1200, "my ".into()), (1500, "world".into())]);
        assert_eq!((w.len(), ms(&w[1])), (2, vec![(3000, "It's".into())]));
        assert!(words("words:\n- text: b\n  start_ms: 9\n- text: a\n  start_ms: 1\n").is_empty());
        assert!(words("something: else").is_empty());
    }
}
