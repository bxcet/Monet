# Windows capability matrix

**Tested configuration (T1):** Windows 11 build 26200, one 2560x1440 display at 100 % scale. No other
Windows version or display setup has been tested. "T1" means this is the only configuration the
feature can have been run on, not that each row has a recorded test.

No feature needs administrator rights to run.

| Feature | Windows | Permission | Method | Limitation | Fallback | Tested |
|---|---|---|---|---|---|---|
| Taskbar space | 26200 | User | App bar | Bottom edge only | None | T1 |
| Hide Windows taskbar | 26200 | User | Auto-hide + `ShowWindow` | Tray icons move to Monet | Windows taskbar stays | T1 |
| Tray icons | 26200 | User | Own `Shell_TrayWnd` window that forwards to Explorer ([ADR 6](adr/0006-tray-host.md)) | Undocumented message header; programs that ignore `TaskbarCreated` appear late | Windows shows its own tray | T1 |
| Window list | 26200 | User | Shell hook, WinEvents | Elevated windows cannot be minimised or closed | None | T1 |
| Monitor brightness | 26200 | User | Monitor Configuration API (DDC/CI); WMI for built-in panels | Slow monitors; some have DDC/CI switched off | Panel says that the display has no control | Code run, no display answered yet |
| Weather | 26200 | User, plus consent in Settings | WinHTTP to Open-Meteo | No alerts, no radar | Last forecast from the disk | T1 |
| Prayer times | 26200 | User | Own calculation, time zones from Windows | Methods differ from mosques by minutes | Mosque timetable as CSV | T1 |
| Launch apps | 26200 | User; admin prompt for `runas` | `AppsFolder` | None known | None | T1 |
| Uninstall | 26200 | User | Opens `ms-settings:appsfeatures` | Does not uninstall itself | None | T1 |
| Set default audio output | 26200 | User | `IPolicyConfig` | Undocumented | Default unchanged | T1 |
| Volume, per-app volume | 26200 | User | Core Audio | App ids are process ids | Empty state | T1 |
| Now Playing | 26200 | User | Media transport controls | Only apps that publish a session | Empty state | T1 |
| File search | 26200 | User | Everything IPC | Needs Everything running | No file results, hint shown | T1 |
| Windows key | 26200 | User | Low-level keyboard hook | Opt-in | `Ctrl+Alt+Space` | T1 |
| Wallpaper colour | 26200 | User | `IDesktopWallpaper` | Picture wallpapers only | Accent setting | T1 |
| Power actions | 26200 | User (`SeShutdownPrivilege`) | Session APIs | Sleep and hibernate shown only if supported | Action hidden | T1 |
| Display scaling | 26200 | User | Per-monitor DPI v2 | Only 100 % tested | None | T1 |

Windows 10 and ARM64: not tested.
