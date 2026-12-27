# Monet Shell

A Material You desktop shell for Windows 11, written in Rust. It draws its own taskbar, Start menu,
search, panels and settings with Direct2D and DirectComposition.

Status: **early development** (0.1.0, unreleased). `tools/package.ps1` makes a setup program, see [docs/packaging.md](docs/packaging.md). It is not signed.

![Settings, dark theme](docs/images/settings-dark.png)
![Settings, light theme](docs/images/settings-light.png)

<img src="docs/images/player-dark.png" width="300" alt="Now playing, dark theme"> <img src="docs/images/player-light.png" width="300" alt="Now playing, light theme">

<img src="docs/images/weather-dark.png" width="300" alt="Weather, dark theme"> <img src="docs/images/prayer-dark.png" width="300" alt="Prayer times, dark theme">

*Screenshot placeholders: add these two files to `docs/images`.*

## What works

- Taskbar with movable widgets: Start, search, apps, Now Playing, volume, CPU and memory, clock,
  show desktop.
- Start menu with pinned and all apps, search (apps, Windows settings, files through Everything,
  calculator), account and power menus.
- Volume, Now Playing and calendar panels.
- Lyrics that follow the song, and an equaliser when Equalizer APO is installed.
- Panels on the keys of Windows: clipboard history (Win + V), emoji and symbols (Win + .), a run box (Win + R).
- Task Manager (`--tasks`, Ctrl + Shift + Esc) and Snip (`--snip`, Win + Shift + S).
- Monet Files, a file manager with tabs and two panes: `monet.exe --files`. File Explorer stays the default.
- Wallpapers that Monet makes or picks by the time of the day or the weather, videos, and a clock that stands behind the subject of the picture.
- Widgets and themed icons on the desktop.
- Settings window, including a layout editor.
- Colour from the wallpaper or a chosen accent, light and dark, themed icons.

See [docs/known-issues.md](docs/known-issues.md) for what does not work.

## Build and run

Requires Windows and Rust 1.97 or later (MSVC toolchain). Details: [docs/building.md](docs/building.md).

```powershell
cargo build --release
$env:MONET_HOME = "$env:TEMP\monet-try"   # throw-away settings
.\target\release\monet.exe
```

Monet hides the Windows taskbar while it runs and brings it back when it ends. To keep both, turn off
Settings > Taskbar > Replace the Windows taskbar. The Windows key opens
the Windows Start menu unless you turn on Settings > Start and search > Open with the Windows key. The power menu in Monet's Start is real.

| Action | How |
|---|---|
| Open Start | `Ctrl+Alt+Space`, or `monet.exe --start` |
| Open settings | `monet.exe --settings` |
| Open Files | Folder button in Start, or `monet.exe --files` |
| Quit | `monet.exe --quit`, or right-click the taskbar > Exit and restore Windows |

## Get the Windows taskbar back

1. Press **Ctrl+Alt+Shift+R**.
2. Or run `monet-recovery.exe`. If you set `MONET_HOME` for Monet, set it for this too.

More: [docs/recovery.md](docs/recovery.md).

## Documentation

[CONTRIBUTING.md](CONTRIBUTING.md), [ROADMAP.md](ROADMAP.md), [HANDOFF.md](HANDOFF.md),
[docs/architecture.md](docs/architecture.md), [docs/configuration.md](docs/configuration.md).

## Licences

Code: `MIT OR Apache-2.0`, as declared in `Cargo.toml`. The licence texts are not in the repository
yet. Bundled fonts: Google Sans Flex (OFL 1.1), Material Symbols (Apache 2.0). Dependencies:
[docs/third-party-licenses.md](docs/third-party-licenses.md).
