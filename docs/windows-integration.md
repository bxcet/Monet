# Windows integration

| Area | Method | File |
|---|---|---|
| Screen space | App bar: `ABM_NEW`, `ABM_QUERYPOS`, `ABM_SETPOS`, `ABM_REMOVE`; repositions on `ABN_POSCHANGED` | `monet-shell/src/appbar.rs` |
| Open windows | `EnumWindows` snapshot, refreshed by a shell hook and WinEvents | `monet-platform/src/windows_list.rs` |
| Installed apps | Enumerates the shell's `AppsFolder`; launches `shell:AppsFolder\<AUMID>` with `ShellExecuteExW` (`runas` for admin) | `monet-platform/src/apps.rs` |
| Taskbar pins | `.lnk` files in the Quick Launch TaskBar folder, ordered by the `Taskband\Favorites` registry blob (not a documented format). Read once, on first start | `monet-platform/src/apps.rs` |
| Window previews | DWM thumbnails, drawn by the compositor into a window of Monet | `monet-platform/src/thumbnail.rs` |
| Icons | `IShellItemImageFactory`; `WM_GETICON` and class icons for windows | `monet-platform/src/icons.rs` |
| Wallpaper | `IDesktopWallpaper`, then `SPI_GETDESKWALLPAPER` | `monet-platform/src/image.rs` |
| Light or dark | Reads `AppsUseLightTheme` | `monet-platform/src/image.rs` |
| Media | `GlobalSystemMediaTransportControlsSessionManager` | `monet-media/src/now_playing.rs` |
| Audio | Core Audio endpoint and session APIs with change callbacks | `monet-media/src/audio.rs` |
| Default output | `IPolicyConfig` | `monet-media/src/audio/policy_config.rs` |
| Network | `NetworkInformation` with its change event; Native Wifi API with notifications | `monet-platform/src/network.rs` |
| Bluetooth | Device watchers for paired devices, `Radio`, kernel streaming property to connect audio devices | `monet-platform/src/bluetooth.rs` |
| Clipboard history | Clipboard listener on a message window of its own thread | `monet-platform/src/clipboard.rs` |
| Copying and dragging out | Data objects of the shell, with `OleSetClipboard` or `SHDoDragDrop` | `monet-platform/src/transfer.rs` |
| Files dropped on Monet | `IDropTarget` per window, for one area of it. Asks for a link or a copy, never for a move | `monet-ui/src/window.rs` |
| Notifications | `UserNotificationListener`; `EvtSubscribe` on the push notification log for the moment one is delivered; `NotificationModeChanged` for Do Not Disturb | `monet-platform/src/notifications.rs` |
| Usage limits | Claude Code status line (documented), Codex session files (not documented), folder change notifications | `monet-platform/src/usage.rs` |
| Files | Everything `WM_COPYDATA` IPC | `monet-platform/src/files.rs` |
| Windows key, Alt + Tab | `WH_KEYBOARD_LL` | `monet-shell/src/keys.rs` |
| App switcher | DWM thumbnails; order of use from foreground events | `monet-shell/src/switcher.rs` |
| Power | `LockWorkStation`, `ExitWindowsEx`, `SetSuspendState` | `monet-platform/src/session.rs` |
| Taskbar hiding | See below | `monet-recovery` |

## Window tracking

A thread with a hidden top-level window (message-only windows get no shell hook messages). The shell
hook reports flashing and activation. WinEvent hooks report foreground, minimise, destroy, show,
hide, rename, reparent and cloak changes; location changes are hooked for the foreground process
only. Events are coalesced for 30 ms.

## IPolicyConfig (undocumented)

The interface the Sound control panel uses. Only `SetDefaultEndpoint` is called, for all three roles.
If Windows removes or changes it, the call fails, the error is ignored and the default stays.

## Keyboard hook

Installed only when `start.windows-key`, `switcher.alt-tab` or a key under `shortcuts` is true, on its own thread. It tracks whether the Windows key
was pressed alone. If so it replaces the release with an unassigned key (`0xE8`) plus the release,
which stops Windows opening Start, and tells Monet. Its own injected events are tagged and passed.

Win + V, Win + . and Win + R open panels of Monet in the same way. With the shortcuts of Task Manager and Snip on, the hook takes only the Esc of Ctrl + Shift + Esc and the S of Win + Shift + S, and starts the program from
a thread, so that it works while the shell hangs.

With Alt + Tab on, the hook takes Tab while Alt is held and posts commands to the shell. Until Alt is released it also takes the
other keys, because nobody can see what they would do in the program in front. A release is taken only when its press was,
or a held key would stay down for the program that saw it go down. If the shell does not answer within 700 ms, Alt + Tab goes
to Windows, and commands that waited longer are dropped. Windows does not call the hook for programs with administrator
rights or on the secure desktop, so its own switcher opens there.

## Everything IPC

Finds the window class `EVERYTHING_TASKBAR_NOTIFICATION` (or a class with that prefix), sends a
`QUERY2W` request sorted by date modified, and parses the reply. 2 s send timeout. Stale replies are
dropped.

## Taskbar hiding and watchdog

`monet-recovery` saves the `ABM_GETSTATE` flags, sets auto-hide and hides `Shell_TrayWnd` and
`Shell_SecondaryTrayWnd`. `monet.exe` starts `monet-recovery.exe --watch <pid>`, which holds
`Ctrl+Alt+Shift+R` and restores when the process ends. If the watchdog cannot start, the taskbar is
not hidden. Steps for users: [recovery.md](recovery.md).

## Other messages and names

| Name | Use |
|---|---|
| `Local\MonetShell` mutex | Single instance per session |
| `MonetCommand` | Second instance or keyboard hook asks the running shell to act |
| `MonetQuit` | Watchdog asks Monet to quit |
| `TaskbarCreated` | Explorer restarted: hide again and rebuild bars |
| `WM_DISPLAYCHANGE` | Rebuild bars |
| `WM_SETTINGCHANGE` | Reload wallpaper and theme |
| `WM_ENDSESSION` | Restore the taskbar and quit |
| `Ctrl+Alt+Space` | Open Start |

## Tray icons

`monet-platform/src/tray.rs`, see [ADR 6](adr/0006-tray-host.md). While the Windows taskbar is hidden, an invisible window of
class `Shell_TrayWnd` stands in front of Explorer's. It reads the `WM_COPYDATA` messages of `Shell_NotifyIcon` and forwards
everything to Explorer. Clicks go to the program as the callback messages that Explorer would send, by icon version.
`Shell_NotifyIconGetRect` is answered with the place on Monet's bar.

App bar calls of Monet itself run inside `TrayHost::step_aside`.

`crates/monet-platform/examples/tray_dump.rs` lists the icons and checks the host against a live system.

## Windows pages that Monet opens

Where Windows has no public interface, a tile opens the page of Windows: `ms-screenclip:`, `ms-settings:nightlight`,
`ms-settings-displays-topology:projection`, `ms-settings:quiethours`, `ms-settings:bluetooth` to pair a device.

## Wallpaper

Videos are played by `IMFMediaEngineEx` in windowless mode with a source of Monet ([ADR 9](adr/0009-videos-as-wallpaper.md)).

`IDesktopWallpaper` runs in Explorer, sets pictures for each display and sends no message about it. Monet waits for changes of
`HKCU\Control Panel\Desktop` instead, read only. A display can have an empty name there, for example while the monitor is off; its wallpaper
is then set for all displays. "Fill" cuts a third of what is too high at the top and two thirds at the bottom.

## Files

`IFileOperation` does every change (`fileops.rs`). `FindFirstChangeNotificationW` reports changes, on fixed drives only, because it can
block on others. The context menu is `IContextMenu` of the shell folder, shown with `TrackPopupMenuEx`; it loads the extensions
of other programs, which is why Files is a process of its own. Thumbnails come from `IShellItemImageFactory`.

## Desktop

Widgets and icons are tool windows at the bottom of the order ([ADR 10](adr/0010-windows-on-the-desktop.md)). `SHQueryRecycleBinW` counts what is in
the Recycle Bin, `SHChangeNotifyRegister` tells about changes in it, `SHEmptyRecycleBinW` empties it after asking. Explorer's own icons are read
and hidden through `IFolderView2` of the desktop, found with `IShellWindows::FindWindowSW(SWC_DESKTOP)`.

## Not implemented

Virtual desktop controls, jump lists.
