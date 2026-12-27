//! Covers of albums: MusicBrainz knows which release a song is on, the Cover Art Archive has its picture.

use std::time::Duration;

use monet_weather::http::{Reply, Request, escape, send};
use serde_json::Value;

use crate::read;

fn get(host: &str, path: &str, kind: &str) -> Option<Reply> {
    send(&Request { method: "GET", host, path, headers: &[("Accept", kind)], body: &[] })
}

/// The picture in the format of the archive, 500 pixels wide, or `None` when the song is not known for sure.
pub fn find(title: &str, artist: &str, album: &str) -> Option<Vec<u8>> {
    if plain(title).is_empty() || plain(artist).is_empty() {
        return None;
    }
    let quoted = |s: &str| format!("\"{}\"", s.replace(['"', '\\'], " "));
    let query = escape(&format!("recording:{} AND artist:{}", quoted(title), quoted(artist)));
    let path = format!("/ws/2/recording?fmt=json&limit=25&query={query}");
    let mut reply = get("musicbrainz.org", &path, "application/json")?;
    if reply.status == 503 {
        // It allows one question a second, and says this at busy times as well.
        std::thread::sleep(Duration::from_millis(1500));
        reply = get("musicbrainz.org", &path, "application/json")?;
    }
    let found = read(Some(reply)).ok()?;
    // Some releases have no picture.
    releases(&found, title, artist, album).iter().take(3).find_map(|id| picture(id))
}

fn picture(release: &str) -> Option<Vec<u8>> {
    let (mut host, mut path) = ("coverartarchive.org".to_owned(), format!("/release-group/{release}/front-500"));
    for _ in 0..4 {
        let reply = get(&host, &path, "image/*")?;
        match reply.status {
            200 => return Some(reply.body),
            // The pictures lie at the Internet Archive, on one of many computers.
            301 | 302 | 303 | 307 | 308 => (host, path) = next(&reply.location?)?,
            _ => return None,
        }
    }
    None
}

/// Where a redirect leads, when that is the Internet Archive.
fn next(address: &str) -> Option<(String, String)> {
    let rest = address.strip_prefix("https://").or(address.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    (host == "archive.org" || host.ends_with(".archive.org")).then(|| (host.to_owned(), format!("/{path}")))
}

/// Letters and digits only, small. What is in brackets is about the version.
fn plain(name: &str) -> String {
    let name = name.split(['(', '[']).next().unwrap_or("");
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Release groups with this song, the likeliest first.
fn releases(found: &Value, title: &str, artist: &str, album: &str) -> Vec<String> {
    let (title, artist, album) = (plain(title), plain(artist), plain(album));
    let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
    let mut all: Vec<(u32, String)> = vec![];
    for recording in list(&found["recordings"]) {
        let by: Vec<String> = list(&recording["artist-credit"]).iter().map(|a| plain(a["name"].as_str().unwrap_or(""))).collect();
        // A player names all artists in one line, or only the first.
        let known = by.first().is_some_and(|first| !first.is_empty() && (artist.contains(first) || first.contains(&artist)));
        if plain(recording["title"].as_str().unwrap_or("")) != title || !known {
            continue;
        }
        for release in list(&recording["releases"]) {
            let group = &release["release-group"];
            let Some(id) = group["id"].as_str().filter(|id| id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')) else { continue };
            let is_album = !album.is_empty() && plain(release["title"].as_str().unwrap_or("")) == album;
            let mixed = !list(&group["secondary-types"]).is_empty();
            let official = release["status"] == "Official";
            let kind = match group["primary-type"].as_str() {
                Some("Album") => 0,
                Some("Single") => 1,
                _ => 2,
            };
            // Without the right album, one that somebody has put together from many would be the wrong picture.
            if !is_album && mixed {
                continue;
            }
            all.push((u32::from(!is_album) * 100 + u32::from(!official) * 10 + kind, id.to_owned()));
        }
    }
    all.sort_by_key(|a| a.0);
    let mut out: Vec<String> = vec![];
    for (_, id) in all {
        if !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_right_release_comes_first() {
        let release = |id: &str, title: &str, kind: &str, more: &[&str]| json!({"title": title, "status": "Official", "release-group": {"id": id, "primary-type": kind, "secondary-types": more}});
        let found = json!({"recordings": [
            {"title": "Song", "artist-credit": [{"name": "Some Body"}], "releases": [
                release("aa", "Hits of the year", "Album", &["Compilation"]),
                release("bb", "Song", "Single", &[]),
                release("cc", "The Album", "Album", &[]),
            ]},
            {"title": "Song", "artist-credit": [{"name": "Another"}], "releases": [release("dd", "Song", "Album", &[])]},
            {"title": "Song again", "artist-credit": [{"name": "Some Body"}], "releases": [release("ee", "Song", "Album", &[])]},
        ]});
        assert_eq!(releases(&found, "Song (Live)", "Some Body, Guest", ""), ["cc", "bb"]);
        assert_eq!(releases(&found, "Song", "Some Body", "Song"), ["bb", "cc"]);
        assert_eq!(releases(&found, "Song", "Some Body", "Hits of the Year")[0], "aa");
        assert!(releases(&json!({}), "a", "b", "").is_empty());
    }

    #[test]
    fn redirects_stay_at_the_archive() {
        assert_eq!(next("https://ia80.us.archive.org/a/b.jpg"), Some(("ia80.us.archive.org".into(), "/a/b.jpg".into())));
        assert_eq!((next("https://archive.org.example.com/a"), next("ftp://archive.org/a")), (None, None));
    }
}
