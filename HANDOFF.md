# Handoff

Read this first. `CLAUDE.md` has the working rules, `docs/architecture.md` the structure, `STATUS.md` the state of
each feature, `docs/brief.md` the owner's full requirements.

## Objective

A native Rust desktop shell for Windows 11 that looks and feels as if Google had designed it with Material You,
with very low resource use. It runs beside Explorer and never puts the Windows installation at risk.

## Where the project is

- Phase: phases 0 to 3 of `ROADMAP.md` are done, except confirming brightness on a real monitor. Phase 4 is done, except running Wi-Fi and Bluetooth switching on real hardware. Phase 5 has its first part: the file manager works, `ROADMAP.md` lists what is missing.
- Revision: `main` holds everything up to the panels on the keys of Windows, the window for properties and the equaliser.
- Last finished: Monet Music was removed on request of the owner; lyrics and larger covers are in the Now Playing panel (`lyrics.rs`). Taskbar that hides (`app/hiding.rs`), Start options and real uninstallers (`uninstall.rs`), clipboard on Win + V (`clip.rs`), emoji (`emoji.rs`), run box (`run_box.rs`), properties and drive menu in Files (`files/properties.rs`), settings for Files, equaliser (`equaliser.rs`).

## Build, run, test

```powershell
cargo build --release -p monet-shell -p monet-recovery   # monet.exe and monet-recovery.exe must sit together
.\tools\dev.ps1                                          # quick build, restart, throw-away settings
cargo test --workspace
cargo clippy --workspace --all-targets
```

`monet --start`, `--settings`, `--volume`, `--media`, `--calendar`, `--tray`, `--quick`, `--timer`, `--clipboard`, `--emoji`, `--run`, `--shelf`, `--usage` and `--quit` control a running shell. `monet --files [folder]`, `--tasks` and `--snip` run as processes of their own. The default
mode changes nothing in Windows except the reserved strip at the bottom of the screen.

See your work without a camera: `tools\shot.ps1` saves a picture of one Monet window and can click and type in it
without moving the mouse. `tools\uia.ps1` prints what a screen reader sees. `tools\footprint.ps1` and `tools\soak.ps1`
measure. `MONET_TRACE=1` writes start time, panel latency and frame times to `recovery.log` on exit.
`crates/monet-media/examples/fake_session.rs` provides a silent track with artwork.
The ignored test `app::tests::pictures` draws panels and settings pages into PNG files without a window: `MONET_SHOTS=<folder> MONET_HOME=<folder> cargo test -p monet-shell pictures -- --ignored`.

## Bring Windows back

`Ctrl+Alt+Shift+R`, or run `monet-recovery.exe`. Details in `docs/recovery.md`.

## Where things are

| Task | File |
|---|---|
| Wiring, windows, actions | `crates/monet-shell/src/app.rs` |
| Taskbar and its widgets | `crates/monet-shell/src/bar.rs` |
| Start and search results | `crates/monet-shell/src/start.rs` |
| Menu, volume, calendar, player | `crates/monet-shell/src/panels.rs` |
| Settings and layout editor | `crates/monet-shell/src/settings.rs` |
| Configuration file | `crates/monet-shell/src/config.rs` |
| Components | `crates/monet-ui/src/components.rs` |
| Drawing, input, scrolling, text fields | `crates/monet-ui/src/ui.rs` |
| Window procedure, loop, pacing | `crates/monet-ui/src/window.rs` |
| Quick Settings, its widget, pages and tile editor | `crates/monet-shell/src/quick.rs` |
| Window previews | `crates/monet-shell/src/preview.rs` |
| Notifications | `notify.rs` in `crates/monet-shell/src/`, `notifications.rs` in `crates/monet-platform/src/` |
| File manager | `crates/monet-shell/src/files/`, see `docs/file-manager.md` |
| Wallpaper, clock on the desktop | `crates/monet-shell/src/wallpaper/`, see `docs/wallpaper.md` |
| Widgets and icons on the desktop | `cards.rs`, `app/widgets.rs`, `desk.rs`, `files/desk.rs` in `crates/monet-shell/src/`, see `docs/desktop.md` |
| App switcher, keyboard hook | `switcher.rs`, `keys.rs` in `crates/monet-shell/src/` |
| Programs with a window of their own | `apart.rs` (frame, menus), `programs.rs` (names, icons), `tasks.rs`, `snip.rs` in `crates/monet-shell/src/` |
| Lyrics and covers | `lyrics.rs` in `crates/monet-shell/src/`, `crates/monet-music/src/` |
| Emoji panel, run box | `emoji.rs`, `run_box.rs` in `crates/monet-shell/src/`; `run.rs` in `crates/monet-platform/src/`; data from `tools/emoji.py` |
| Taskbar that hides | `crates/monet-shell/src/app/hiding.rs` |
| Uninstallers | `crates/monet-platform/src/uninstall.rs` |
| Equaliser | `equaliser.rs` in `crates/monet-shell/src/` and `crates/monet-platform/src/`, see `docs/media-integrations.md` |
| Processes, services, screen capture | `processes.rs`, `services.rs`, `screen.rs` in `crates/monet-platform/src/` |
| Usage of Claude and Codex | `usage.rs` in `crates/monet-shell/src/` and `crates/monet-platform/src/` |
| Clipboard history, file shelf | `clip.rs`, `shelf.rs` in `crates/monet-shell/src/`; `clipboard.rs`, `transfer.rs` in `crates/monet-platform/src/` |
| Timers and stopwatch, text widget | `crates/monet-shell/src/timers.rs`, `custom.rs` |
| Weather, prayer times, brightness | `weather.rs`, `prayer.rs`, `display.rs`, `places.rs` in `crates/monet-shell/src/` |
| Colours, springs, type | `crates/monet-material/src/` |

## Lessons that cost time

- `DCompositionWaitForCompositorClock` returned at once with an error on the test machine and frames ran at 1400 Hz.
  Pacing uses `DwmFlush`.
- A spring that stores only `value` never settles at large coordinates, because `f32` is too coarse there. It keeps
  the offset to the target separately.
- `ABM_SETPOS` notifies the sender too. The reservation is sent only when it differs.
- A growing panel clips regions that are about to appear, so focus must not be dropped while something animates.
- `accesskit_windows` uses `windows` 0.62, so the workspace does as well.
- `SHAppBarMessage` from Monet itself needs `TrayHost::step_aside`, or the returned position is empty.
- A window of a background program cannot be moved in front of a taskbar with an open flyout. A new window can.
- Window messages can come from any program. Never read a pointer or an index from one without checking.

- Listing Wi-Fi networks makes Windows ask for location access. `NetworkService::scan` is called only from the Internet page.
- A layout that changes can put a button under a resting pointer, and the second half of a double click presses it. Call
  `Ui::ignore_presses` when a page or a row opens. Deleting something asks twice.

- Never test with the clipboard of the desktop. A window station of its own has its own clipboard, see
  `crates/monet-platform/examples/clipboard_test.rs`. Windows hands out the same station again within a session.
- Something with its own message loop, such as `SHDoDragDrop`, goes through `monet_ui::run_modal`. Called from an event
  it would run while the app is borrowed, and nothing would draw.
- `tools\shot.ps1` includes DWM thumbnails. A picture of the previews or the switcher shows the open windows of the user, so
  do not take or share one without need.
- Previews need real mouse movement: Windows ends a hover that was only posted.
- Reading the notification list costs Windows about a second of processor time and writes to its database, so watching that
  folder leads to a loop. The event log is the signal.
- Test with notifications of your own. The panel shows and removes those of the user too, for good and in Windows.
- An action that cannot be undone works on what was shown, by id, and not on "everything": more may have arrived since.
- A keyboard hook must not take the release of a key whose press it let through. The key would stay down.

- What a program started from the Claude app writes to `HKCU` or as a new folder in `%APPDATA%` lands in a private copy of that
  app. The rest of Windows does not see it. Check such changes from a process that was started elsewhere.
- Setting a wallpaper through `IDesktopWallpaper` sends no `WM_SETTINGCHANGE`. The registry is the only signal.
- A window under the desktop icons shows only after Explorer was asked to draw icons and wallpaper apart. `PrintWindow` of `Progman`
  shows neither it nor that problem. Look at the screen with "Show desktop", or at the window alone.
- State of the user that a feature replaces needs a copy, and not only a path or a name, and a record of what the feature itself has set.
  Without the second, a choice that the user makes later cannot be told from the own one.
- Test wallpapers with `wallpaper_test`, and put back what was there. `crates/monet-platform/examples/wallpaper_test.rs -- --plain 000000` sets
  a colour.
- Media Foundation: muting is not silence. The engine keeps an active audio stream, and with it the computer awake. Look at the state of
  the audio session, not only at what can be heard. What the engine allocates for its own swap chain is never given back.
- Work on another thread whose result is thrown away when it is asked for again must not be asked for again by a timer that is shorter than
  the work.
- Explorer keeps "Show desktop icons" by itself. Ask what it was before changing it: whoever had them hidden must not get them shown "back".
- "Show desktop" lifts the desktop above windows at the bottom. No message says so, but the order of the windows does.
- Tests on the desktop go to `MONET_DESKTOP=<folder>`. Posted mouse messages compete with the real mouse as soon as a window moves or captures it.
- In a file manager the dangerous faults are about *which* file, not about how it is copied. A review found a rename in the wrong
  pane and a selection that changed under an open menu. Think of two panes, an open menu and work that ends late.
- Test the setup program with `MONET_SETUP=<folder>` and `MONET_HOME=<folder>`, never in the real Start menu.
- Test Files in a folder made for it. A click that misses the menu and an Enter open a file in a real program.

## Performance

`docs/performance.md`. Rendering alternatives: `docs/benchmarks.md`. Decisions: `docs/adr/`.

## Known problems

`docs/known-issues.md`. No blockers.

## Next tasks, in this order

1. **Try the newest parts by hand.** None of this has run on the real desktop: the taskbar that hides, the real keys Win + V, Win + . and Win + R, putting text and emoji into another
   program, starting something from the run box, ejecting a drive. Uninstalling only with a program that nobody needs.
2. **Equaliser with Equalizer APO installed.** Check that `Monet.txt` is read, that the change is heard at once, and that a normal user may write into its folder.
3. **Confirm brightness on a monitor**: `cargo run -p monet-platform --example brightness_dump -- --write`. It restores the
   original value. Then `docs/known-issues.md` and `STATUS.md` need an update.
4. **Second display and 125 to 200 % scale.** Written, never run. Check `build_bars`, `open_panel` and tooltips.
5. **Explorer restart, sleep, lock, remote desktop.** Go through the list in `docs/testing.md`. The restart matters
   most: the tray host has to leave before the new Explorer looks for a taskbar.
6. **Wi-Fi and Bluetooth on real hardware**: join a network with a right and a wrong password, switch the radios, connect and
   remove a device. None of it has ever run. `docs/known-issues.md` has the list.
7. **Usage widget with a running Claude Code**: set `monet --claude-status` as its status line and compare with `/usage`.
8. **Banners with Do Not Disturb really on.** It was only simulated.
9. **A double click on a folder in a window of the real File Explorer** while Monet Files replaces it. `Win + E`, a drive, the Recycle Bin and This PC were tried with
   `folders_test`, which writes to the registry of the user. Always end with `give-back`.
10. **Icons and widgets on real second displays.** `MONET_DISPLAYS` only pretends them.
11. **Monet Files on other drives**: network share, USB stick.

Steps for a new widget: `docs/widget-development.md`. A service that only one widget uses belongs in `apply_services`, so
that it stops with it.
