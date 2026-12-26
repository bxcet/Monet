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
| `taskbar.state`, `crash.marker`, `recovery.log` | See [recovery.md](recovery.md) |

## `config.toml`

| Key | Type | Default | Allowed |
|---|---|---|---|
| `version` | integer | 2 | Rewritten to 2. A lower number adds the tray widget once |
| `appearance.mode` | string | `"auto"` | `auto`, `light`, `dark` |
| `appearance.wallpaper-color` | bool | `true` | |
| `appearance.accent` | string | `"#4c6fd8"` | `#rrggbb` (6 digits; unparsable text gives the default) |
| `appearance.variant` | string | `"tonal-spot"` | `tonal-spot`, `vibrant`, `expressive`, `fidelity`, `content`, `neutral`, `monochrome`, `rainbow`, `fruit-salad` |
| `appearance.contrast` | float | 0.0 | -1.0 to 1.0, clamped |
| `appearance.oled-black` | bool | `false` | |
| `appearance.icons` | string | `"original"` | `original`, `themed` |
| `appearance.animation-speed` | float | 1.0 | 0.25 to 4.0, clamped (settings slider: 0.5 to 2.0) |
| `appearance.reduced-motion` | bool | `false` | |
| `taskbar.height` | float (dp) | 56.0 | 44.0 to 80.0, clamped |
| `taskbar.floating` | bool | `false` | |
| `taskbar.all-monitors` | bool | `true` | |
| `taskbar.replace-windows-taskbar` | bool | `false` | |
| `taskbar.left` | array | `["start","search","apps"]` | widget names |
| `taskbar.center` | array | `["now-playing"]` | widget names |
| `taskbar.right` | array | `["tray","system","volume","clock"]` | widget names |
| `taskbar.pinned` | array of app ids | unset | Unset: filled from the Windows taskbar pins |
| `taskbar.tray-pinned` | array of file names | `[]` | Tray icons of these programs stay on the taskbar, for example `"app.exe"` |
| `start.pinned` | array of app ids | unset | Unset: filled from the Windows taskbar pins |
| `start.windows-key` | bool | `false` | |
| `search.files` | bool | `true` | |
| `search.settings` | bool | `true` | |
| `clock.hours-24` | bool | `true` | |
| `clock.seconds` | bool | `false` | |
| `clock.date` | bool | `true` | |

Widget names: `start`, `search`, `apps`, `now-playing`, `tray`, `volume`, `system`, `clock`, `show-desktop`.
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

## Command line (`monet.exe`)

| Switch | Effect on the running Monet |
|---|---|
| none | Opens Start (starts Monet if not running) |
| `--start` | Opens or closes Start |
| `--settings` | Opens settings |
| `--volume`, `--media`, `--calendar`, `--tray` | Opens or closes that panel. `--tray` needs the Windows taskbar to be replaced |
| `--quit` | Quits |
| `--wait <pid>` | Internal, used by Restart: waits up to 5 s for that process first |

A switch other than `--wait` does nothing when Monet is not running. It does not start it.

`monet-recovery.exe`: `--restore` (default), `--status`, `--watch <pid>`.
