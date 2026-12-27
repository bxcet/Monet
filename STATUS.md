# Status

Updated 2026-12-27. Milestone 1 (first runnable shell, coexistence mode), tray icons, weather, prayer times, brightness, Quick Settings, window previews, timers, text widget, clipboard history, file shelf and Claude and Codex usage. Phase 4 is complete.

"Works" means it was run on the development machine: Windows 11 build 26200, one 2560x1440 display at 100 %
and 144 Hz, RTX 3080.

| Area | State | Evidence or gap |
|---|---|---|
| Taskbar filled with widgets | Works | Default widgets and all nineteen, full width and floating; volume slider dragged. The brightness slider was not tried: no display here answers |
| Taskbar, full width or floating | Works | Work area reserved; hides for fullscreen windows; returns after |
| Start button, Start menu | Works | Pins, all apps, context menus, power menu, account menu |
| Search: apps, settings, calculator | Works | Typing in Start |
| Search: files | Works with Everything running | No other source |
| Pinned and running apps | Works | Launch, activate, minimise, group, context menu |
| Window previews | Works | Two windows of one program: switch, close with the button and the middle mouse button, minimised window. Several displays and a lost graphics device are written, not run |
| App switcher | Works | Real key presses: short press, hold, arrows, Escape, held keys, a frozen Monet. One keyboard layout, one display. Not tried: sticky keys, remote desktop |
| Reordering pins by dragging | Works | |
| Clock and calendar | Works | |
| Volume | Works | Master, per app, output list. Switching the output device was never triggered in a test |
| Now Playing | Works with a test session | Not tried with Spotify or a browser. Skip, shuffle and repeat untested in a real player |
| CPU and memory | Works | |
| Taskbar that hides | Partly run | Looked at in pictures, the decision when to come and go has a unit test. Never seen sliding on the real screen |
| Clipboard, emoji and run panels on Win + V, Win + . and Win + R | Partly run | The panels looked at with made-up content, the keys by unit tests. Pressing the real keys, putting text into another program and starting something from the run box were not tried |
| Uninstalling from Start | Partly run | Finding the uninstaller compared with the programs of the test machine. No program was ever uninstalled |
| Equaliser | **Never heard** | Equalizer APO is not installed on the test machine. What is written for it follows its documentation and has unit tests |
| Monet Task Manager | Works | All pages looked at. Ending a process has a unit test; its button and the menus were not pressed on real programs |
| Monet Snip | Works | Choosing a part, arrow, rectangle, mosaic, highlighter, numbers, text, saving. Copying, text recognition from the window and the delay were not tried live |
| Weather | Works | Live data from Open-Meteo. Turning it off deletes the forecast and leaves no connection |
| Prayer times | Works | Istanbul compared with an independent calculator: within 1 minute. Published timetables: `docs/prayer-times.md` |
| Prayer notice, mosque timetable | Works | Tested with a prepared timetable. The import dialog itself was not opened |
| Brightness and contrast | Written, not confirmed | The monitor of the test machine was off. The panel shows "No brightness control" correctly |
| Quick Settings panel, tiles, tile editor | Works | Theme tile, dragging, resizing and removing tiles. Tiles that open Windows pages were not pressed |
| Network state | Works with a cable | Connecting and disconnecting was not tried |
| Wi-Fi | Written, never run | No adapter in the test machine |
| Bluetooth | Reading works | Six paired devices listed. Switching, connecting and removing never run |
| Microphone | Partly tested | Level changed and restored, programs listed. Mute, other input and the moving meter never seen: both microphones were muted |
| Timers, stopwatch | Works | Ended with a notice, kept over a restart, announced late after one. Sleep and a changed clock are covered by the way times are kept and unit tests, not tried. Copying laps not tried |
| Text widget | Works | Live values and settings. The click action was not pressed |
| Clipboard history | Works | Recording, exclusions and pictures tested on a clipboard of its own; the panel with made-up entries. Not used with real password managers |
| File shelf, drag and drop | Works | Files in and out of another program, text and pictures out. Not tried with Explorer or a browser |
| Claude and Codex usage | Works | Codex with real session files; Claude with made-up numbers in the documented format, not yet from a running Claude Code |
| Notifications | Works | Panel, badge, removing and banners with own test notifications. Do Not Disturb was simulated, not switched |
| Monet Files | Works | Run on throw-away files: rename, new folder, delete to the Recycle Bin, moving and copying by dragging, undo, tabs, two panes, menu of Windows, a folder without access, a name conflict, properties, a script started in its own folder. Cut and paste on a clipboard of its own. Not tried: network shares, removable drives, very long paths, dragging to Explorer |
| Wallpaper | Works | Picture, folder with changes, colour, gradient, generated, times of the day, switching off, and a change by another program. One display. A slideshow of Windows was not brought back in a test |
| Moving wallpaper, clock with depth | Works | Seen on the desktop over a Windows picture and a generated one; stops while covered; ends with a killed shell. Explorer restart, battery saver and lock screen not tried |
| Monet Files: search, preview, renaming many | Works | On throw-away files, and a search through `C:\Windows`. Preview seen with a picture and a text; videos, PDF and files that are only online not tried |
| Monet Files: archives, folder sizes | Works | ZIP, 7z and RAR browsed or extracted, names in several scripts, a ZIP with paths that lead out of the folder, a damaged one, 5000 entries. Windows asked for the password; entering it was not tried. Opening a file out of an archive was not tried |
| Monet Files: Recycle Bin, recent files | Works | Only with files of the tests: deleted, shown, restored, also when their folder was gone. Monet asks before deleting out of the bin. Emptying was not tried. Recent files from made shortcuts: Windows keeps none on the test machine |
| Monet Files: views, tags, own dialogs | Works | List, gallery, two tags on a file, choosing a picture, properties, deleting for good, a name that is there already, unpacking 800 MB with pause and cancel. By tests only: a file in use, replace, skip. Not tried: something too large for the Recycle Bin, administrator prompts |
| Monet Files: disk usage, comparing | Works | The whole system drive (404 GB); two texts and two folders. Not tried in the window: pictures, one file in each pane |
| Monet Files: properties, menu of drives | Works | On throw-away files: all tabs, renaming, hiding, unblocking; a drive was only looked at. Not tried: ejecting, formatting, disconnecting, the pages of Windows, settings that reach an open window |
| Setup program | Works | Installed, updated and removed in a folder for tests, also while Monet ran. Not run into the real Start menu, not on another computer |
| Icon packs | Works | On the taskbar and the desktop, with one picture made for it. Choosing a picture for one app was not tried |
| Automation | Works | Two rules at a time of the day: a text and the light theme. By tests only: sun, battery, programs, sound devices, displays |
| Desktop: groups, special folders | Works | On a test folder: made, opened, menu. By tests only: dropping on a group, taking out. Another display not tried |
| Profiles | Works | Saved, and one that came by itself with the program in front. By tests only: hours, battery, going back, tasks |
| Lyrics and covers in the Now Playing panel | Works | With the test player of `monet-media` and once with a real song from LRCLIB |
| Video wallpaper | Works | H.264, HEVC and VP9 files up to 3840x2160 at 60 pictures a second, a turned one, a damaged one, one with sound (no active audio stream); stops while covered and gives its memory back. One display |
| Weather wallpaper | Works | Real weather of London through Open-Meteo; every weather in every light drawn into a test picture |
| Following the mouse | Works | 61 pixels between both edges at 2560 wide, the clock half |
| Painted masks | Works | Painted, seen on the desktop, removed again |
| Desktop widgets | Works | All eleven kinds in several sizes; moved, resized, removed, typed into with the real mouse and keyboard; stay with "Show desktop"; not drawn while covered. One display |
| Desktop icons | Works | On a test folder: moved, dropped into a folder, renamed, deleted, new folder, dropped from Monet Files, several at once, free places, themed, a killed process came back. The real desktop was only read |
| Hiding the icons of Explorer | Works | Shown before: back after quitting, after switching off and after the shell was killed. Hidden before: stay hidden. The messages of signing out and of an Explorer that was started again were sent to Monet by a test; a real sign-out and a real restart were not tried |
| Icons on all displays | Works with pretended displays | Two in one real display, 100 and 150 %: Recycle Bin and This PC moved between them and back, menus. Files only by a test: dragging them needs the real mouse |
| People and things in front, widgets behind it | Works | Nine pictures of Windows; two widgets behind the flower of Windows 11. No photos of people were tried |
| Folder with videos | Works | 40 minutes with a change every minute: four videos, three pictures and a damaged video, which is skipped until the next turn |
| Replacing File Explorer | Works | In the real registry: `Win + E`, a drive, the Recycle Bin, This PC, and undone again. A double click inside File Explorer was not tried |
| Light, dark, automatic | Works | |
| Accent colours, 9 variants, contrast | Works | Wallpaper colours tried on the 24 pictures that come with Windows: 23 fit, `ThemeB\img24.jpg` (orange and pink on black) gives violet. Changes while Monet runs are followed |
| Themed icons | Works | |
| Settings | Works | 5 pages, live changes |
| Layout editor | Works | Mouse drag and arrow keys |
| Tray icons | Works | 10 programs on the test machine. Clicks, menus, icon changes, hiding, crash of the program, kill of Monet. Untested: Explorer restart, elevated programs |
| Replace the Windows taskbar | Works | Hidden while running, also when it hides by itself: with the mouse at its edge and with the Windows key. Back after exit and after a kill |
| Right end shows the desktop | Works | Real click in the last pixel of the corner, there and back |
| Emergency hot key | Works | Tested on the recovery program with a hung process |
| Windows key opens Start | Works | Tested with synthetic key events |
| Safe mode after repeated crashes | Unit test only | |
| UI Automation | Works | Tree read, Start opened through it. No session with Narrator yet |
| Several displays, other scale factors | Written, untested | One display available |
| Sleep, session lock, remote desktop, Explorer restart | Untested | |
| Power actions | Untested on purpose | |

Not implemented: everything else in `ROADMAP.md`.
