# Media integrations

One integration: Windows system media transport controls (`monet-media/src/now_playing.rs`). It works
with any app that publishes a media session. There is no app-specific code.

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

YouTube Music or Spotify integration, lyrics, song recognition, equaliser, choosing between sessions.
