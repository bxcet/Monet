//! The YouTube Data API. YouTube Music has none of its own, but its playlists and likes are those of the YouTube account.
//!
//! A key may use 10 000 units in a day: a list costs 1, a change 50. Searches are counted apart, 100 in a day.

use std::time::Duration;

use serde_json::{Value, json};

use monet_weather::http::{Request, escape, send};

use crate::{Error, LIKED, Playlist, Result, Service, Track, auth::Account, read, text};

const HOST: &str = "www.googleapis.com";
/// The category of videos with music.
const MUSIC: &str = "10";
/// The playlist with the likes, for whoever is signed in.
const LIKES: &str = "LL";

fn call(account: &Account, method: &str, path: &str, body: Option<Value>) -> Result<Value> {
    for again in [true, false] {
        let secret = account.key()?;
        let key = format!("Bearer {secret}");
        let bytes = body.as_ref().map(|b| b.to_string().into_bytes()).unwrap_or_default();
        let headers = [("Authorization", &*key), ("Content-Type", "application/json")];
        match read(send(&Request { method, host: HOST, path: &format!("/youtube/v3{path}"), headers: &headers, body: &bytes })) {
            Err(Error::SignedOut) if again => account.forget_key(&secret),
            result => return result,
        }
    }
    Err(Error::SignedOut)
}

fn pages(account: &Account, path: &str, most: usize) -> Result<Vec<Value>> {
    let (mut all, mut next) = (vec![], String::new());
    loop {
        let page = call(account, "GET", &format!("{path}&maxResults=50{next}"), None)?;
        all.extend(page["items"].as_array().cloned().unwrap_or_default());
        match page["nextPageToken"].as_str() {
            Some(token) if all.len() < most => next = format!("&pageToken={}", escape(token)),
            _ => return Ok(all),
        }
    }
}

fn art(snippet: &Value) -> Option<String> {
    let all = &snippet["thumbnails"];
    ["medium", "high", "default"].iter().find_map(|s| all[*s]["url"].as_str()).map(Into::into)
}

/// Text in answers of the search is written as for a web page.
fn unescape(text: &str) -> String {
    text.replace("&#39;", "'").replace("&quot;", "\"").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&")
}

/// Title and artist. Channels of labels are called "Somebody - Topic", and other videos have the artist in the title.
fn names(title: &str, channel: &str) -> (String, String) {
    let title = unescape(title);
    let channel = unescape(channel);
    if let Some(artist) = channel.strip_suffix(" - Topic") {
        return (title, artist.to_owned());
    }
    match title.split_once(" - ").or(title.split_once(" \u{2013} ")) {
        Some((artist, song)) => (song.trim().to_owned(), artist.trim().to_owned()),
        None => (title, channel.strip_suffix("VEVO").unwrap_or(&channel).to_owned()),
    }
}

/// `PT1H2M3S`
fn duration(text: &str) -> Option<Duration> {
    let (mut seconds, mut number) = (0, 0);
    for c in text.strip_prefix("PT")?.chars() {
        match c {
            '0'..='9' => number = number * 10 + u64::from(c as u8 - b'0'),
            _ => {
                seconds += number
                    * match c {
                        'H' => 3600,
                        'M' => 60,
                        'S' => 1,
                        _ => return None,
                    };
                number = 0;
            }
        }
    }
    Some(Duration::from_secs(seconds))
}

pub fn playlists(account: &Account) -> Result<Vec<Playlist>> {
    let mut all =
        vec![Playlist { service: Service::YouTube, id: LIKED.into(), name: "Liked music".into(), count: None, art: None, own: true }];
    let list = pages(account, "/playlists?part=snippet,contentDetails&mine=true", 1000)?;
    all.extend(list.iter().filter_map(|p| {
        Some(Playlist {
            service: Service::YouTube,
            id: p["id"].as_str()?.to_owned(),
            name: text(&p["snippet"]["title"]),
            count: p["contentDetails"]["itemCount"].as_u64().map(|n| n as u32),
            art: art(&p["snippet"]),
            own: true,
        })
    }));
    Ok(all)
}

fn track(item: &Value) -> Option<Track> {
    let s = &item["snippet"];
    let id = s["resourceId"]["videoId"].as_str().or(item["id"]["videoId"].as_str()).or(item["id"].as_str())?;
    // Videos that are gone stay in a playlist without a channel.
    let channel = s["videoOwnerChannelTitle"].as_str().or(s["channelTitle"].as_str().filter(|_| s["resourceId"].is_null()))?;
    let (title, artist) = names(s["title"].as_str()?, channel);
    let entry = s["resourceId"].is_object().then(|| text(&item["id"]));
    Some(Track { id: id.to_owned(), title, artist, album: String::new(), duration: None, art: art(s), entry })
}

pub fn tracks(account: &Account, playlist: &str) -> Result<Vec<Track>> {
    let id = if playlist == LIKED { LIKES } else { playlist };
    let list = pages(account, &format!("/playlistItems?part=snippet&playlistId={}", escape(id)), 5000)?;
    let mut all: Vec<Track> = list.iter().filter_map(track).collect();
    only_music(account, &mut all)?;
    Ok(all)
}

/// Adds the lengths, which lists come without, and leaves out videos that are no music.
fn only_music(account: &Account, tracks: &mut Vec<Track>) -> Result<()> {
    let mut music = std::collections::HashSet::new();
    for part in tracks.chunks_mut(50) {
        let ids: Vec<&str> = part.iter().map(|t| &*t.id).collect();
        let page = call(account, "GET", &format!("/videos?part=contentDetails,snippet&id={}", escape(&ids.join(","))), None)?;
        for v in page["items"].as_array().into_iter().flatten() {
            if v["snippet"]["categoryId"] == MUSIC {
                music.extend(v["id"].as_str().map(str::to_owned));
            }
            let length = v["contentDetails"]["duration"].as_str().and_then(duration);
            part.iter_mut().filter(|t| Some(&*t.id) == v["id"].as_str()).for_each(|t| t.duration = length);
        }
    }
    tracks.retain(|t| music.contains(&t.id));
    Ok(())
}

/// Music only. One of a hundred searches in a day.
pub fn search(account: &Account, words: &str, count: usize) -> Result<Vec<Track>> {
    let count = count.min(50);
    let path = format!("/search?part=snippet&type=video&videoCategoryId={MUSIC}&maxResults={count}&q={}", escape(words));
    let page = call(account, "GET", &path, None)?;
    let mut all: Vec<Track> = page["items"].as_array().into_iter().flatten().filter_map(track).collect();
    only_music(account, &mut all)?;
    Ok(all)
}

pub fn create(account: &Account, name: &str) -> Result<String> {
    let body = json!({ "snippet": { "title": name }, "status": { "privacyStatus": "private" } });
    let made = call(account, "POST", "/playlists?part=snippet,status", Some(body))?;
    made["id"].as_str().map(Into::into).ok_or(Error::Refused("The playlist was not made.".into()))
}

pub fn rename(account: &Account, playlist: &str, name: &str) -> Result<()> {
    // What is left out would be cleared.
    let now = call(account, "GET", &format!("/playlists?part=snippet&id={}", escape(playlist)), None)?;
    let about = text(&now["items"][0]["snippet"]["description"]);
    let body = json!({ "id": playlist, "snippet": { "title": name, "description": about } });
    call(account, "PUT", "/playlists?part=snippet", Some(body)).map(|_| ())
}

pub fn add(account: &Account, playlist: &str, id: &str) -> Result<()> {
    if playlist == LIKED {
        return like(account, id, true);
    }
    let body = json!({ "snippet": { "playlistId": playlist, "resourceId": { "kind": "youtube#video", "videoId": id } } });
    call(account, "POST", "/playlistItems?part=snippet", Some(body)).map(|_| ())
}

pub fn remove(account: &Account, playlist: &str, track: &Track) -> Result<()> {
    if playlist == LIKED {
        return like(account, &track.id, false);
    }
    let entry = track.entry.as_deref().ok_or(Error::Refused("Load the playlist again first.".into()))?;
    call(account, "DELETE", &format!("/playlistItems?id={}", escape(entry)), None).map(|_| ())
}

pub fn like(account: &Account, id: &str, on: bool) -> Result<()> {
    let rating = if on { "like" } else { "none" };
    call(account, "POST", &format!("/videos/rate?id={}&rating={rating}", escape(id)), None).map(|_| ())
}

/// Where the player of YouTube Music shows a song, in its playlist if there is one.
pub fn address(id: &str, playlist: Option<&str>) -> String {
    let list = playlist.map_or(String::new(), |p| format!("&list={}", escape(if p == LIKED { "LM" } else { p })));
    format!("https://music.youtube.com/watch?v={}{list}", escape(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_artists() {
        let n = |a, b| names(a, b);
        assert_eq!(n("Song", "Somebody - Topic"), ("Song".into(), "Somebody".into()));
        assert_eq!(n("Some &amp; Body - It&#39;s", "x"), ("It's".into(), "Some & Body".into()));
        assert_eq!(n("Song", "SomebodyVEVO"), ("Song".into(), "Somebody".into()));
    }

    #[test]
    fn lengths() {
        assert_eq!(duration("PT1H2M3S"), Some(Duration::from_secs(3723)));
        assert_eq!((duration("PT45S"), duration("P1D"), duration("PT5X")), (Some(Duration::from_secs(45)), None, None));
    }

    #[test]
    fn entries_of_playlists_and_of_searches() {
        let entry = json!({"id": "e1", "snippet": {"title": "S", "videoOwnerChannelTitle": "A - Topic", "channelTitle": "me",
            "resourceId": {"videoId": "v1"}, "thumbnails": {"medium": {"url": "u"}}}});
        let t = track(&entry).unwrap();
        assert_eq!((&*t.id, &*t.artist, t.entry.as_deref(), t.art.as_deref()), ("v1", "A", Some("e1"), Some("u")));
        // Deleted: nobody owns it.
        assert_eq!(
            track(&json!({"id": "e2", "snippet": {"title": "Deleted video", "channelTitle": "me", "resourceId": {"videoId": "v2"}}})),
            None
        );
        let found = track(&json!({"id": {"videoId": "v3"}, "snippet": {"title": "S", "channelTitle": "A - Topic"}})).unwrap();
        assert_eq!((&*found.id, found.entry), ("v3", None));
        assert_eq!(address("v", Some(LIKED)), "https://music.youtube.com/watch?v=v&list=LM");
    }
}
