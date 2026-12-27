//! Brings the songs of a playlist at one service into a playlist at the other. Nothing is ever removed.

use std::{collections::HashMap, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{Error, Playlist, Result, Service, Track, auth::Account, spotify, youtube};

/// Songs that were found before, so that they need no search again. By the service and the number there.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Known {
    /// Spotify to YouTube.
    pub youtube: HashMap<String, String>,
    /// YouTube to Spotify.
    pub spotify: HashMap<String, String>,
}

impl Known {
    pub fn get(&self, track: &str, to: Service) -> Option<&String> {
        match to {
            Service::Spotify => self.spotify.get(track),
            Service::YouTube => self.youtube.get(track),
        }
    }

    pub fn put(&mut self, track: &str, found: &str, to: Service) {
        let (there, back) = match to {
            Service::Spotify => (&mut self.spotify, &mut self.youtube),
            Service::YouTube => (&mut self.youtube, &mut self.spotify),
        };
        there.insert(track.into(), found.into());
        back.entry(found.into()).or_insert_with(|| track.into());
    }
}

/// Small letters and digits, without what is in brackets or after "feat.".
pub fn plain(title: &str) -> String {
    let mut out = String::new();
    let mut depth = 0u32;
    for c in title.to_lowercase().chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            // It is in one word, and "dont" is how some write it.
            '\'' | '\u{2019}' => {}
            c if c.is_alphanumeric() => out.push(c),
            _ => out.push(' '),
        }
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    let end = words.iter().position(|w| matches!(*w, "feat" | "ft" | "featuring")).filter(|i| *i > 0).unwrap_or(words.len());
    let plain = words[..end].join(" ");
    // A title that is all in brackets.
    if plain.is_empty() { title.to_lowercase() } else { plain }
}

/// Versions that are other recordings. If only one of two titles has the word, they are not the same song.
const VERSIONS: [&str; 9] = ["live", "remix", "acoustic", "instrumental", "karaoke", "cover", "sped", "slowed", "nightcore"];

/// 0 when it is another song, up to 100.
pub fn likeness(a: &Track, b: &Track) -> u32 {
    let (ta, tb) = (plain(&a.title), plain(&b.title));
    let words = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).map(str::to_owned).collect::<Vec<_>>();
    let (wa, wb) = (words(&a.title), words(&b.title));
    if VERSIONS.iter().any(|v| wa.iter().any(|w| w == v) != wb.iter().any(|w| w == v)) {
        return 0;
    }
    let title = if ta == tb {
        50
    } else if ta.len().min(tb.len()) >= 4
        && (format!(" {ta} ").contains(&format!(" {tb} ")) || format!(" {tb} ").contains(&format!(" {ta} ")))
    {
        30
    } else {
        return 0;
    };
    let artists = |t: &Track| -> Vec<String> {
        let names = t.artist.to_lowercase().replace(" & ", ",").replace(" x ", ",").replace(" and ", ",");
        names.split([',', ';', '/']).map(plain).filter(|n| !n.is_empty()).collect()
    };
    let (aa, ab) = (artists(a), artists(b));
    let same = aa.iter().any(|n| ab.contains(n));
    // Videos often have the artist only in the title, or a channel with another name.
    let named = || aa.iter().any(|n| plain(&b.title).contains(n.as_str())) || ab.iter().any(|n| plain(&a.title).contains(n.as_str()));
    let artist = if same {
        30
    } else if named() {
        20
    } else {
        0
    };
    let time = match (a.duration, b.duration) {
        (Some(x), Some(y)) => match x.abs_diff(y) {
            d if d <= Duration::from_secs(3) => 20,
            d if d <= Duration::from_secs(8) => 12,
            d if d <= Duration::from_secs(20) => 4,
            // Another version, however alike the names are.
            _ => return 0,
        },
        _ => 5,
    };
    title + artist + time
}

/// Enough to be added without asking.
pub const SURE: u32 = 80;
/// Less than this is not shown.
pub const MAYBE: u32 = 50;

pub fn best(wanted: &Track, found: Vec<Track>) -> Option<(Track, u32)> {
    // The first ones are what the service thinks fits best, so they win a tie.
    let scored = found.into_iter().map(|t| (likeness(wanted, &t), t)).filter(|s| s.0 >= MAYBE);
    scored.rev().max_by_key(|s| s.0).map(|(n, t)| (t, n))
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub from: Track,
    /// The song at the other service and how sure it is, or nothing.
    pub to: Option<(Track, u32)>,
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// Songs that are there already.
    pub there: usize,
    /// Why it stopped before the end, such as the limit of the day.
    pub stopped: Option<Error>,
}

/// Finds out which songs are missing in `target`. `progress` is told how many are done of how many, and says whether to go on.
pub fn plan(source: &[Track], target: &[Track], to: &Account, known: &mut Known, mut progress: impl FnMut(usize, usize) -> bool) -> Plan {
    let mut plan = Plan::default();
    let service = to.service;
    for (i, track) in source.iter().enumerate() {
        if !progress(i, source.len()) {
            break;
        }
        let id = known.get(&track.id, service).cloned();
        let there = target.iter().find(|t| Some(&t.id) == id.as_ref()).or_else(|| target.iter().find(|t| likeness(track, t) >= SURE));
        if let Some(there) = there {
            known.put(&track.id, &there.id, service);
            plan.there += 1;
            continue;
        }
        if let Some(id) = id {
            plan.steps.push(Step { from: track.clone(), to: Some((Track { id, ..track.clone() }, 100)), on: true });
            continue;
        }
        let words = format!("{} {}", plain(&track.title), track.artist);
        let found = match service {
            Service::Spotify => spotify::search(to, &words, 1),
            Service::YouTube => youtube::search(to, &words, 8),
        };
        match found {
            Ok(found) => {
                let best = best(track, found);
                if let Some((t, SURE..)) = &best {
                    known.put(&track.id, &t.id, service);
                }
                let on = best.as_ref().is_some_and(|b| b.1 >= SURE);
                plan.steps.push(Step { from: track.clone(), to: best, on });
            }
            Err(error) => {
                plan.stopped = Some(error);
                break;
            }
        }
    }
    plan
}

/// Adds the songs that are chosen. Returns how many were added, also when it stopped with an error.
pub fn apply(plan: &Plan, target: &Playlist, to: &Account, mut progress: impl FnMut(usize, usize) -> bool) -> (usize, Option<Error>) {
    let ids: Vec<String> = plan.steps.iter().filter(|s| s.on).filter_map(|s| s.to.as_ref().map(|t| t.0.id.clone())).collect();
    let result = |done: usize, r: Result<()>| (done, r.err());
    let mut done = 0;
    // One call takes many songs at Spotify, and one song at YouTube.
    let size = if to.service == Service::Spotify { 40 } else { 1 };
    for part in ids.chunks(size) {
        if !progress(done, ids.len()) {
            break;
        }
        let added = match to.service {
            Service::Spotify => spotify::add(to, &target.id, part),
            Service::YouTube => youtube::add(to, &target.id, &part[0]),
        };
        if added.is_err() {
            return result(done, added);
        }
        done += part.len();
    }
    (done, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, seconds: u64) -> Track {
        Track {
            id: format!("{title}/{artist}"),
            title: title.into(),
            artist: artist.into(),
            duration: Some(Duration::from_secs(seconds)),
            ..Default::default()
        }
    }

    #[test]
    fn the_same_song_with_other_words() {
        let a = song("Don't Stop (feat. Other) - 2011 Remaster", "Some Body, Other", 200);
        assert!(likeness(&song("Dont Stop", "Some Body", 201), &song("Don’t Stop [Official Video]", "Some Body", 203)) >= SURE);
        assert!(likeness(&a, &song("Don't Stop", "Some Body", 201)) >= SURE, "{}", likeness(&a, &song("Don't Stop", "Some Body", 201)));
        assert!(likeness(&song("One", "A & B", 100), &song("One", "B", 101)) >= SURE);
    }

    #[test]
    fn other_songs_and_other_versions() {
        let a = song("Stop", "Some Body", 200);
        for other in [
            song("Stop (Live)", "Some Body", 200),
            song("Stop Remix", "Some Body", 200),
            song("Go", "Some Body", 200),
            song("Stop", "Some Body", 260),
        ] {
            assert_eq!(likeness(&a, &other), 0, "{}", other.title);
        }
        // The same title by somebody else is never added without asking.
        assert!(likeness(&a, &song("Stop", "Nobody", 200)) < SURE);
        assert!(best(&a, vec![song("Go", "x", 1)]).is_none());
        assert_eq!(best(&a, vec![song("Stop", "Nobody", 200), a.clone()]).unwrap().0, a);
    }

    #[test]
    fn found_songs_are_known_both_ways() {
        let mut known = Known::default();
        known.put("s1", "y1", Service::YouTube);
        assert_eq!((known.get("s1", Service::YouTube).unwrap(), known.get("y1", Service::Spotify).unwrap()), (&"y1".into(), &"s1".into()));
        let text = serde_json::to_string(&known).unwrap();
        assert_eq!(serde_json::from_str::<Known>(&text).unwrap(), known);
    }
}
