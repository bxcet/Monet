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
| Window previews | 26200 | User | DWM thumbnails | No picture of minimised windows | App icon | T1 |
| Monitor brightness | 26200 | User | Monitor Configuration API (DDC/CI); WMI for built-in panels | Slow monitors; some have DDC/CI switched off | Panel says that the display has no control | Code run, no display answered yet |
| Network connection | 26200 | User | `NetworkInformation`, `GetIfEntry2` | None known | "Not connected" | T1, Ethernet |
| Wi-Fi | 26200 | User; Windows asks for location access to list networks | Native Wifi API | First adapter only; no hidden, WEP or enterprise networks | Windows settings | Never run: no adapter |
| Bluetooth devices | 26200 | User | `DeviceWatcher`, WinRT Bluetooth | Battery from an undocumented property | "Not available" | T1, reading only |
| Bluetooth switch, connect, remove | 26200 | User | `Radio`, kernel streaming property of audio devices, `UnpairAsync` | Connect for audio devices only | Windows settings | Never run |
| Microphone level, mute, default | 26200 | User | Core Audio, `IPolicyConfig` | Programs in exclusive mode are not listed | Empty state | Level T1; mute and default not run |
| Clipboard history | 26200 | User | `AddClipboardFormatListener` | Unmarked passwords cannot be recognised | Private mode | T1, on a clipboard of its own |
| Drag and drop | 26200 | User | OLE: `RegisterDragDrop`, `SHDoDragDrop` | Not with programs that run as administrator | Copy the files | T1 |
| Notifications | 26200 | User; Windows must allow desktop programs to read them | `UserNotificationListener` | Text only; Windows banners stay | Notification centre of Windows | T1 |
| Notification banners of Monet | 26200 | User, plus consent in Settings | Own window | Only while Do Not Disturb is on | Banners of Windows | T1, Do Not Disturb was simulated |
| Weather | 26200 | User, plus consent in Settings | WinHTTP to Open-Meteo | No alerts, no radar | Last forecast from the disk | T1 |
| Prayer times | 26200 | User | Own calculation, time zones from Windows | Methods differ from mosques by minutes | Mosque timetable as CSV | T1 |
| Launch apps | 26200 | User; admin prompt for `runas` | `AppsFolder` | None known | None | T1 |
| Uninstall | 26200 | User | Runs the uninstaller that the program registered, or removes a Store app through `PackageManager` | Opens Windows Settings when the uninstaller is not known for sure | None | T1 |
| Set default audio output | 26200 | User | `IPolicyConfig` | Undocumented | Default unchanged | T1 |
| Volume, per-app volume | 26200 | User | Core Audio | App ids are process ids | Empty state | T1 |
| Now Playing | 26200 | User | Media transport controls | Only apps that publish a session | Empty state | T1 |
| File operations | 26200 | User; admin prompt of Windows where needed | `IFileOperation` | Undo for moving and renaming only | Explorer | T1 |
| Menu of Windows for files | 26200 | User | `IContextMenu` | Classic menu, not the short one of Windows 11 | Explorer | T1 |
| File search | 26200 | User | Everything IPC | Needs Everything running | No file results, hint shown | T1 |
| Windows key | 26200 | User | Low-level keyboard hook | Opt-in | `Ctrl+Alt+Space` | T1 |
| App switcher on Alt + Tab | 26200 | User | Low-level keyboard hook, DWM thumbnails | Not over programs with administrator rights; current virtual desktop only | The one of Windows | T1 |
| Wallpaper | 26200 | User | `IDesktopWallpaper`; changes noticed through `RegNotifyChangeKeyValue` | Spotlight cannot be brought back | Old wallpaper | T1 |
| Moving wallpaper, clock on the desktop | 26200 | User | Child window of `Progman`, message `0x052C` ([ADR 8](adr/0008-live-wallpaper-behind-the-icons.md)) | Undocumented; 24H2 or later | Still wallpaper | T1 |
| Widgets and icons on the desktop | 26200 | User | Tool windows at the bottom, `SetWinEventHook` for the order | In front for a moment after "Show desktop" ends | None shown | T1 |
| Hiding the icons of Explorer | 26200 | User | `IFolderView2` of the desktop view | Explorer keeps the state, so it is noted and restored | Both are shown | T1 |
| Wallpaper colour | 26200 | User | `IDesktopWallpaper` | Picture wallpapers only | Accent setting | T1 |
| Power actions | 26200 | User (`SeShutdownPrivilege`) | Session APIs | Sleep and hibernate shown only if supported | Action hidden | T1 |
| Display scaling | 26200 | User | Per-monitor DPI v2 | Only 100 % tested | None | T1 |

Windows 10 and ARM64: not tested.
