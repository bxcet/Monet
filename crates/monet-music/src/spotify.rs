//! The Web API of Spotify, as it is since February 2026.

use std::time::Duration;

use serde_json::{Value, json};

use monet_weather::http::{Request, escape, send};

use crate::{Error, LIKED, Playlist, Result, Service, Track, auth::Account, read, text};

const HOST: &str = "api.spotify.com";

fn call(account: &Account, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
    for again in [true, false] {
        let secret = account.key()?;
        let key = format!("Bearer {secret}");
        let bytes = body.as_ref().map(|b| b.to_string().into_bytes()).unwrap_or_default();
        let mut headers = vec![("Authorization", &*key)];
        if body.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        let reply = send(&Request { method, host: HOST, path: &format!("/v1{path}"), headers: &headers, body: &bytes });
        match read(reply) {
            Err(Error::SignedOut) if again => account.forget_key(&secret),
            // A short wait is no reason to give up.
            Err(Error::Busy(Some(s))) if again && s <= 10 => std::thread::sleep(Duration::from_secs(s + 1)),
            result => return result,
        }
    }
    Err(Error::SignedOut)
}

/// All pages of a list, up to a number of entries.
fn pages(account: &Account, path: &str, limit: usize, most: usize) -> Result<Vec<Value>> {
    let mut all = vec![];
    let and = if path.contains('?') { '&' } else { '?' };
    loop {
        let page = call(account, "GET", &format!("{path}{and}limit={limit}&offset={}", all.len()), None)?;
        let items = page["items"].as_array().cloned().unwrap_or_default();
        let last = items.is_empty() || page["next"].is_null();
        all.extend(items);
        if last || all.len() >= most {
            return Ok(all);
        }
    }
}

/// The smallest picture that is still sharp in a list.
fn art(images: &Value) -> Option<String> {
    let all = images.as_array()?;
    let size = |i: &Value| i["width"].as_u64().unwrap_or(640);
    let good = all.iter().filter(|i| size(i) >= 200).min_by_key(|i| size(i)).or(all.first())?;
    good["url"].as_str().map(Into::into)
}

/// `None` for episodes, local files, and what is not there any more.
fn track(value: &Value) -> Option<Track> {
    // Newer answers have `item`, older ones `track`.
    let t = [&value["item"], &value["track"], value].into_iter().find(|v| v["name"].is_string())?;
    let artists: Vec<&str> = t["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
    if t["type"].as_str().is_some_and(|k| k != "track") {
        return None;
    }
    Some(Track {
        id: t["id"].as_str()?.to_owned(),
        title: text(&t["name"]),
        artist: artists.join(", "),
        album: text(&t["album"]["name"]),
        duration: t["duration_ms"].as_u64().map(Duration::from_millis),
        art: art(&t["album"]["images"]),
        entry: None,
    })
}

pub fn playlists(account: &Account) -> Result<Vec<Playlist>> {
    let me = text(&call(account, "GET", "/me", None)?["id"]);
    let liked = call(account, "GET", "/me/tracks?limit=1", None)?["total"].as_u64().map(|n| n as u32);
    let mut all =
        vec![Playlist { service: Service::Spotify, id: LIKED.into(), name: "Liked songs".into(), count: liked, art: None, own: true }];
    all.extend(pages(account, "/me/playlists", 50, 1000)?.iter().filter_map(|p| playlist(p, &me)));
    Ok(all)
}

fn playlist(p: &Value, me: &str) -> Option<Playlist> {
    let total = p["items"]["total"].as_u64().or(p["tracks"]["total"].as_u64());
    Some(Playlist {
        service: Service::Spotify,
        id: p["id"].as_str()?.to_owned(),
        name: text(&p["name"]),
        count: total.map(|n| n as u32),
        art: art(&p["images"]),
        own: p["owner"]["id"].as_str() == Some(me) || p["collaborative"] == true,
    })
}

/// Marks the number of an album, where a playlist is expected.
const ALBUM: &str = "album:";

fn album(a: &Value) -> Option<Playlist> {
    let artists: Vec<&str> = a["artists"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
    Some(Playlist {
        service: Service::Spotify,
        id: format!("{ALBUM}{}", a["id"].as_str()?),
        name: format!("{} \u{b7} {}", text(&a["name"]), artists.join(", ")),
        count: a["total_tracks"].as_u64().map(|n| n as u32),
        art: art(&a["images"]),
        own: false,
    })
}

/// The albums that the user has saved.
pub fn albums(account: &Account) -> Result<Vec<Playlist>> {
    Ok(pages(account, "/me/albums", 50, 1000)?.iter().filter_map(|a| album(&a["album"])).collect())
}

pub fn tracks(account: &Account, playlist: &str) -> Result<Vec<Track>> {
    if let Some(id) = playlist.strip_prefix(ALBUM) {
        // Its songs come without the album itself.
        let about = call(account, "GET", &format!("/albums/{}", escape(id)), None)?;
        let (name, picture) = (text(&about["name"]), art(&about["images"]));
        let list = pages(account, &format!("/albums/{}/tracks", escape(id)), 50, 1000)?;
        return Ok(list.iter().filter_map(track).map(|t| Track { album: name.clone(), art: picture.clone(), ..t }).collect());
    }
    let path = if playlist == LIKED { "/me/tracks".to_owned() } else { format!("/playlists/{}/items", escape(playlist)) };
    Ok(pages(account, &path, 50, 10_000)?.iter().filter_map(track).collect())
}

/// What was played lately, and what is played most.
pub fn recent(account: &Account) -> Result<Vec<Track>> {
    let page = call(account, "GET", "/me/player/recently-played?limit=50", None)?;
    let mut all: Vec<Track> = vec![];
    for t in page["items"].as_array().into_iter().flatten().filter_map(track) {
        if !all.iter().any(|o| o.id == t.id) {
            all.push(t);
        }
    }
    Ok(all)
}

pub fn top(account: &Account) -> Result<Vec<Track>> {
    let page = call(account, "GET", "/me/top/tracks?limit=50", None)?;
    Ok(page["items"].as_array().into_iter().flatten().filter_map(track).collect())
}

pub fn search_albums(account: &Account, words: &str) -> Result<Vec<Playlist>> {
    let page = call(account, "GET", &format!("/search?type=album&limit=10&q={}", escape(words)), None)?;
    Ok(page["albums"]["items"].as_array().into_iter().flatten().filter_map(album).collect())
}

/// The service gives no more than ten at once.
pub fn search(account: &Account, words: &str, pages: usize) -> Result<Vec<Track>> {
    let mut all = vec![];
    for i in 0..pages {
        let page = call(account, "GET", &format!("/search?type=track&limit=10&offset={}&q={}", i * 10, escape(words)), None)?;
        let found = &page["tracks"];
        all.extend(found["items"].as_array().into_iter().flatten().filter_map(track));
        if found["next"].is_null() {
            break;
        }
    }
    Ok(all)
}

fn uri(id: &str) -> String {
    format!("spotify:track:{id}")
}

pub fn create(account: &Account, name: &str) -> Result<String> {
    let made = call(account, "POST", "/me/playlists", Some(json!({ "name": name, "public": false })))?;
    made["id"].as_str().map(Into::into).ok_or(Error::Refused("The playlist was not made.".into()))
}

pub fn rename(account: &Account, playlist: &str, name: &str) -> Result<()> {
    call(account, "PUT", &format!("/playlists/{}", escape(playlist)), Some(json!({ "name": name }))).map(|_| ())
}

pub fn add(account: &Account, playlist: &str, ids: &[String]) -> Result<()> {
    if playlist == LIKED {
        return like(account, ids, true);
    }
    for part in ids.chunks(100) {
        let uris: Vec<String> = part.iter().map(|i| uri(i)).collect();
        call(account, "POST", &format!("/playlists/{}/items", escape(playlist)), Some(json!({ "uris": uris })))?;
    }
    Ok(())
}

pub fn remove(account: &Account, playlist: &str, id: &str) -> Result<()> {
    if playlist == LIKED {
        return like(account, &[id.to_owned()], false);
    }
    let body = json!({ "items": [{ "uri": uri(id) }] });
    call(account, "DELETE", &format!("/playlists/{}/items", escape(playlist)), Some(body)).map(|_| ())
}

pub fn like(account: &Account, ids: &[String], on: bool) -> Result<()> {
    for part in ids.chunks(40) {
        let uris: Vec<String> = part.iter().map(|i| uri(i)).collect();
        call(account, if on { "PUT" } else { "DELETE" }, &format!("/me/library?uris={}", escape(&uris.join(","))), None)?;
    }
    Ok(())
}

// ---- playing -------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub active: bool,
}

/// The programs and speakers where the account can play. Playing from here needs Premium.
pub fn devices(account: &Account) -> Result<Vec<Device>> {
    let list = call(account, "GET", "/me/player/devices", None)?;
    let device = |d: &Value| {
        Some(Device { id: d["id"].as_str()?.into(), name: text(&d["name"]), kind: text(&d["type"]), active: d["is_active"] == true })
    };
    Ok(list["devices"].as_array().into_iter().flatten().filter_map(device).collect())
}

fn context(list: &str) -> String {
    if list.starts_with(ALBUM) { format!("spotify:{list}") } else { format!("spotify:playlist:{list}") }
}

/// What plays now, on whatever device.
pub fn current(account: &Account) -> Result<Option<Track>> {
    Ok(track(&call(account, "GET", "/me/player/currently-playing", None)?))
}

/// Opens a song or a list in the program of the service, or in the browser.
pub fn address(id: &str, is_list: bool, web: bool) -> String {
    let uri = if is_list { context(id) } else { uri(id) };
    match uri.strip_prefix("spotify:").filter(|_| web) {
        Some(rest) => format!("https://open.spotify.com/{}", rest.replace(':', "/")),
        None if id == LIKED => "spotify:collection:tracks".into(),
        None => uri,
    }
}

/// Plays songs one after the other, from the number `first`.
pub fn play(account: &Account, device: Option<&str>, playlist: Option<&str>, ids: &[String], first: usize) -> Result<()> {
    let to = device.map_or(String::new(), |d| format!("?device_id={}", escape(d)));
    let body = match playlist.filter(|p| *p != LIKED) {
        // The whole playlist, which the service knows itself.
        Some(p) => json!({ "context_uri": context(p), "offset": { "uri": uri(ids.get(first).map_or("", |i| i)) } }),
        None => {
            // It takes no list without an end.
            let uris: Vec<String> = ids.iter().skip(first).take(200).map(|i| uri(i)).collect();
            json!({ "uris": uris })
        }
    };
    call(account, "PUT", &format!("/me/player/play{to}"), Some(body)).map(|_| ())
}

pub fn transfer(account: &Account, device: &str) -> Result<()> {
    call(account, "PUT", "/me/player", Some(json!({ "device_ids": [device] }))).map(|_| ())
}

pub fn enqueue(account: &Account, id: &str) -> Result<()> {
    call(account, "POST", &format!("/me/player/queue?uri={}", escape(&uri(id))), None).map(|_| ())
}

pub fn queue(account: &Account) -> Result<Vec<Track>> {
    let page = call(account, "GET", "/me/player/queue", None)?;
    Ok(page["queue"].as_array().into_iter().flatten().filter_map(track).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn songs_in_all_shapes() {
        let song = json!({"id": "1", "name": "A", "type": "track", "duration_ms": 1500, "artists": [{"name": "X"}, {"name": "Y"}],
            "album": {"name": "B", "images": [{"url": "l", "width": 640}, {"url": "m", "width": 300}, {"url": "s", "width": 64}]}});
        let want = Track {
            id: "1".into(),
            title: "A".into(),
            artist: "X, Y".into(),
            album: "B".into(),
            duration: Some(Duration::from_millis(1500)),
            art: Some("m".into()),
            entry: None,
        };
        for v in [json!({"item": song}), json!({"track": song}), song.clone()] {
            assert_eq!(track(&v), Some(want.clone()));
        }
        assert_eq!(track(&json!({"item": null})), None);
        assert_eq!(track(&json!({"item": {"id": "2", "name": "E", "type": "episode"}})), None);
        assert_eq!(track(&json!({"item": {"id": null, "name": "local", "type": "track"}})), None);
    }

    #[test]
    fn addresses() {
        assert_eq!(address("1", false, false), "spotify:track:1");
        assert_eq!(address("1", false, true), "https://open.spotify.com/track/1");
        assert_eq!(
            (address("album:2", true, true), address("3", true, false)),
            ("https://open.spotify.com/album/2".into(), "spotify:playlist:3".into())
        );
    }

    #[test]
    fn own_playlists_are_known() {
        let p = playlist(&json!({"id": "p", "name": "N", "items": {"total": 7}, "owner": {"id": "me"}, "images": null}), "me").unwrap();
        assert!(p.own && p.count == Some(7) && p.art.is_none());
        assert!(!playlist(&json!({"id": "p", "tracks": {"total": 1}, "owner": {"id": "other"}}), "me").unwrap().own);
    }
}
