//! Spotify, YouTube and LRCLIB, for Monet Music.
//!
//! Only the documented interfaces of the services are used, with an application key that the user has registered there. Every call
//! waits for the network, so none belongs on the thread of the interface. Nothing is sent before the user has signed in, or has
//! allowed the search for lyrics.

pub mod auth;
pub mod lrclib;
pub mod spotify;
pub mod sync;
pub mod youtube;

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use monet_weather::http::{Reply, Request, send};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Service {
    Spotify,
    YouTube,
}

impl Service {
    pub const ALL: [Self; 2] = [Self::Spotify, Self::YouTube];

    pub fn name(self) -> &'static str {
        match self {
            Self::Spotify => "Spotify",
            Self::YouTube => "YouTube Music",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Option<Duration>,
    pub art: Option<String>,
    /// The entry in a playlist, which is what gets removed on YouTube.
    pub entry: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Playlist {
    pub service: Service,
    /// [`LIKED`] for the songs with a heart.
    pub id: String,
    pub name: String,
    pub count: Option<u32>,
    pub art: Option<String>,
    /// The user may change it.
    pub own: bool,
}

/// Stands for the liked songs, which are no playlist of their own at Spotify.
pub const LIKED: &str = "liked";

#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// No answer.
    Offline,
    /// The sign-in is not valid any more.
    SignedOut,
    /// Too many calls. With seconds, if the service says how long.
    Busy(Option<u64>),
    /// Not allowed or not possible, with the words of the service.
    Refused(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Offline => write!(f, "There is no answer. Is the computer online?"),
            Self::SignedOut => write!(f, "The sign-in has ended. Sign in again in the settings."),
            Self::Busy(Some(s)) => write!(f, "Too many requests. Try again in {} minutes.", s.div_ceil(60)),
            Self::Busy(None) => write!(f, "The limit of the service for today is reached. Try again tomorrow."),
            Self::Refused(why) => write!(f, "{why}"),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// Makes a value of a reply, or an error with the reason that the service gives.
fn read(reply: Option<Reply>) -> Result<Value> {
    let reply = reply.ok_or(Error::Offline)?;
    let value: Value = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
    match reply.status {
        200..=299 => Ok(value),
        401 => Err(Error::SignedOut),
        status => {
            let error = &value["error"];
            let words = error["message"].as_str().or(value["error_description"].as_str()).unwrap_or("").to_owned();
            let reason = error["errors"][0]["reason"].as_str().or(error["reason"].as_str()).unwrap_or("").to_lowercase();
            if status == 429 || reason.contains("quota") || reason.contains("ratelimit") {
                return Err(Error::Busy(reply.retry_after));
            }
            Err(Error::Refused(if words.is_empty() { format!("The service answered with error {status}.") } else { plain(&words) }))
        }
    }
}

/// Without the tags that YouTube puts into its messages, and not endless.
fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in text.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out.chars().take(240).collect()
}

/// A picture of an album or a playlist, from the servers of the two services only.
pub fn picture(address: &str) -> Option<Vec<u8>> {
    let (host, path) = address.strip_prefix("https://")?.split_once('/')?;
    const HOSTS: [&str; 6] = [".scdn.co", ".spotifycdn.com", ".ytimg.com", ".ggpht.com", ".googleusercontent.com", ".spotify.com"];
    if !HOSTS.iter().any(|h| host.ends_with(h)) || host.contains(['@', ':']) {
        return None;
    }
    let reply = send(&Request { method: "GET", host, path: &format!("/{path}"), headers: &[], body: &[] })?;
    (reply.status == 200).then_some(reply.body)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or("").to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(status: u32, body: &str) -> Option<Reply> {
        Some(Reply { status, body: body.into(), retry_after: None })
    }

    #[test]
    fn reasons_of_the_services() {
        assert_eq!(read(None), Err(Error::Offline));
        assert_eq!(read(reply(401, "{}")), Err(Error::SignedOut));
        let quota = r#"{"error":{"code":403,"message":"The request cannot be completed because you have exceeded your <a href=\"/x\">quota</a>.","errors":[{"reason":"quotaExceeded"}]}}"#;
        assert_eq!(read(reply(403, quota)), Err(Error::Busy(None)));
        let premium = r#"{"error":{"status":403,"message":"Player command failed: Premium required","reason":"PREMIUM_REQUIRED"}}"#;
        assert_eq!(read(reply(403, premium)), Err(Error::Refused("Player command failed: Premium required".into())));
        assert_eq!(read(reply(204, "")), Ok(Value::Null));
        assert_eq!(plain("a <b>c</b>"), "a c");
    }

    #[test]
    fn pictures_come_from_the_services_only() {
        for bad in ["http://i.scdn.co/a", "https://example.com/a", "https://evil@i.scdn.co:1/a", "https://scdn.co.example.com/a"] {
            assert_eq!(picture(bad), None);
        }
    }
}
