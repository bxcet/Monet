# Status

Updated 2026-12-26. Milestone 1 (first runnable shell, coexistence mode) and tray icons.

"Works" means it was run on the development machine: Windows 11 build 26200, one 2560x1440 display at 100 %
and 144 Hz, RTX 3080.

| Area | State | Evidence or gap |
|---|---|---|
| Taskbar, full width or floating | Works | Work area reserved; hides for fullscreen windows; returns after |
| Start button, Start menu | Works | Pins, all apps, context menus, power menu, account menu |
| Search: apps, settings, calculator | Works | Typing in Start |
| Search: files | Works with Everything running | No other source |
| Pinned and running apps | Works | Launch, activate, minimise, group, context menu |
| Reordering pins by dragging | Works | |
| Clock and calendar | Works | |
| Volume | Works | Master, per app, output list. Switching the output device was never triggered in a test |
| Now Playing | Works with a test session | Not tried with Spotify or a browser. Skip, shuffle and repeat untested in a real player |
| CPU and memory | Works | |
| Light, dark, automatic | Works | |
| Accent colours, 9 variants, contrast | Works | Wallpaper colours untested: the test machine has a plain background |
| Themed icons | Works | |
| Settings | Works | 5 pages, live changes |
| Layout editor | Works | Mouse drag and arrow keys |
| Tray icons | Works | 10 programs on the test machine. Clicks, menus, icon changes, hiding, crash of the program, kill of Monet. Untested: Explorer restart, elevated programs |
| Replace the Windows taskbar | Works | Hidden while running; back after exit and after a kill |
| Emergency hot key | Works | Tested on the recovery program with a hung process |
| Windows key opens Start | Works | Tested with synthetic key events |
| Safe mode after repeated crashes | Unit test only | |
| UI Automation | Works | Tree read, Start opened through it. No session with Narrator yet |
| Several displays, other scale factors | Written, untested | One display available |
| Sleep, session lock, remote desktop, Explorer restart | Untested | |
| Power actions | Untested on purpose | |

Not implemented: everything else in `ROADMAP.md`. The most visible gaps are notifications,
window previews and the app switcher; Windows still provides them.
