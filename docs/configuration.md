# Configuration

Source: `crates/monet-shell/src/config.rs`.

## Files

In `%LOCALAPPDATA%\Monet`, or the folder in `MONET_HOME`.

| File | Contents |
|---|---|
| `config.toml` | Settings |
| `config.last-good.toml` | Copy of the last `config.toml` that loaded |
| `config.broken.toml` | Copy of a `config.toml` that did not parse |
| `usage.toml` | Launch count and last launch time per app |
| `shelf.toml` | Paths on the file shelf |
| `emoji.toml`, `run.toml` | The signs and commands used last |
| `profiles.toml` | Profiles: their names, when they come by themselves, and the part of the settings that each one holds |
| `tags.toml` | Written by Monet Files: tags and the paths of their files |
| `files.toml` | Written by Monet Files: `favourites`, `colors` (of folders), `hidden`, `deep` (search in subfolders), `preview`, `view` (`details`, `list`, `pictures`, `gallery`), `size`, `column`, `descending`, `window` |
| `wallpaper-before.toml`, `wallpaper-before\` | The wallpaper of Windows before Monet changed it, with copies of the pictures |
| `wallpaper-live.toml` | What the process on the desktop draws, written by the shell |
| `wallpaper\` | Pictures that Monet made for Windows |
| `masks\` | Painted fronts of pictures |
| `claude-usage.json` | Usage limits of Claude, written by `--claude-status` |
| `timers.toml` | Timers, stopwatch and laps. Running times are UTC in milliseconds |
| `desktop.toml` | Places of the icons on the desktop, by name, in columns and rows |
| `taskbar.state`, `icons.state`, `crash.marker`, `recovery.log` | See [recovery.md](recovery.md) |

## `config.toml`

| Key | Type | Default | Allowed |
|---|---|---|---|
| `version` | integer | 3 | Rewritten to 3. A lower number adds the widgets that came later (tray, quick settings) once |
| `appearance.mode` | string | `"auto"` | `auto`, `light`, `dark` |
| `appearance.wallpaper-color` | bool | `true` | |
| `appearance.accent` | string | `"#4c6fd8"` | `#rrggbb` (6 digits; unparsable text gives the default) |
| `appearance.variant` | string | `"tonal-spot"` | `tonal-spot`, `vibrant`, `expressive`, `fidelity`, `content`, `neutral`, `monochrome`, `rainbow`, `fruit-salad` |
| `appearance.contrast` | float | 0.0 | -1.0 to 1.0, clamped |
| `appearance.oled-black` | bool | `false` | |
| `appearance.icons` | string | `"original"` | `original`, `themed` |
| `appearance.icon-pack` | path | empty | Folder with pictures (`.png`, `.ico`, `.webp`, `.bmp`, `.jpg`) named like the app or its program. Capital letters, spaces and signs do not count |
| `appearance.own-icons` | table | empty | App id and picture, chosen by a right click on the taskbar |
| `appearance.animation-speed` | float | 1.0 | 0.25 to 4.0, clamped (settings slider: 0.5 to 2.0) |
| `appearance.reduced-motion` | bool | `false` | |
| `taskbar.height` | float (dp) | 56.0 | 44.0 to 80.0, clamped |
| `taskbar.floating` | bool | `false` | |
| `taskbar.all-monitors` | bool | `true` | |
| `taskbar.replace-windows-taskbar` | bool | `true` | Files from before version 4 get it once, and `show-desktop` at the right end. Off in safe mode |
| `taskbar.fill` | bool | `false` | Widgets share the free room, so that none is left between them |
| `taskbar.left` | array | `["start","search","apps"]` | widget names |
| `taskbar.center` | array | `["now-playing"]` | widget names |
| `taskbar.right` | array | `["tray","system","volume","quick-settings","clock"]` | widget names |
| `taskbar.pinned` | array of app ids | unset | Unset: filled from the Windows taskbar pins |
| `taskbar.tray-pinned` | array of file names | `[]` | Tray icons of these programs stay on the taskbar, for example `"app.exe"` |
| `automation` | array | empty | Rules with `when` and `then`, see `crates/monet-shell/src/automation.rs`. `off = true` keeps one without using it |
| `taskbar.auto-hide.when` | string | `"never"` | `never`, `always`, `covered` (while a window lies over its place) |
| `taskbar.auto-hide.show-after`, `.hide-after` | integer | 100, 500 | Milliseconds, up to 2000 and 10000 |
| `taskbar.auto-hide.edge` | float (dp) | 2.0 | 1.0 to 16.0, clamped. Height of the strip that calls it |
| `taskbar.auto-hide.pace` | string | `"normal"` | `at-once`, `slow`, `normal`, `fast` |
| `taskbar.auto-hide.line`, `.attention` | bool | `false`, `true` | A line at the edge while it is away; comes when a program asks for attention |
| `shortcuts.tasks`, `.snip` | boolean | `true` | Ctrl + Shift + Esc opens Monet Task Manager, Win + Shift + S opens Monet Snip |
| `shortcuts.clipboard`, `.emoji`, `.run` | boolean | `true` | Win + V, Win + . (and ;) and Win + R open the panels of Monet. The first also keeps the clipboard history running |
| `lyrics.online` | boolean | `false` | Asks LRCLIB for lyrics, see [privacy.md](privacy.md) |
| `lyrics.covers` | boolean | `false` | Asks MusicBrainz and the Cover Art Archive for larger covers |
| `lyrics.asked` | boolean | `false` | The question in the Now Playing panel was answered |
| `lyrics.looks.size`, `.centered`, `.words`, `.fade`, `.shift` | 0 to 3, booleans, milliseconds | `1`, `false`, `true`, `true`, `0` | Look and movement of the lyrics |
| `lyrics.folder` | path | empty | Folder with `.lrc` files, looked through three levels deep |
| `start.pinned` | array of app ids | unset | Unset: filled from the Windows taskbar pins |
| `start.windows-key` | bool | `false` | |
| `start.hidden` | array of app ids | `[]` | Only found by a search |
| `start.place` | string | `"button"` | `button`, `left`, `middle` |
| `start.columns`, `.height`, `.icon` | integer, dp, dp | 6, 760, 44 | 4 to 10, 420 to 1200, 24 to 64, clamped |
| `start.names`, `.list`, `.letters`, `.search-below` | bool | `true`, `false`, `false`, `false` | Names under icons, rows and not tiles, all apps by letter, search field below |
| `start.show-pinned`, `.show-used`, `.show-all` | bool | `true`, `false`, `true` | Parts of Start |
| `start.account`, `.files`, `.settings` | bool | `true` | Buttons at the bottom |
| `switcher.alt-tab` | bool | `false` | Alt + Tab opens Monet's switcher |
| `switcher.size` | float (dp) | 150.0 | 80.0 to 300.0, clamped. Height of the pictures; they get smaller when there are many |
| `search.files` | bool | `true` | |
| `search.settings` | bool | `true` | |
| `search.calculator` | bool | `true` | |
| `location.name`, `.latitude`, `.longitude`, `.timezone` | string, float, float, string | unset | The place for weather and prayer times. `timezone` is a Windows key name; empty means the zone of this computer |
| `weather.enabled` | bool | `false` | Allows requests to Open-Meteo. They are made only for the `weather` widget, on the taskbar or the desktop, or a wallpaper of the kind `weather` |
| `weather.fahrenheit`, `weather.miles` | bool | `false` | |
| `weather.refresh-minutes` | integer | 30 | 10 to 720, clamped |
| `prayers.method` | string | `"muslim-world-league"` | See [prayer-times.md](prayer-times.md) |
| `prayers.asr` | string | `"standard"` | or `"hanafi"` |
| `prayers.high-latitude` | string | `"middle-of-night"` | `"seventh-of-night"`, `"angle-based"` |
| `prayers.adjust` | 6 integers | zeros | Minutes for Fajr, sunrise, Dhuhr, Asr, Maghrib, Isha; -60 to 60. For calculated times only |
| `prayers.hijri-adjust` | integer | 0 | -2 to 2 days |
| `prayers.notify` | bool | `false` | Notice when a prayer begins |
| `prayers.own-timetable` | bool | `false` | Use `timetable.csv` in the data folder |
| `quick.tiles` | array of `{ tile, large }` | 8 tiles | `tile`: `internet`, `bluetooth`, `microphone`, `sound`, `screenshot`, `dark-theme`, `themed-icons`, `night-light`, `project`, `focus`. A tile listed twice is kept only the first time |
| `quick.quiet-microphone-apps` | array of names | `[]` | Programs that may use the microphone without a mark on the taskbar |
| `clipboard.size` | integer | 50 | 10 to 200, clamped. Pinned entries do not count |
| `clipboard.keep-hours` | integer | 24 | 0 to 168. 0 keeps entries until Monet quits |
| `clipboard.private` | bool | `false` | Records nothing |
| `clipboard.skip-secrets` | bool | `true` | Leaves out card numbers, private keys and access tokens |
| `clipboard.excluded` | string | password managers | File names of programs, separated by commas |
| `clipboard.paste` | bool | `true` | A click puts the entry into the program in front |
| `clipboard.compact`, `.details`, `.pinned-first`, `.at-mouse` | bool | `false`, `true`, `false`, `false` | One line for each entry, program and age, pinned ones on top, opens beside the mouse |
| `clipboard.lines`, `.rows`, `.width` | integer, integer, dp | 2, 6, 440 | 1 to 5, 3 to 12, 360 to 720, clamped |
| `emoji.tone`, `.size` | integer, dp | 0, 46 | Skin tone 0 to 5; 36 to 64, clamped |
| `emoji.recent`, `.collect`, `.at-mouse` | bool | `true`, `false`, `false` | Remembers the last ones, chooses several before they are put in, opens beside the mouse |
| `run.remember`, `.keep-open`, `.at-mouse` | bool | `true`, `false`, `false` | Keeps commands in `run.toml`, consoles stay open, opens beside the mouse |
| `equaliser.on`, `.guard` | bool | `false`, `true` | Uses Equalizer APO; quieter by as much as the bands add |
| `equaliser.devices.<id>` | `before`, `bands` | flat | For each output: loudness before it (-20 to 0 dB), and five bands `[frequency, gain, Q]` with 20 to 20000 Hz, -12 to 12 dB and 0.3 to 6 |
| `files.start`, `.folder` | string, path | `"home"`, empty | `home`, `last` (tabs of the last window), `folder` |
| `files.row` | float (dp) | 36.0 | 24.0 to 56.0, clamped |
| `files.checkboxes`, `.single-click`, `.stripes`, `.pictures` | bool | `false` | |
| `files.endings`, `.folders-first`, `.date`, `.kind`, `.size`, `.status` | bool | `true` | Endings of names, order, columns, line at the bottom |
| `files.side`, `.side-recent`, `.side-folders`, `.side-drives`, `.side-tags`, `.side-bin` | bool | `true` | The list at the side and its parts |
| `files.side-width` | float (dp) | 216.0 | 160.0 to 340.0, clamped |
| `usage.warn-at` | integer | 90 | Percent of a Claude or Codex limit that brings a notice. 0 to 100, 0 turns it off |
| `notifications.banners` | bool | `false` | Monet shows banners while Do Not Disturb of Windows is on |
| `notifications.corner` | string | `"bottom-right"` | `top-left`, `top-right`, `bottom-left`, `bottom-right` |
| `notifications.seconds` | integer | 6 | 2 to 30, clamped |
| `notifications.hide-text` | bool | `false` | Banners name only the program |
| `notifications.sound` | bool | `false` | |
| `notifications.muted` | array of app ids | `[]` | Programs without banners. A name where Windows knows no id |
| `text.content` | string | `"Hello, {username}"` | Text widget. Live values: `{time}`, `{date}`, `{username}`, `{hostname}`, `{battery}`, `{cpu}`, `{ram}`, `{weather}`, `{next_prayer}`, `{now_playing}`. Other names in braces stay as they are |
| `text.open` | string | `""` | What a click opens: program, file, folder or address. Empty: the settings |
| `text.tooltip` | string | `""` | Empty: the same as the text. The same live values |
| `text.bold`, `text.accent` | bool | `false` | |
| `clock.hours-24` | bool | `true` | |
| `clock.seconds` | bool | `false` | |
| `clock.date` | bool | `true` | |

| `wallpaper.enabled` | bool | `false` | |
| `wallpaper.source` | table | generated | See below |
| `wallpaper.fit` | string | `"fill"` | `fill`, `fit`, `stretch`, `center`, `tile`, `span` |
| `wallpaper.displays.<name>` | table | none | A source for one display, by its name in Windows |
| `wallpaper.schedule` | list | empty | `at` (`sunrise`, `sunset`, `HH:MM`) and `source`. Replaces `wallpaper.source` |
| `wallpaper.motion` | bool | `false` | Generated pictures move |
| `wallpaper.parallax` | bool | `false` | Pictures follow the mouse a little. With `fill`, `stretch` and `span` |
| `wallpaper.clock.*` | table | off | `enabled`, `depth`, `front` (`sky` or `things`), `tolerance`, `mask`, `x`, `y`, `size`, `weight`, `stacked`, `color`, `blur`, `separation` |

A wallpaper source has a `kind`: `picture` (`path`), `folder` (`path`, `minutes`, `shuffle`, `skip`), `color` (`color`), `gradient`
(`from`, `to`, `turns`), `scene` (`style`: `shapes`, `waves`, `rings`, `aurora`, `contours`; `color`; `number`), `video` (`path`: mp4, m4v, mov, mkv,
webm, avi or wmv), `weather` (`number`) or `sky`, which always shows the same weather (`outside`: `clear`, `clouds`, `overcast`, `fog`, `rain`,
`snow`, `storm`; `light`: `day`, `dusk`, `night`; `number`).

| `desktop.opacity` | float | 1.0 | 0.2 to 1.0. Of the background of the widgets |
| `desktop.depth` | bool | `false` | Widgets stand behind the front of the wallpaper |
| `desktop.cards` | list | empty | Widgets on the desktop: `id`, `kind`, `display` (empty for the main one), `x`, `y` (dp), `w`, `h` (cells), `tasks`. At most 40 |
| `desktop.kept-tasks` | list | empty | Tasks of a widget that was removed |
| `desktop.icons.enabled` | bool | `false` | Icons of Monet instead of those of Explorer |
| `desktop.icons.all` | bool | `false` | Icons on all displays |
| `desktop.icons.size`, `.spacing` | float | 48, 8 | 24 to 128, 0 to 64 |
| `desktop.icons.labels`, `.snap`, `.bin` | bool | `true` | Names, places on the grid only, the Recycle Bin |
| `desktop.icons.arrange` | string | `"free"` | `free`, `name`, `kind`, `modified` |

Kinds of widgets on the desktop: `clock`, `dial`, `date`, `calendar`, `weather`, `media`, `system`, `timer`, `prayer`, `usage`, `tasks`.

Widget names: `start`, `search`, `apps`, `now-playing`, `tray`, `weather`, `prayer`, `brightness`, `quick-settings`, `volume`, `system`, `timer`, `text`, `clipboard`, `shelf`, `usage`, `notifications`, `clock`, `show-desktop`.
`show-desktop` as the last one on the right reaches the edge of the taskbar.
A widget listed twice is kept only the first time. App ids are AppUserModelIDs.

## Loading and saving

- Missing file: defaults. Missing keys: their defaults. Unknown keys are ignored, and lost at the next
  save.
- A file that does not parse (bad TOML, wrong type, unknown enum value) is copied to
  `config.broken.toml`, and the last good file is used.
- The file is read at start only. Edit it while Monet is closed, or the next change in Settings
  overwrites it.
- Writes go to a temporary file, then rename.
- In safe mode Monet starts with defaults and does not save the configuration.

## Environment variables

| Name | Effect |
|---|---|
| `MONET_HOME` | Data folder |
| `MONET_SOFTWARE` | Set to anything: render on the CPU (WARP) |
| `MONET_SETUP` | For tests: a folder in which the setup program installs, with its own Start menu |
| `MONET_RECENT` | For tests: a folder with shortcuts that stands for the recent files of Windows |
| `MONET_DISPLAYS` | For tests: pretended displays for widgets and icons, `left,top,right,bottom,scale` separated by `;` |
| `MONET_DESKTOP` | For tests: the icons on the desktop show this folder and not the real one. A second one after `;` stands for the desktop of all users |
| `MONET_EQUALISER` | For tests: this folder stands for the one with the settings of Equalizer APO |

## Command line (`monet.exe`)

| Switch | Effect on the running Monet |
|---|---|
| none | Opens Start (starts Monet if not running) |
| `--start` | Opens or closes Start |
| `--settings`, `--desktop-settings`, `--wallpaper-settings` | Opens settings, or one page of them |
| `--tasks`, `--snip` | Runs Task Manager or Snip as a process of its own. They keep their settings in `tasks.toml` and `snip.toml` |
| `--volume`, `--media`, `--calendar`, `--tray`, `--weather`, `--prayer`, `--brightness`, `--quick`, `--timer`, `--clipboard`, `--emoji`, `--run`, `--shelf`, `--usage`, `--notifications` | Opens or closes that panel. `--tray` needs the Windows taskbar to be replaced, `--brightness`, `--quick`, `--usage` and `--notifications` their widget |
| `--quit` | Quits |
| `--switcher` | Opens the app switcher with a search field. It stays open until something is chosen |
| `--claude-status [command]` | Works without a running Monet. Status line command for Claude Code: keeps its usage limits. With a command behind it, that one gets the same text and says what is shown |
| `--files [path]` | Works without a running Monet. Opens a window of [Monet Files](file-manager.md) in a process of its own |
| `--live-wallpaper <pid>`, `--desktop <pid>` | Internal: draws the wallpaper or the icons on the desktop until that process ends |
| `--wait <pid>` | Internal, used by Restart: waits up to 5 s for that process first |

A switch other than `--wait`, `--files` and `--claude-status` does nothing when Monet is not running. It does not start it.

`monet-recovery.exe`: `--restore` (default), `--status`, `--watch <pid>`.
