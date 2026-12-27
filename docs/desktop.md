# Desktop: widgets and icons

**Settings > Desktop**. Both are off until you add a widget or switch the icons on.

## Where they are

| Part | Process | Windows | Code |
|---|---|---|---|
| Widgets | The shell, because they show its data | One for each, only as large as itself, class `MonetCard` | `cards.rs`, `app/widgets.rs`, settings page `desk.rs` in `crates/monet-shell/src` |
| Icons | `monet --desktop <pid>`, for the reasons of [ADR 7](adr/0007-files-in-its-own-process.md) | One over the main display without its taskbars, class `MonetIcons` | `files/desk.rs`, `files/mod.rs` |
| Order among the windows | Both | | `crates/monet-platform/src/ground.rs`, `Kind::Ground` in `crates/monet-ui/src/window.rs` |
| Icons of Explorer | The shell and the watchdog | | `crates/monet-recovery/src/icons.rs` |

How they stay on the desktop: [ADR 10](adr/0010-windows-on-the-desktop.md).

## Widgets

Eleven kinds: clock, clock with hands, date, calendar, weather, Now Playing, processor and memory, timers, tasks, prayer times, usage of
Claude and Codex. There can be several of a kind.

- The grid has cells of 84 dp with 12 dp between them. A widget that is let go moves to the nearest free cells.
- **Arrange**: right-click a widget, or the switch in the settings. Dragging moves, the lower right corner changes the size, Esc or a click
  beside them ends it. Outside of that, a widget is used and not moved.
- They use the services of the taskbar widgets. A service runs while one of both needs it (`Config::uses`).
- A widget under other windows is not drawn. When it has something new, it looks every 2 seconds whether it can be seen, and at every change in
  the order of the windows.
- A widget of a display that is not connected waits for it.
- Tasks are kept in `config.toml`. Those of a widget that is removed go to the next one for tasks.

A new kind: a variant of `CardKind` in `config.rs`, then `KINDS`, `describe`, `sizes` and `draw` in `cards.rs`. The view gets a rectangle and leaves
out what does not fit. The gallery shows the same view, smaller.

## Icons

The folder of the user and the one that all users share are shown as one. A name that is in both is shown once, for the file of the user, so
that a name always means one file.

- **Places** are kept in `desktop.toml` by name, in columns and rows. At first they are those that Explorer has. New files get the first free
  cell, or the one where they were dropped or where the menu was opened. Cells under widgets stay free. Sorted by name, kind or date, the places are
  not used but kept.
- What can be done with files is the code of [Monet Files](file-manager.md): copying, moving, deleting to the Recycle Bin, renaming, undo,
  dragging, the menu of Windows. Folders open in Monet Files. "Open in File Explorer" is in the menu.
- The Recycle Bin is drawn by Monet. Files that are dropped on it are deleted to it. "Empty" asks first, by the dialog of Windows.
- Icons of Explorer are hidden while those of Monet are there. [recovery.md](recovery.md) says how they come back.

`MONET_DESKTOP=<folder>` shows another folder instead. Use it for every test: the real one holds the files of the user.
