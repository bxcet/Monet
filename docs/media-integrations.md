# Media integrations

One integration: Windows system media transport controls (`monet-media/src/now_playing.rs`). It works
with any app that publishes a media session, the Spotify app and browsers with YouTube Music among them. There is no app-specific code.

## Behaviour

- Shows one session: a playing one is preferred, then the one Windows calls current.
- Reads title, artist, album, artwork (scaled to 384 px at most), status, timeline, shuffle, repeat.
- Commands: play/pause, previous, next, seek, shuffle, repeat. Controls the app does not offer are
  disabled.
- Position is extrapolated between timeline updates.
- Some apps publish a new title before the new artwork; artwork is read again after 1.5 s.
- The widget and panel take their colours from the artwork.

## Development tools

```powershell
cargo run -p monet-media --example fake_session   # silent session with title and artwork
cargo run -p monet-media --example media_dump     # prints state on change
```

`media_dump -- --mic` lists microphones and the programs that use them, and nudges the input level by 0.01, then restores it.
`media_dump -- 10 --test` also drives a session of its own and nudges the master volume by 0.01, then
restores it.

## Not implemented

Choosing between sessions, and:

| What | Why not |
|---|---|
| Spotify: signing in, library, playlists | Its Web API needs a client ID that the user registers with Spotify. Monet could not bring one along: such an ID allows a few named users only until Spotify approves the app |
| YouTube Music: signing in, library, playlists | There is no public API. The unofficial ones use the cookies of the browser, which Monet never reads |
| Song recognition | The licensed services need a contract and a key, and the recording would leave the computer. The free ways use interfaces that are not meant for others |
| Equaliser | Changing the sound of other programs needs an audio processing object, a driver that is installed with administrator rights and loaded into the audio service of Windows |

## Search for the song

A right click on the Now Playing widget has **Find on YouTube Music** and **Find on Spotify**. They open the search page of the service with title and artist
in the browser. Monet itself asks nobody.

## Lyrics

`crates/monet-shell/src/lyrics.rs` reads `.lrc` files from a folder that the user chooses (**Settings > Taskbar > Now Playing**). A file fits when its name has
the title and the artist in it as whole words, or is only the title. Lines with times follow the song, and a click on one goes there.

There is no search on the internet. The brief asks for "appropriately authorised sources". The free services collect texts from their users without a
licence of the owners, and the licensed ones need a contract. Players do not tell which file they play, so lyrics inside of music files cannot be read either.
