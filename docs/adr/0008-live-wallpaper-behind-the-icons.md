# 8. Movement and the clock behind the desktop icons

Date: 2026-12-27. Status: accepted.

## Problem

A clock that stands behind the subject of the wallpaper, and wallpapers that move, have to be drawn between the wallpaper and the
desktop icons. Windows has no public interface for that place.

## Alternatives

- **New wallpaper every minute** through `IDesktopWallpaper`: documented, but it writes a file of several megabytes each
  minute, wakes Explorer, and cannot move.
- **A normal window under all others**: documented, but it hides the icons, and "Show desktop" hides the window.
- **A window in the desktop window of Explorer, under the icons** (chosen): what all programs with moving wallpapers do.

## Decision

`monet --live-wallpaper` makes one window for each display, moves it into Explorer's desktop window with `SetParent` and puts it
below the layer with the icons. Until somebody asks, Explorer draws icons and wallpaper as one layer. The message `0x052C` makes it
draw them apart. It is not documented. It has no pointers, is sent only when the layers are not apart yet, and is given up after a second.

- Only the layout since Windows 11 24H2 is supported. When the windows look different, nothing is done and the still wallpaper stays.
- It is a process of its own. Windows couples the input of a window with that of its parent, so a slow shell could slow down the desktop.
  This process does nothing that waits: pictures and videos are opened on other threads.
- It is off until the user turns on movement, a video or the clock. Without it no such process exists.
- It ends with the shell, and with Explorer, whose end takes the windows away. The still picture lies under it all the time.

## Trade-offs

- A future Windows may change the layout. Then this part stops working, and nothing else.
- Between the icons and the wallpaper there is no input, so the clock cannot be clicked.
- Explorer keeps the layers apart until it restarts. That cannot be seen.
