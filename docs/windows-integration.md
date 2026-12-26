# Windows integration

| Area | Method | File |
|---|---|---|
| Screen space | App bar: `ABM_NEW`, `ABM_QUERYPOS`, `ABM_SETPOS`, `ABM_REMOVE`; repositions on `ABN_POSCHANGED` | `monet-shell/src/appbar.rs` |
| Open windows | `EnumWindows` snapshot, refreshed by a shell hook and WinEvents | `monet-platform/src/windows_list.rs` |
| Installed apps | Enumerates the shell's `AppsFolder`; launches `shell:AppsFolder\<AUMID>` with `ShellExecuteExW` (`runas` for admin) | `monet-platform/src/apps.rs` |
| Taskbar pins | `.lnk` files in the Quick Launch TaskBar folder, ordered by the `Taskband\Favorites` registry blob (not a documented format). Read once, on first start | `monet-platform/src/apps.rs` |
| Icons | `IShellItemImageFactory`; `WM_GETICON` and class icons for windows | `monet-platform/src/icons.rs` |
| Wallpaper | `IDesktopWallpaper`, then `SPI_GETDESKWALLPAPER` | `monet-platform/src/image.rs` |
| Light or dark | Reads `AppsUseLightTheme` | `monet-platform/src/image.rs` |
| Media | `GlobalSystemMediaTransportControlsSessionManager` | `monet-media/src/now_playing.rs` |
| Audio | Core Audio endpoint and session APIs with change callbacks | `monet-media/src/audio.rs` |
| Default output | `IPolicyConfig` | `monet-media/src/audio/policy_config.rs` |
| Files | Everything `WM_COPYDATA` IPC | `monet-platform/src/files.rs` |
| Windows key | `WH_KEYBOARD_LL` | `monet-shell/src/winkey.rs` |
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

Installed only when `start.windows-key` is true, on its own thread. It tracks whether the Windows key
was pressed alone. If so it replaces the release with an unassigned key (`0xE8`) plus the release,
which stops Windows opening Start, and tells Monet. Its own injected events are tagged and passed.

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

Not implemented: notification area (tray) hosting, virtual desktop controls, window previews, jump
lists, notifications.
