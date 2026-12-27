# 10. Windows on the desktop

Date: 2026-12-27. Status: accepted.

## Problem

Widgets and icons have to lie on the desktop, under all other windows, take clicks and typing, and stay when the user chooses "Show desktop".

## Alternatives

- **Child windows of Explorer's desktop**, as the moving wallpaper has them (ADR 8): always there, but Windows couples the input of a child
  window with that of its parent. A widget of a busy shell, or a menu of another program in the icons, could freeze the desktop.
- **Windows that Explorer's desktop owns**: always above it, but coupled in the same way.
- **Normal windows at the bottom** (chosen): documented, and coupled with nobody. "Show desktop" puts the desktop above them.

## Decision

`Kind::Ground` is a tool window at the bottom of the order. Its window procedure refuses to be put above others when it is clicked. While the
desktop itself is above it, which happens only through "Show desktop", it goes above everything except windows that are
always on top, and back to the bottom when another window is in front again. `monet_platform::ground::Watch` tells when the order of the windows changed (`EVENT_OBJECT_REORDER`,
`EVENT_SYSTEM_FOREGROUND`), so nothing is polled for that.

- Widgets have a window each, so that a click beside them still reaches the desktop of Explorer.
- Icons need one window for all, for drawing a frame around them and for the menu of the desktop. It covers the display without its taskbars, or
  Windows would take it for a program with the whole screen.
- Icons and widgets belong to two processes. Each puts its own windows in order, and `ground::put_behind` keeps the icons under the
  widgets, whichever is first.
- For the wallpaper these windows count as desktop: it goes on moving under them (`ground::is_ground`).

## Icons of Explorer

They are hidden through `IFolderView2::SetCurrentFolderFlags`, which is documented and is what "Show desktop icons" in Explorer's menu does.
Explorer remembers it, so Monet notes in a file when it has hidden them, and only then. Somebody who had hidden them before has no such file, and
gets none shown afterwards. The shell brings them back when it ends or when the icons are switched off. If it does not get to that, the watchdog
does.

These calls need an answer of Explorer, which can hang. So they run on a thread of their own, the shell waits at most three seconds for them when
it ends, and the taskbar is always restored first. A thread of its own is needed at the end of the session too: COM refuses calls to
other processes from a thread that is handling a message which another process sent.

## Trade-offs

- For a moment after "Show desktop" ends, widgets can lie above the window that comes to the front.
- Two processes draw on the desktop when both are used, or three with a moving wallpaper.
