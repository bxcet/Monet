# Desktop: widgets and icons

**Settings > Desktop**. Both are off until you add a widget or switch the icons on.

## Where they are

| Part | Process | Windows | Code |
|---|---|---|---|
| Widgets | The shell, because they show its data | One for each, only as large as itself, class `MonetCard` | `cards.rs`, `app/widgets.rs`, settings page `desk.rs` in `crates/monet-shell/src` |
| Icons | `monet --desktop <pid>`, for the reasons of [ADR 7](adr/0007-files-in-its-own-process.md) | One over all displays that show icons, without their taskbars, class `MonetIcons` | `files/desk.rs`, `files/mod.rs` |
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
- They can stand behind the front of the wallpaper ([wallpaper.md](wallpaper.md)). Each gets its piece of the front drawn over it once it is at its place.
- Tasks are kept in `config.toml`, saved a second after the last key and when Monet ends. Those of a widget that is removed go to the next one for tasks.

A new kind: a variant of `CardKind` in `config.rs`, then `KINDS`, `describe`, `sizes` and `draw` in `cards.rs`. The view gets a rectangle and leaves
out what does not fit. The gallery shows the same view, smaller.

## Icons

The folder of the user and the one that all users share are shown as one. A name that is in both is shown once, for the file of the user, so
that a name always means one file. If that file goes, the other one shows up and is not selected. Windows can show its menu and "Properties"
only for files of one folder, so they are left out when the selection has files of both.

- **Places** are kept in `desktop.toml` by name, in columns and rows. At first they are those that Explorer has. New files get the first free
  cell, or the one where they were dropped or where the menu was opened. Cells under widgets stay free. Sorted by name, kind or date, the places are
  not used but kept.
- An icon whose place does not fit, because the display is smaller or a widget lies there, is shown in a free cell. Its place is changed only when
  the user moves it, so it goes back as soon as there is room.
- When there are more icons than cells, the last cell says how many are missing and opens the folder. Those cannot be selected.
- Explorer is asked for its places up to six times. Without an answer nothing is saved until the user moves an icon, and Monet asks again at the next
  start. A damaged `desktop.toml` is copied to `desktop.broken.toml`.
- Tab moves the selection along with the ring, so that keys such as Delete are about the icon with the ring.
- What can be done with files is the code of [Monet Files](file-manager.md): copying, moving, deleting to the Recycle Bin, renaming, undo,
  dragging, the menu of Windows. Folders open in Monet Files. "Open in File Explorer" is in the menu.
- **Groups** put several icons on one place. They are kept in `desktop.toml` by the names of the files, which stay where they are in the folder. Select some
  icons and choose **Group**, or drop icons on a group. A click opens it, and its name can be typed there. A file that is dragged out leaves it.
- This PC, the folder of the user and the network can be shown, each with a switch. They open Monet Files, the network Explorer.
- The icons are on the main display, on another one, or on all: with several displays the settings offer the choice. On all, each display has its own grid in its own
  scaling, `desktop.toml` notes the display of an icon, and icons of a display that is not connected are shown on another until it is back. Menus and dialogs
  open on the display where they were asked for, but keep the size of the main one.
- The Recycle Bin is drawn by Monet. Files that are dropped on it are deleted to it. "Empty" asks first, by the dialog of Windows.
- Icons of Explorer are hidden while those of Monet are there and the watchdog runs. Without the watchdog there are no icons of Monet. [recovery.md](recovery.md) says how they come back.

`MONET_DESKTOP=<folder>` shows another folder instead, and `<folder>;<folder>` two, as the real one is made of two. Use it for every test: the real one holds the files of the user.
`MONET_DISPLAYS=<left>,<top>,<right>,<bottom>,<scale>;…` stands for several displays on a computer with one, for widgets and icons. The first is the main one, the others are called `test 2`, `test 3` and so on.
