# Media integrations

The Now Playing widget uses the system media transport controls of Windows (`monet-media/src/now_playing.rs`). It works
with any app that publishes a media session, the Spotify app and browsers with YouTube Music among them.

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

## Search for the song

A right click on the Now Playing widget has **Find on YouTube Music** and **Find on Spotify**. They open the search page of the service with title and artist
in the browser. Monet itself asks nobody.

## Lyrics

`crates/monet-shell/src/lyrics.rs` reads `.lrc` files from a folder that the user chooses (**Settings > Taskbar > Now Playing**). A file fits when its name has
the title and the artist in it as whole words, or is only the title. Lines with times follow the song, and a click on one goes there.

Files come first. After that, and only when **Lyrics from the internet** is on, Monet asks [LRCLIB](https://lrclib.net/docs), an open library without accounts
(`crates/monet-music/src/lrclib.rs`). Where it knows the time of each word, the words fill one after the other; else whole lines move. LRCLIB publishes no
licence for the texts, which its users collect. The switch is off by default for that reason too. Lyrics are not stored.

The lyrics are in the Now Playing panel, which grows when there are some and stays as it was when there are none. The first time it asks whether it may
look on the internet.

## Covers

Players hand over small pictures. With **Better covers from the internet** on, Monet looks for the release at [MusicBrainz](https://musicbrainz.org/doc/MusicBrainz_API) and takes its picture from the
[Cover Art Archive](https://coverartarchive.org) (`crates/monet-music/src/covers.rs`). When title and artist do not fit for sure, the picture of the player stays. Covers are kept in memory only.

## Equaliser

Changing the sound of other programs needs a driver that Windows loads into its audio service. Monet brings none. When
[Equalizer APO](https://sourceforge.net/projects/equalizerapo/) (GPL, installed by the user, with administrator rights) is there, the Sound panel controls it
(`crates/monet-platform/src/equaliser.rs`):

- `Monet.txt` in its folder of settings holds the curve of each output, by the GUID of the device, and `config.txt` gets a block that refers to it. Everything else in there stays as it is.
  Switching off, and removing Monet, takes both away.
- Five bands with frequency, gain and Q, five presets, loudness before the bands, and a protection that makes everything quieter by as much as the bands add.
- Every output has its own curve, so it changes with the output.
- An output has to be switched on in the Configurator of Equalizer APO. Monet cannot see whether it is.

It has never been heard: the test machine has no Equalizer APO. The format follows its [documentation](https://sourceforge.net/p/equalizerapo/wiki/Configuration%20reference/).
