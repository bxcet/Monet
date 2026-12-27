//! Lyrics and covers of songs from open libraries: LRCLIB, MusicBrainz and the Cover Art Archive.
//!
//! None of them has accounts or keys. Every call waits for the network, so none belongs on the thread of the interface. Nothing is
//! sent before the user has allowed it.

pub mod covers;
pub mod lrclib;

use serde_json::Value;

use monet_weather::http::Reply;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    /// No answer, or none that can be used now.
    Offline,
    /// The library says no, or that it does not have this.
    Refused(u32),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Offline => write!(f, "There is no answer. Is the computer online?"),
            Self::Refused(status) => write!(f, "The library answered with error {status}."),
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

fn read(reply: Option<Reply>) -> Result<Value> {
    let reply = reply.ok_or(Error::Offline)?;
    match reply.status {
        200..=299 => serde_json::from_slice(&reply.body).map_err(|_| Error::Offline),
        status => Err(Error::Refused(status)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_the_libraries() {
        let reply = |status, body: &str| Some(Reply { status, body: body.into(), ..Default::default() });
        assert_eq!(read(None), Err(Error::Offline));
        assert_eq!(read(reply(404, "{}")), Err(Error::Refused(404)));
        assert_eq!(read(reply(200, "[]")), Ok(serde_json::json!([])));
        assert_eq!(read(reply(200, "<html>")), Err(Error::Offline));
    }
}
