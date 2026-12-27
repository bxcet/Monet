# Media integrations

The Now Playing widget uses the system media transport controls of Windows (`monet-media/src/now_playing.rs`). It works
with any app that publishes a media session, the Spotify app and browsers with YouTube Music among them. Monet Music, below, also talks to the two services.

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
| Song recognition | The licensed services need a contract and a key, and the recording would leave the computer. The free ways use interfaces that are not meant for others |
| Equaliser | Changing the sound of other programs needs an audio processing object, a driver that is installed with administrator rights and loaded into the audio service of Windows |

## Search for the song

A right click on the Now Playing widget has **Find on YouTube Music** and **Find on Spotify**. They open the search page of the service with title and artist
in the browser. Monet itself asks nobody.

## Lyrics

`crates/monet-shell/src/lyrics.rs` reads `.lrc` files from a folder that the user chooses (**Settings > Taskbar > Now Playing**). A file fits when its name has
the title and the artist in it as whole words, or is only the title. Lines with times follow the song, and a click on one goes there.

Files come first. After that, and only when **Lyrics from the internet** is on, Monet asks [LRCLIB](https://lrclib.net/docs), an open library without accounts
(`crates/monet-music/src/lrclib.rs`). Where it knows the time of each word, the words fill one after the other; else whole lines move. LRCLIB publishes no
licence for the texts, which its users collect. The switch is off by default for that reason too. Lyrics are not stored.

## Monet Music

`monet --music`, or the quaver in the Now Playing widget. A process of its own (`crates/monet-shell/src/music.rs`, services in `crates/monet-music`).

- Playlists and liked songs of both services, saved albums, songs played lately and most (Spotify), search in both, queue of Spotify, sorting, filtering,
  making and renaming playlists, adding, removing and liking songs, devices of Spotify, volume of the playing program, timer that pauses.
- **Nothing plays inside the window.** Spotify plays on a device of Spotify Connect, by default the program on this computer, and needs Premium for that. Without it, the
  song opens in Spotify. YouTube Music opens on its page in the browser: YouTube lets other programs play only with its video player, which must stay visible, and
  Monet Music shows no videos. For the same reason the queue cannot hold songs of YouTube.
- Only music is shown: videos of other categories are left out of the lists, and a video in a browser is not shown as playing. A page counts as music when it names an album,
  or when the title is in a list that was opened.

### Signing in

Both services give access only to registered programs, and Monet cannot bring a registration along. The user makes one: an app at
`developer.spotify.com` with the redirect `http://127.0.0.1:43217/callback`, and at Google a project with the YouTube Data API v3 and an OAuth client of the type Desktop app. The
sign-in happens in the browser (OAuth 2.0 with PKCE). The key that lasts is in the Credential Manager of Windows, the short one only in memory.

While a Google project is in test mode, Google ends its sign-ins after 7 days.

### Bringing playlists together

A pair is one playlist on each side. Monet compares title, artist and length, ignores additions such as "Official Video", and never takes a live version or a remix for
the original. The user sees what was found before it is added. Pairs can also be brought together by themselves when the program starts, at most every 12 hours; then only sure matches are added.
Songs are never removed. Google allows about 100 searches and 200 added songs in a day. What was found is remembered, so the next day goes on from there.

### Terms of the services

- Spotify's developer policy (III.5) does not allow showing its streams together with content of another service, lyrics among it. Monet takes title and position from Windows and not
  from Spotify's interface, but whoever wants to be sure leaves lyrics off while using Spotify.
- YouTube content is not stored, and its sound is not separated from the video.
