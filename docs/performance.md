# Performance

Measured 2026-12-26: release build, Windows 11 build 26200, Ryzen 9 7900, RTX 3080, one 2560x1440 display at 144 Hz.
Taskbar with all default widgets, 315 installed apps, no music. Memory in MiB.

| | Target | After start | After use * |
|---|---|---|---|
| Private working set, `monet.exe` | 20 to 50, under 80 with widgets | 18.4 | 24.7 |
| Private working set, `monet-recovery.exe` | | 1.3 | 1.2 |
| Working set | | 75.4 | 90.8 |
| Private commit | | 62.9 | 71.8 |
| GPU memory, dedicated / shared | | 13.0 / 2.1 | 28.3 / 2.4 |
| Threads / handles | | 49 / 700 | 46 / 788 |
| CPU | below 0.1 % of the machine | 3.9 million cycles/s | |

\* Start opened five times and scrolled, then volume, calendar and settings opened and closed, then a pause.

One core has about 3700 million cycles/s, so this is 0.1 % of one core and about 0.004 % of the machine. The value is from
the build with tray hosting on; memory was then 18.6 MiB. Most of it is the CPU and memory widget, which samples every two
seconds.

| Latency | Target | Measured |
|---|---|---|
| Process start to first taskbar frame | under 500 ms | 196 to 241 ms |
| Request to first Start frame, first time | under 50 ms | 13 to 14 ms |
| Request to first Start frame, later | under 50 ms | 4 to 5 ms |
| App search over 2000 synthetic items, p95 | under 10 ms | 0.56 ms |
| File search through Everything | under 50 ms | 16 to 36 ms (unoptimised build) |

| CPU time per frame | p50 | p95 | p99 | Worst |
|---|---|---|---|---|
| Panels (693 frames) | 0.97 ms | 1.63 | 2.01 | 3.76 |
| Taskbar (1257 frames) | 0.66 ms | 0.99 | 1.27 | 14.18 (first frame) |

A frame at 144 Hz has 6.9 ms, at 240 Hz 4.2 ms.

Growth: 60 rounds of opening Start, volume, calendar and player moved the private working set from 20.4 to 20.9 MiB.
GDI objects stayed at 44 and handles fell.

With weather, prayer times and brightness added to the taskbar (three more services): 20.0 MiB private working set, 54 threads,
3.9 million cycles/s, no open connection between fetches. The executable is 3.4 MB, of which 0.4 MB is the city list.

With Quick Settings (network and Bluetooth services): 22.2 MiB private working set, 57 threads, 3.8 million cycles/s in the last of
two runs (22.4 MiB and 4.3 in the first). The executable is 3.6 MB. 24 rounds
of opening every panel moved the working set from 25.0 to 25.7 MiB, with no growth in the second half.

An open window preview over two unchanging windows: 31 ms of processor time in 12 s, against 16 ms without one.

A running timer and a text widget with `{cpu}` redraw the taskbar about every second: 22 million cycles/s, 21.8 MiB. Both cost
nothing while no timer runs and the text has no such value.

With clipboard history, file shelf, usage and timer added, which makes every widget with a service but weather, prayer times and
brightness: 23.0 MiB, 59 threads, 4.8 million cycles/s, 3.9 MB executable. 16 rounds of opening every panel ended at the
25.5 MiB they began with.

With notifications and Alt + Tab on as well: 24.1 MiB, 58 threads, 3.0 million cycles/s, 4.0 MB executable. A banner of Monet shows
about 2.2 s after a notification was sent, most of which Windows takes to give the list.

Disk usage of a system drive with 404 GB in Monet Files: at most 80 s, 36 s of processor time, 28.7 MiB with the picture, 18.1 MiB after closing it (`fast` build).

Search in Monet Files (`C:\Windows`, `fast` build): 27.8 MiB with 10,000 hits, 19.4 MiB after it was closed.

Monet Files (one tab with the 5192 entries of `System32`): 17.1 MiB private working set, 41 threads, at most 16 ms of processor time
in 5 s while idle. After scrolling through them in the picture view: 21.3 MiB (`fast` build). The executable is 4.5 MB.

Large clock over a picture: 14.7 MiB private working set for its process, 40 threads, no measurable processor time; the shell grows from
21.9 to 22.3 MiB. A generated wallpaper that moves with the clock on it took 13.5 MiB and 0.4 % of one core while the desktop could be seen
(`fast` build), and nothing measurable while windows covered it. Finding the front of a picture takes about 70 ms, once. The executable is 4.9 MB.

Wallpapers that move, measured at 2560x1440 and 144 Hz with an RTX 3080 (`fast` build). Private working set of the process on the desktop, and its
processor time as a part of one core:

| Wallpaper | Seen | Covered |
|---|---|---|
| Video 2560x1440, 30 pictures a second, H.264, with a clock | 102 to 112 MiB, 6 to 9 % | 0 %, and 13 MiB after half a minute |
| Video 3840x2160, 60 pictures a second, HEVC, no clock | 126 MiB, 19 % | Not measured |
| Rain that falls, with a clock | 14 MiB, 0.4 % | Not measured |
| Picture that follows the mouse | 13 MiB, 0 % while the mouse rests, 1 % while it moves. 11 % while it moves with a clock that has depth | 0 % |

Desktop: the shell takes 21.9 MiB with nothing there and 23.7 MiB with five widgets (clock, date, player, processor graph, calendar), 58 threads
each, and at most 0.2 % of one core. 18 widgets with their services, among them weather, prayer times and usage: 27 MiB, 62 threads (`fast` build).
The process with the icons takes 15.8 MiB, 44 threads and no measurable processor time. 14 rounds of "Show desktop" and opening a menu changed
neither. The executable is 5.4 MB.

Reading the first picture of a video adds about 4 MiB to the shell until it is started again. The executable is 5.1 MB.

## How to measure

- `tools\footprint.ps1 -Exe <monet.exe>`: memory, GPU, threads, CPU
- `tools\soak.ps1 -Exe <monet.exe>`: growth
- `MONET_TRACE=1`: start time, panel latency and frame times, written to `recovery.log` on exit
- `cargo test --release -p monet-search -- --ignored`: search benchmark

## What keeps it small

- A frame is drawn only when something changed or moves. The clock wakes the bar once a minute.
- Panels and their surfaces are created on opening and destroyed on closing. Three seconds later the graphics caches are
  emptied (`Gfx::trim`).
- Fonts are read from the executable image, not copied. Text layouts, icons and springs have fixed limits.
- Providers wake the interface only for changes that show.

Working-set numbers are not manipulated: Monet never calls `EmptyWorkingSet` or similar.

## Known costs

- Most threads and half the commit belong to the NVIDIA driver. With `MONET_SOFTWARE=1` Monet uses 11.9 MiB, 18.9 MiB
  commit and 21 threads, and more CPU while animating.
- Every bar frame redraws the whole bar, not only the part that changed. At under 1 ms this has not mattered yet.
- App icons load in 10 to 15 ms each, so the first opening of Start fills in over about half a second.

## Not measured

Frames as shown on screen (only the CPU part), input latency, wake-ups per second, power, battery devices, long runs
over hours or days.

## Long run

On 2026-12-27, 45 minutes with the `fast` build and two widgets, most of it with a folder of pictures and videos that changed every minute, while the computer was
in use. All panels were opened in 13 rounds. Private memory of the shell (commit) began at 74 MiB, reached about 100 MiB after 20 minutes with
wallpaper changes and stayed between 96 and 114 MiB for the last 25. Handles went from 900 to about 1450 and stayed there, or 1590 with a panel open. The process with the video took 52 to 55 MiB, for
moments up to 234 MiB with a video of 3840x2160 in sight. Nothing crashed. This is no replacement for days of use.
