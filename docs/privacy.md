# Privacy

Monet has no account, telemetry or network code. Checked: the dependency list has no networking
crate, no `Win32_Networking` feature is enabled, and the sources use no socket or HTTP API. Windows
pages or apps that you open from Monet behave as they normally do.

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

- `config.toml` and copies: settings and pinned app ids.
- `usage.toml`: app ids, launch counts, last launch time.
- `recovery.log`: events and error or crash messages. Starts over after 64 KB.
- `taskbar.state`, `crash.marker`.

Search text is not saved. The clipboard is written when you copy from Monet. Deleting the folder
(with Monet closed and the taskbar restored) removes what Monet stored.
