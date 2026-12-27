# Architecture

Status: describes the code as it is. Planned work lives in `ROADMAP.md`.

## Processes

| Process | Purpose |
|---|---|
| `monet.exe` | The whole shell: taskbar, Start, search, widgets, settings. One UI thread. |
| `monet.exe --tasks`, `--snip` | Task Manager and Snip, one process each |
| `monet.exe --files` | Monet Files, one process for each window ([ADR 7](adr/0007-files-in-its-own-process.md), [file-manager.md](file-manager.md)) |
| `monet.exe --live-wallpaper` | Moving wallpaper, videos and the clock on the desktop, only while one of them is on ([ADR 8](adr/0008-live-wallpaper-behind-the-icons.md), [ADR 9](adr/0009-videos-as-wallpaper.md), [wallpaper.md](wallpaper.md)) |
| `monet.exe --desktop` | Icons on the desktop, only while they are on ([ADR 10](adr/0010-windows-on-the-desktop.md), [desktop.md](desktop.md)) |
| `monet-recovery.exe` | Independent watchdog and manual restore tool. Holds the emergency hotkey and restores the Windows taskbar and desktop icons if `monet.exe` dies. |

Crates are code boundaries, not process boundaries. There is no IPC between crates.

## Crates

| Crate | Owns | Depends on Windows |
|---|---|---|
| `monet-material` | Colour schemes, type scale, shape and motion tokens, springs | No |
| `monet-ui` | Direct2D/DirectWrite/DirectComposition renderer, windows ("surfaces"), input, components, accessibility | Yes |
| `monet-platform` | Installed apps, icons, open windows, tray icons, wallpaper, file search, folders and file operations, session power actions | Yes |
| `monet-media` | Now Playing (system media sessions) and audio (Core Audio) | Yes |
| `monet-prayer` | Prayer times, Hijri dates, Qibla, mosque timetables | No |
| `monet-weather` | Forecast from Open-Meteo, the only network code; city list | Yes (WinHTTP) |
| `monet-music` | Lyrics from LRCLIB, covers through MusicBrainz and the Cover Art Archive. HTTPS through `monet-weather` | Yes |
| `monet-search` | Matching, ranking, calculator, settings catalogue | No |
| `monet-recovery` | Hide/restore of the Windows taskbar and desktop icons, watchdog | Yes |
| `monet-shell` | The `monet` binary: configuration, views, wiring | Yes |

## Rules every provider follows

1. **Wake and pull.** A provider takes one callback, `Wake = Arc<dyn Fn() + Send + Sync>`. It calls
   it when its state changed. The UI thread then calls `snapshot()`, which is cheap (`Arc` or small
   clone) and never blocks on a system call.
2. **Event driven.** No polling where Windows offers a notification.
3. **Own thread, own apartment.** A provider that needs COM or WinRT runs it on its own MTA thread.
   The UI thread is an STA and never waits for a provider.
4. **Drop stops it.** Dropping the handle unregisters callbacks and joins the thread.
5. **No panics on system failure.** A missing device, session or service yields an empty snapshot.

## UI model

`monet-ui` is immediate mode with retained interaction state. A view function lays out, draws and
handles input in one pass and registers hit regions as it goes. The regions of the last frame resolve
the next input event. The same list feeds the accessibility tree. A frame is produced only when
something is dirty or a spring is moving, so an idle shell renders nothing.

Window procedures only queue events. The main loop drains the queue, updates state, renders dirty
surfaces, then waits: for the compositor (`DwmFlush`) while something moves, for a message otherwise.
