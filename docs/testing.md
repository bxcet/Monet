# Testing

```powershell
cargo test --workspace --locked
cargo test -p monet-search --release -- --ignored --nocapture   # search timing, not run by default
```

`cargo test -p monet-shell wallpaper_colours -- --ignored --nocapture` prints the colour that Monet takes from each picture of a
folder. It does not change the wallpaper.

`MONET_VIDEO=<file> MONET_SHEET=<file.png> cargo test -p monet-platform first_picture_of -- --ignored` writes the first picture of a video.

## Unit tests

| Crate | Covers |
|---|---|
| `monet-material` | Spring behaviour, contrast of every variant, baseline theme, seed from pixels |
| `monet-ui` | Geometry, click, hit order, Tab order, text editing |
| `monet-platform` | App matching, icon processing, image decoding and turning, files that are no video, Everything query and reply parsing, CPU load, folder lists, copy, move, rename and undo in a temporary folder |
| `monet-media` | Volume command coalescing, position extrapolation, session choice, `IPolicyConfig` presence |
| `monet-search` | Ranking tiers, positions, usage, hostile input, calculator, settings catalogue |
| `monet-recovery` | Saved state is not overwritten, safe mode after three crashes |
| `monet-shell` | Config round trip and repair, widget moves, bar centring, date maths, icon tinting, selection and history of Monet Files, wallpaper times, turns, depth, light and painting, places of widgets and icons |

Tests in `monet-platform` and `monet-media` call Windows (WIC, COM audio).

## Manual checks

These touch the real machine. Read them before running.

| Command | Does |
|---|---|
| `cargo run -p monet-platform --example apps_dump` | Lists apps, pins, icons, windows; acts only on windows it creates (`-- --uwp` opens Calculator) |
| `cargo run -p monet-platform --example files_dump` | Live Everything search and system queries |
| `cargo run -p monet-platform --example notifications_dump -- 10` | Counts notifications and shows changes, without their text. With a title behind the seconds it **removes** those with this title |
| `cargo run -p monet-platform --example wallpaper_test` | Prints the wallpaper of Windows. `-- --write <picture>` **shows that picture** for five seconds, then a colour, and puts back what was there |
| `cargo run -p monet-platform --example folders_test -- take <monet.exe>`, `-- give-back` | Makes folders and `Win + E` open Monet Files, and undoes it. Writes to the registry of the user |
| `cargo run -p monet-platform --example clipboard_test` | Tests the clipboard history with real copies on a window station of its own. Does not touch your clipboard |
| `cargo run -p monet-platform --example network_dump`, `bluetooth_dump` | Print network and Bluetooth state. Read only |
| `cargo run -p monet-recovery --example icons_test` | Prints whether Explorer shows icons on the desktop. `-- --show` and `-- --hide` **change that** |
| `cargo run -p monet-recovery --example crash_test` | **Hides the real taskbar**, then aborts. Copy `monet-recovery.exe` beside the example first |
| `tools/dev.ps1`, `tools/shot.ps1` | Run and screenshot Monet |
| `tools/footprint.ps1 -Exe <path>` | Idle footprint |

## Not tested

- No automated UI, rendering or end-to-end tests.
- Drawing, window management, taskbar hiding, keyboard hook, power actions.
- Monet Files with network shares, removable drives, very long paths, and dragging to and from
  Explorer or a browser.
- Wallpaper on several displays or with other scaling, a slideshow or Spotlight of Windows as the old wallpaper, battery saver, lock screen,
  and Explorer restarting under the clock.
- Widgets and icons on a real second display (`MONET_DISPLAYS` only pretends one), widgets with other scaling, dragging icons to and from Explorer.
- Videos on several displays, in HDR, in AV1, and on a slow or network drive. What happens while the displays are off.
- Wi-Fi, Bluetooth switching and connecting, microphone mute and default input.
- Screen reader behaviour.
- Other Windows versions, scaling other than 100 %, more than one display.
- Device loss, Explorer restart, long-running stability.

## Dependency audit

`cargo audit` (RustSec database, 2026-12-26): no known vulnerabilities in 68 dependencies. The tool is not part of the
repository; install it with `cargo install cargo-audit`.
