# Instructions for AI agents

Read `HANDOFF.md` first, then `docs/architecture.md`.

## Commands

The same checks as `.github/workflows/ci.yml`:

```powershell
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --workspace --release --locked
```

`cargo build --profile fast` gives a quick optimised build.

## Crates

| Crate | Owns |
|---|---|
| `crates/monet-material` | Colour schemes, type, shape and motion tokens, springs. No Windows. |
| `crates/monet-ui` | Renderer, windows, input, components, accessibility |
| `crates/monet-platform` | Apps, icons, open windows, wallpaper, file search, folders, file operations, session, CPU/memory |
| `crates/monet-media` | Now Playing and audio |
| `crates/monet-music` | Lyrics from LRCLIB, covers through MusicBrainz and the Cover Art Archive. No interface |
| `crates/monet-search` | Matching, ranking, calculator, settings catalogue. No Windows. |
| `crates/monet-recovery` | Hide/restore of the Windows taskbar and of Explorer's desktop icons, watchdog |
| `crates/monet-shell` | The `monet` binary: config, views, wiring |

## Rules

- **Safety of the machine.** Never kill or restart Explorer. Never write to the registry, except for the entries in
  `monet-platform/src/folders.rs` that replace File Explorer after the user switched them on, there or in the setup program. The only Windows settings changed are
  taskbar auto-hide and whether Explorer shows its desktop icons, through `monet-recovery`, and the wallpaper, through
  `monet-platform/src/desktop.rs`, each after the user turned it on. Hiding the Windows taskbar is on by default, but not in safe mode.
- **Wake and pull.** A provider takes a `Wake` callback, and the UI thread then reads a snapshot.
  It never blocks on the provider.
- **Window procedures only queue events.** State changes and drawing happen in the main loop, so a
  Win32 call made while handling an event can re-enter a window procedure safely.
- **No polling** where Windows has a notification. The periodic samples today are CPU and memory, every 2 s, only while that
  widget is on the taskbar, processes, every 0.5 to 3 s, only while the window of Task Manager can be seen, whether the desktop can be seen, every second, only while a wallpaper moves, and where the mouse is, ten times in a second, only
  while a picture follows it and the desktop can be seen. A widget on the desktop that has something new but lies under other windows looks
  every 2 s. Otherwise set a wake time (`Ui::wake_after`).
- **Colours come from `Scheme`.** No literal colours outside `monet-material`. Existing exception:
  `settings.rs` uses literals for the accent swatches and their white check mark.
- **Springs come from `monet_material::motion`.** Existing exceptions use `SpringSpec::new` with
  damping 1.0 (scroll, slider, panel close, theme fade, month slide, wallpaper that follows the mouse). Do not add more without need.
- **Unsafe.** Workspace lints allow `unsafe_op_in_unsafe_fn` and `undocumented_unsafe_blocks`, so
  existing code is not uniform. Write a `// SAFETY:` comment on new blocks.
- **Files of the user are only referred to.** Drop targets answer with a link or a copy, never a move. The one exception is
  Monet Files with the icons on the desktop, and there only `monet-platform/src/fileops.rs` changes files, through `IFileOperation`, and their marks (read-only, hidden, indexed, blocked) after "Apply" in the window for properties. Test it on
  files made for it, and the desktop always with `MONET_DESKTOP=<folder>`: the real one holds the files of the user.
- **Clipboard contents stay in memory.** No file, no log, no error message may contain them.
- **The equaliser** writes only `Monet.txt` and its own block in `config.txt` of Equalizer APO, after the user switched it on (`monet-platform/src/equaliser.rs`).
  Test it with `MONET_EQUALISER=<folder>`, never with the real one.
- **Network code only in `monet-weather/src/http.rs`**, which `monet-weather` and `monet-music` use, off until the user allows it. Keys of accounts only in the Credential Manager. Anything new needs the same consent switch and an
  entry in `docs/privacy.md` first.

## Lessons recorded in code comments

- Springs (`monet-material/src/spring.rs`): store the offset from the target separately. With `f32`,
  the difference of two large values is too coarse to ever reach zero, so the spring never settles
  and the shell never goes idle.
- Pacing (`monet-ui/src/window.rs`): use `DwmFlush`. `DCompositionWaitForCompositorClock` returns at
  once with `STATUS_GRAPHICS_PRESENT_OCCLUDED` in some sessions and the loop then runs unpaced.
- App bar (`monet-shell/src/appbar.rs`): set a position only when it changed, or the notification it
  causes loops forever.
- Panels are not always closed, they can also be dropped (`rebuild_at`, `Shell::frame`). Whatever must stop with a panel is
  checked on every frame, as `listening` is.

## Tools

`tools/dev.ps1` builds (`fast` profile) and restarts Monet with `MONET_HOME` set to
`%TEMP%\monet-dev`. Parameters: `-DataDir`, `-Target`, `-BuildProfile`, `-NoBuild`. It quits a
running Monet first.

`tools/shot.ps1` screenshots Monet's own windows and posts input to them without moving the mouse.

```powershell
.\tools\shot.ps1 -Class MonetTaskbar -Out bar.png
.\tools\shot.ps1 -Class MonetPanel -Type "calc" -Out panel.png
```

Classes: `MonetDesktop` (a child of `Progman`, so `FindWindowEx` finds it), `MonetFiles`, `MonetCard`, `MonetIcons`, `MonetTaskbar`, `MonetPanel`, `MonetSettings`, `MonetEdge`, `MonetTasks`, `MonetSnip`, `MonetTooltip`, `MonetMain`. Parameters:
`-Click x,y` (client pixels), `-Right`, `-Wheel n` (needs `-Click`), `-DragTo x,y`, `-Type`, `-Keys`
(virtual key codes), `-Wait ms`. Clicks act for real: avoid the power and app-launch items.

`tools/taskbar-state.ps1` prints the Windows taskbar state. `tools/footprint.ps1` measures idle
footprint. `tools/fonts.py` rebuilds the subset fonts, `tools/window_icons.py` the window icons.

## Documentation

Document only what the code does. Planned work goes in `ROADMAP.md`.
