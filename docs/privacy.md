# Privacy

Monet has no account and no telemetry. One feature uses the network, and only after you allow it: the
weather forecast. Windows pages or apps that you open from Monet behave as they normally do.

## Network

| When | Where | What is sent |
|---|---|---|
| **Settings > Weather > Weather** is on and a place is chosen. Off by default | `api.open-meteo.com` and `air-quality-api.open-meteo.com`, HTTPS only | Latitude and longitude rounded to two decimals (about 1 km), and the user agent `Monet` |

As with any request, the service sees your IP address. Open-Meteo says that it keeps logs with coordinates and IP addresses
for 90 days. Turning the weather off, or removing its widget from the
taskbar, stops all requests and deletes the stored forecast. The network code is in
`crates/monet-weather/src/http.rs`; no other crate has any.

Monet does not find out where you are. You choose the place from a list inside the program, or type coordinates. Searching
the list sends nothing. Prayer times are calculated on this computer.

## Read

| Data | Why |
|---|---|
| Installed apps, taskbar pins | Start and taskbar |
| Window titles, app ids, executable paths | Taskbar buttons |
| Media title, artist, album, artwork | Now Playing |
| Audio devices and sessions | Volume panel |
| Wallpaper, app theme | Colours |
| User name and account picture | Start footer |
| CPU and memory totals, power capabilities | Widget, power menu |
| Clipboard text | Only when you paste into a Monet text field |
| Key presses | Only with "Open with the Windows key" on; used to see whether the Windows key was pressed alone, not stored |

File search sends what you type to the Everything program on the same computer.

## Written

In `%LOCALAPPDATA%\Monet` (or `MONET_HOME`):

- `config.toml` and copies: settings, pinned app ids and the chosen place.
- `weather.json`: the last forecast, while the weather is on.
- `timetable.csv`: a mosque timetable, if you import one.
- `usage.toml`: app ids, launch counts, last launch time.
- `recovery.log`: events and error or crash messages. Starts over after 64 KB.
- `taskbar.state`, `crash.marker`.

Search text is not saved. The clipboard is written when you copy from Monet. Deleting the folder
(with Monet closed and the taskbar restored) removes what Monet stored.
