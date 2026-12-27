# Privacy

Monet has no account and no telemetry. Three things use the network, and each only after you
allow it: the weather forecast, lyrics from the internet, and larger covers. **Find on YouTube Music** and **Find on Spotify** in the menu of Now Playing open your browser with title and artist in the
address; only then does the service see them. Windows pages or apps that you open from Monet behave as they normally do.

## Network

| When | Where | What is sent |
|---|---|---|
| **Settings > Weather > Weather** is on and a place is chosen. Off by default | `api.open-meteo.com` and `air-quality-api.open-meteo.com`, HTTPS only | Latitude and longitude rounded to two decimals (about 1 km), and the user agent `Monet` |
| **Lyrics from the internet** is on, in the settings of the taskbar or after "Allow" in the Now Playing panel. Off by default | `lrclib.net` | Title, artist, album and length of everything that plays, also of videos, since Windows does not tell them apart |
| **Better covers from the internet** is on, in the same places. Off by default | `musicbrainz.org`, `coverartarchive.org`, `archive.org` | Title and artist of everything that plays, then the number of the release that was found |

As with any request, the service sees your IP address. Open-Meteo says that it keeps logs with coordinates and IP addresses
for 90 days. Requests are made while a weather widget is on the taskbar or the desktop, or a wallpaper shows the weather. Turning the weather off stops
them and deletes the stored forecast, and so does removing the widget from the taskbar while nothing on the desktop needs it. The network code is in
`crates/monet-weather/src/http.rs`; `crates/monet-music` uses it, and no other crate has any.

Monet does not find out where you are. You choose the place from a list inside the program, or type coordinates. Searching
the list sends nothing. Prayer times are calculated on this computer.
The usage widget asks nobody: it reads no login data and shows what the programs noted themselves.

## Read

| Data | Why |
|---|---|
| Installed apps, taskbar pins | Start and taskbar |
| Window titles, app ids, executable paths | Taskbar buttons |
| Notifications: program, title, text | Notifications widget, only while it is on the taskbar and Windows allows desktop programs to read them. In memory only |
| Window contents | Not read. The compositor draws the previews; Monet only says where |
| Media title, artist, album, artwork | Now Playing |
| Names of files in the folder with lyrics that you chose, and the one that fits the song | Lyrics |
| The program in front | Only when a profile has a rule. Not kept |
| Names of the programs with windows, of sound devices, battery and number of displays | Automation, only while a rule is on. Not kept |
| Pictures in the folder of an icon pack | Icons, only when you chose one |
| Audio devices and sessions | Volume panel |
| Network connection: name, address, speed | Quick Settings |
| Wi-Fi networks in range | Only when you open the Internet page. Windows asks for location access first, because networks reveal a place. Monet does not derive one |
| Paired Bluetooth devices, battery level | Quick Settings |
| Names of programs that use the microphone | Mark on the taskbar and the microphone page |
| Microphone level | Only while the microphone page is open. One number is kept, no sound is recorded. Windows shows its microphone mark meanwhile |
| Usage limits of Codex | Usage widget. The last lines of `~/.codex/sessions` are searched for the limits. These files hold your conversations: nothing else in them is parsed, kept or shown |
| Usage limits of Claude | Usage widget, only when you make `monet --claude-status` your status line command. Of the text that Claude Code hands over, only the limits are kept |
| Wallpaper, app theme | Colours |
| Place of the mouse on the desktop | Pictures that follow it, only while that is on. Not kept |
| User name and account picture | Start footer |
| CPU and memory totals, power capabilities | Widget, power menu |
| Computer name, battery level | Text widget, only when its text asks for them |
| Programs in the folders of PATH, folders while you type a path | Run box, only while it is open. Other computers are not asked while you type |
| Properties of files, owner and access list | The window for properties of Monet Files |
| Processes with load, programs that start with Windows, services, network connections | Monet Task Manager, only while it runs. Addresses are not looked up |
| Pictures of the screen | Monet Snip, only when you start it. Saved only where you say so, and reading text happens on this computer |
| Clipboard text | When you paste into a Monet text field |
| Everything you copy: text, pictures, file names, and which program it came from | Clipboard history, while its widget is on the taskbar or **Win + V** belongs to Monet (the default), and private mode is off |
| Key presses | Only with "Open with the Windows key", "Open with Alt + Tab" or one of the shortcuts under **Settings > Keys and menus** on; used to recognise these keys, not stored |

File search sends what you type to the Everything program on the same computer.

## Written

In `%LOCALAPPDATA%\Monet` (or `MONET_HOME`):

- `config.toml` and copies: settings, tasks of the widget on the desktop, pinned app ids, the chosen place, the words of the text widget, rules of the automation with their texts and program names, the folders of lyrics and icon pack, and programs hidden from the microphone mark.
- `emoji.toml`: the signs that you used last, unless that is switched off. `run.toml`: the commands of the run box, unless that is switched off. A command can hold a password: do not type one there, or switch it off.
- `tasks.toml`, `snip.toml`: settings of Monet Task Manager and Monet Snip, with the folder for pictures.
- `weather.json`: the last forecast, while the weather is on.
- `timetable.csv`: a mosque timetable, if you import one.
- `shelf.toml`: the paths on the file shelf. The files themselves are not copied, moved or deleted.
- `desktop.toml`: groups of icons with their names, names of the files on the desktop and where their icons are, while Monet shows icons there.
- `profiles.toml`: profiles with their theme, taskbar, wallpaper and widgets, with paths of pictures and the icon pack, and names of programs in their rules. No tasks and no pinned apps.
- `tags.toml`: tags given in Monet Files, with the paths of the files that have them.
- `files.toml`: favourite folders and the view of Monet Files. Also the folders of the tabs of the last window. Other folders that were visited, names and searches are not kept.
- `wallpaper-before.toml` and the folder `wallpaper-before`: your old wallpaper with a copy of the picture, while Monet chooses the
  wallpaper. `wallpaper-live.toml` and the folder `wallpaper`: paths of your wallpapers, and pictures that Monet made.
  Finding the front of a picture happens on this computer.
- `masks`: the fronts that you painted, and people and things that Monet found. The name of the picture is not in them. The model that finds them is
  part of `monet.exe` and runs on this computer.
- Outside of this folder, only while **Replace File Explorer with Monet Files** is on: the entries in the registry that [file-manager.md](file-manager.md) describes.
- Outside of this folder, only while the equaliser is on: `Monet.txt` and a block in `config.txt` in the folder of settings of Equalizer APO.
- `claude-usage.json`: the last limits that Claude Code reported.
- `timers.toml`: timers with their names, stopwatch and laps.
- `usage.toml`: app ids, launch counts, last launch time.
- `recovery.log`: events and error or crash messages. Starts over after 64 KB.
- `taskbar.state`, `icons.state`, `crash.marker`.

## Clipboard history

On by default, because Win + V opens it. It is off when that key is given back to Windows and no clipboard widget is on the taskbar. Kept in memory only: it is gone when Monet quits or it is switched off, and it is
never written to a file, a log or the network. What was on the clipboard before is not read. By default an entry is forgotten
after 24 hours.

Not recorded: copies that a program marks as private (`ExcludeClipboardContentFromMonitorProcessing`,
`CanIncludeInClipboardHistory` with 0, `Clipboard Viewer Ignore`), copies from the programs in **Settings > Clipboard >
Never from** (password managers by default), and texts that look like card numbers, private keys or access tokens. A password
copied from an ordinary program cannot be told from any other word and is recorded. Pinned entries stay until Monet quits.

## Passwords and searches

A Wi-Fi password that you type goes to Windows, which stores it in its own network profile as it does for its own settings.
Monet keeps it in memory only until then and never writes it to a file or log.

Search text is not saved. The clipboard is written when you copy from Monet. Deleting the folder
(with Monet closed and the taskbar restored) removes what Monet stored.
