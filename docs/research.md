# Reference project research

Date: 2026-12-26.

This document records how existing Windows shell replacements and related tools solve the problems Monet Shell has to solve. We use it to choose techniques. No code was copied.

## Method

- Repositories were cloned with `git clone --depth 1` into a temporary directory and read. PowerToys was a sparse, blobless clone.
- Nothing was built or run. No behaviour below was tested by us.
- Licence, last push and language came from the GitHub REST API and the LICENSE files on the date above.
- "Priority 1" projects were read in the areas that matter to us, not line by line. "Priority 2" projects got a short, targeted look.
- A statement is fact only where we saw it in source or docs. A measurement quoted from a source comment or an issue is that author's claim. Anything else is marked **unverified**.
- Evidence paths are written as `repo: path`.

Licence rule: **GPL and AGPL code must not be copied or translated into Monet.** Komorebi has its own non-standard licence and is treated the same way. MIT code may be reused with attribution, but the current plan is to reimplement.

## Comparison

| Project | Licence | Last push | Stack | Replaces | Depth |
|---|---|---|---|---|---|
| eythaann/Seelen-UI | **AGPL-3.0** | 2026-12-23 | Rust backend, WebView2 (web UI) | Taskbar, dock, launcher, tray, notifications, tiling | 1 |
| gelenmedya/rustyfiles | MIT | 2026-12-26 | Rust, forked GPUI | File manager, plus a dock, Start, switcher | 1 |
| amnweb/yasb | MIT | 2026-12-26 | Python, Qt/QML, C++ hook DLL | Status bar | 1 |
| bardesss/perchbar | MIT | 2026-12-21 | Rust, Tauri 2 settings UI, Direct2D strip | Adds widgets to the taskbar | 1 |
| Ayoub-Yone/Lucent-Obsidian | MIT | 2026-12-26 | Rust, wgpu, no WebView | Taskbar (dock), Start, search | 1 |
| Ayoub-Yone/Lucent | MIT | 2026-12-16 | Tauri 2 and React | Same, older generation | 1 (light) |
| glzr-io/glazewm | **GPL-3.0** | 2026-06-20 | Rust | Window manager | 2 |
| LGUG2Z/komorebi | **Komorebi License 2.0** | 2026-12-20 | Rust | Window manager | 2 |
| Flow-Launcher/Flow.Launcher | MIT | 2026-12-25 | C#, WPF | Launcher | 2 |
| microsoft/PowerToys | MIT | 2026-12-26 | C#, C++ | Command Palette and its dock | 2 |
| rocksdanister/lively (now lively-community/lively) | **GPL-3.0** | 2026-12-02 | C# | Animated wallpaper | 2 |
| ramensoftware/windhawk | **GPL-3.0** | 2026-12-03 | C++ engine, Rust core, Tauri UI | Mods injected into Windows | 2 |

`AmN-dev/yasb`, the address in the task, returns 404. The YASB project is `amnweb/yasb`.

## Techniques we adopt

### 1. Hiding and restoring the native taskbar

1. Find Explorer's taskbars by class: `Shell_TrayWnd` plus every `Shell_SecondaryTrayWnd`. Accept a `Shell_TrayWnd` only if its process is the one that owns `GetShellWindow()`. Other shells, and our own tray host, can own windows of that class. (`Lucent-Obsidian: crates/lucent-core/src/win32/taskbar.rs`, `primary`, `find_taskbars`.) Seelen additionally requires an empty title (`Seelen-UI: src/service/modules/taskbar/application/windows.rs`).
2. Write a state record to disk **before** the first change. At next start, if the record exists, repair first and keep the recorded value as the user's original. (`Lucent-Obsidian: taskbar.rs`, `init`, `persist_original`; `rustyfiles: crates/rf-shellguard/src/tbmodel.rs`.)
3. Only show again what we hid. Record the Explorer process id and start time, because ids and handles are reused. (`rustyfiles: tbmodel.rs`.)
4. Run a small guardian process that waits on the shell's process handle and shows the taskbar when the shell dies for any reason. No polling. (`rustyfiles: crates/rf-shellguard/src/beside.rs`; `Lucent-Obsidian: crates/lucent-app/src/shell.rs`, `run_guardian`, and `taskbar.rs`, `repair_from_persisted`.) rustyfiles refuses to hide until the guard is confirmed running.
5. Also restore on `WM_QUERYENDSESSION`/`WM_ENDSESSION`, `WM_CLOSE`, normal exit and panic. Latch a "quitting" flag so no late timer hides the taskbar again. (`Lucent-Obsidian: crates/lucent-core/src/win32/sentinel.rs`, `taskbar.rs`.) Offer an emergency hotkey (Lucent uses Ctrl+Alt+Shift+R).
6. Re-apply on the registered `TaskbarCreated` message. Allow it through UIPI with `ChangeWindowMessageFilterEx`. (`Seelen-UI: src/background/windows_api/event_window.rs`.)
7. Re-hide when Explorer shows the taskbar again (it does so when Start opens). Lucent checks `IsWindowVisible` and hides (`enforce_hidden`). Seelen runs a pass at delays of 0, then nine times 50 ms, then 250, 500, 1000 and 2000 ms (`modules/taskbar/application/mod.rs`, `HIDE_PASS_DELAYS_MS`).

A hidden taskbar **keeps its strip in the work area** (measured claim in `rustyfiles: crates/rf-shellguard/src/tbwork.rs`). Hiding alone is not enough. Two working answers:

- **A. Auto-hide then hide** (Lucent, Seelen): `ABM_SETSTATE(ABS_AUTOHIDE)`, then `ShowWindow(SW_HIDE)`. Restore the original state bits. Costs: it changes a user setting; each call resizes the work area and Explorer reflows desktop icons, so send it only when the value differs (`taskbar.rs`, `change_state`); on Windows 10 21H2 it can crash Explorer (Seelen comment).
- **B. Set the work area ourselves** (rustyfiles): `SystemParametersInfoW(SPI_SETWORKAREA)` without `SPIF_UPDATEINIFILE`, so nothing is persisted (`rf-shellguard/src/win/workarea.rs`). Costs: we must reassert it after Explorer or display changes.

Recommendation: start with A, using the persisted original and guardian. It is the more widely used path. Keep B for running with no Explorer.

### 2. Reserving work area (AppBar)

- Sequence: move the window to the target monitor, then `ABM_NEW`, `ABM_QUERYPOS`, adjust the returned rect, `ABM_SETPOS`, `SetWindowPos` to the granted rect. `ABM_REMOVE` on exit. (`Lucent-Obsidian: crates/lucent-core/src/win32/appbar.rs`; `PowerToys: src/modules/cmdpal/Microsoft.CmdPal.UI/Dock/DockWindow.xaml.cs`.)
- After `TaskbarCreated`, register again: Explorer lost every reservation. `ABM_NEW` returns false for a duplicate, so treat false as success only if this window already registered with this same shell window. (`Seelen-UI: src/background/widgets/webview/windows.rs`, `confirm_registration`.)
- Verify the result against the monitor work area and reassert a limited number of times (`rustyfiles: crates/rf-win/src/dock/band.rs`, `MAX_REASSERT`; Lucent's `work_area_reserves`).
- Debounce `ABN_POSCHANGED` (100 ms in `yasb: src/core/bar/appbar.py`) and handle `ABN_FULLSCREENAPP` by dropping the bar to `HWND_BOTTOM`, ignoring shell windows.
- If we own a fake `Shell_TrayWnd`, `SHAppBarMessage` from our own process may reach our window. Temporarily move the fake window below Explorer's while sending. (`Lucent-Obsidian: win32/tray_host.rs`, `bypass_for_shell`.)

### 3. Window enumeration and tracking

Events: `SetWinEventHook` out of context for create, destroy, show, hide, name change, foreground, minimise start and end, parent change, cloaked and uncloaked. Hook the individual events we need with `WINEVENT_SKIPOWNPROCESS` (`yasb: src/core/utils/win32/event_listener.py`; `glazewm: packages/wm-platform/src/platform_impl/windows/window_listener.rs`). Seelen hooks `EVENT_MIN..EVENT_MAX`, which we reject for idle CPU. Add `RegisterShellHookWindow` for flashing-window attention (`Lucent-Obsidian: crates/lucent-app/src/dock_attention.rs`). Re-enumerate after events that are not reliable (Seelen `revalidate`).

Taskbar filter rule for Monet, assembled from the sources:

1. `IsWindow` and `IsWindowVisible`.
2. `DWMWA_CLOAKED`: exclude if any bit other than `DWM_CLOAKED_APP` (0x1) is set. Shell cloak means another virtual desktop or a suspended UWP app; an app-cloaked window stays listed, as on the native taskbar. (`Lucent-Obsidian: win32/apps_enum.rs`, `hidden_by_cloak`.)
3. No `ITaskList_Deleted` window property (the app called `ITaskbarList::DeleteTab`). (Seelen `interactable.rs`; yasb `application_window.py`.)
4. If `WS_EX_APPWINDOW` is **not** set: exclude `WS_CHILD`, owned windows (`GW_OWNER`), `WS_EX_TOOLWINDOW` and `WS_EX_NOACTIVATE`. (Seelen; Lucent. yasb excludes tool windows even with `APPWINDOW`.)
5. Class deny list: `Progman`, `WorkerW`, `Shell_TrayWnd`, `Shell_SecondaryTrayWnd`, `Windows.Internal.Shell.TabProxyWindow`, `ForegroundStaging`, `ApplicationManager_DesktopShellWindow`, `XamlExplorerHostIslandWindow_WASDK`, `#32768`. (Subset of the yasb list.)
6. Non-empty title (Lucent).
7. Skip our own process and `SearchHost.exe` (yasb).

UWP handling:

- A packaged app's visible window is an `ApplicationFrameWindow` owned by `ApplicationFrameHost.exe`. The real app is the child `Windows.UI.Core.CoreWindow`. Resolve it with `EnumChildWindows` for a child with a different process id (Lucent `resolve_uwp_pid`).
- While minimised the CoreWindow is detached and top level. Seelen then finds it by class plus the frame's title. A frame with no CoreWindow at all is not listed. (`Seelen-UI: src/background/platform/window/windows/mod.rs`, `get_frame_creator`.)
- Frames receive a hide event when minimised. Do not remove them on `EVENT_OBJECT_HIDE`. (Seelen `apps/application/windows/mod.rs`.)
- A UWP window can fail the filter at creation. Re-check on parent change and uncloak (Seelen), or after 500 ms (`yasb: window_manager.py`).

Grouping identity: the window property `PKEY_AppUserModel_ID` first, then the process AUMID (`GetApplicationUserModelId`), then the executable path (`Lucent-Obsidian: apps_enum.rs`). Some apps set the AUMID late; re-read it on title change (Seelen).

### 4. Tray icons

The only live source of icon, tooltip and callback data found in these projects is intercepting `Shell_NotifyIcon`. It sends `WM_COPYDATA` with `dwData == 1` to the first window of class `Shell_TrayWnd`.

Adopt the **own-window method, no injection** (`Lucent-Obsidian: win32/tray_host.rs`; `yasb: src/core/services/systray/systray_monitor.py`):

- Create an invisible topmost window of class `Shell_TrayWnd` and keep it above Explorer's with a timer (Lucent 250 ms, yasb 100 ms).
- Forward every message (`WM_COPYDATA`, `WM_USER` and above) to the real tray window and return its answer, with a timeout and `SMTO_ABORTIFHUNG`.
- Copy the data as 32-bit fields. Check `cbData` before reading.
- Broadcast `TaskbarCreated` once so running apps add their icons again. Some apps ignore it (Seelen comment).
- Destroy the window as soon as Explorer's taskbar disappears.
- `dwData == 3` requests are `Shell_NotifyIconGetRect`; answer with our icon rectangle (yasb).
- Keep the registry history `HKCU\Control Panel\NotifyIconSettings` as a startup fallback for names and paths (`Lucent-Obsidian: win32/tray_icons.rs`).

This window also receives AppBar traffic and `ITaskbarList3` lookups (`TaskbandHWND` property), so forwarding must be complete (`rustyfiles: dock/badges.rs`).

### 5. Windows key

Two working designs:

- **Pass and mask** (rustyfiles): a `WH_KEYBOARD_LL` hook never swallows the Win key. On a lone release it injects virtual key `0xE8` down and up in one `SendInput` call before passing the release, so Windows does not open Start. Source says the timing needs live testing (`crates/rf-win/src/winkey/mask.rs`, `layer.rs`).
- **Hold and replay** (Lucent): swallow the Win press; on the first other key inject the Win press; on a lone release swallow and toggle our menu. The author states masking did not stop the Windows 11 shell (`win32/win_key.rs`, header).

The two claims conflict. Implement the pure state machine so either verdict can be chosen, try masking first (it cannot leave a stuck modifier), and test on real Windows 11.

Gotchas, from both:

- The callback must not allocate, lock, log or call COM. Post to a queue.
- A release is swallowed if and only if its press was.
- Ignore `LLKHF_INJECTED` events.
- Fail open when the UI heartbeat is stale or a fullscreen program is in front.
- Run the hook in its own thread or process. Lucent reports that a low-level hook is not called for keys while its own process owns the foreground window, and uses a helper process (measured claim; verify).
- Elevated foreground windows do not deliver to an unelevated hook. Win+L hides the Win release; reset state.
- Reinstall the hook periodically, since Windows silently removes slow hooks (Lucent re-installs on a timer; the second half is general Windows behaviour, not from these sources).

For other global hotkeys use `RegisterHotKey` (`Lucent-Obsidian: sentinel.rs`). Seelen uses the `win_hotkeys` crate (`src/service/modules/hotkeys`).

### 6. App enumeration and icons

- List `FOLDERID_AppsFolder` with `IShellItem` and `BHID_EnumItems`. Display name is `SIGDN_NORMALDISPLAY`, id is `SIGDN_PARENTRELATIVEPARSING`. (`Lucent-Obsidian: crates/lucent-core/src/win32/app_search.rs`, `scan_apps_folder`.)
- Lucent also scans both Start Menu `Programs` folders, the two Desktops and the `App Paths` registry keys, then de-duplicates by folded name. It gives `.lnk` entries priority. Flow Launcher scans the Start Menu folders for Win32 and uses `PackageManager` for UWP (`Plugins/Flow.Launcher.Plugin.Program/Programs/`).
- Launch packaged apps as `shell:AppsFolder\<AUMID>`.
- Icons: `SHCreateItemFromParsingName` to `IShellItemImageFactory::GetImage` with `SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK`. Request the next standard size (32, 48, 64, 96, 128, 256) and downscale ourselves; the shell's own stretching gives soft or dark-rimmed results. (`rustyfiles: crates/rf-win/src/dock/icons.rs`, `thumbs.rs`.) Same API in yasb and Flow Launcher.
- Work on a COM worker thread, never the UI thread. Delete the `HBITMAP`.
- For window icons with no shell entry, fall back to `WM_GETICON` or `GCLP_HICON` with a timeout (Lucent).

### 7. File manager (rustyfiles)

- UI: a pinned fork of GPUI (`Cargo.toml`, `[patch]` section).
- Virtualisation: GPUI `uniform_list` for the file view (`crates/rf-app/src/folder_view.rs`). Only visible rows are built.
- Listing: `FindFirstFileExW` with `FindExInfoBasic` and `FIND_FIRST_EX_LARGE_FETCH` (`crates/rf-win/src/listing.rs`).
- Operations: `IFileOperation` with `FOF_ALLOWUNDO`, `FOFX_RECYCLEONDELETE`, `FOFX_ADDUNDORECORD`, on a worker thread (`fileops.rs`). This gives Explorer's recycle bin, undo, conflict and elevation dialogs.
- Gotcha: with no shell window running, the copy engine never finishes. rustyfiles checks first and falls back to plain calls (`engine_guard.rs`). Important if Monet ever runs without Explorer.
- Thumbnails: cached first with `SIIGBF_INCACHEONLY`, then `SIIGBF_THUMBNAILONLY | SIIGBF_RESIZETOFIT`, then own decoder for common pictures, then the icon (`thumbs.rs`).
- MIT, so it is the safest reference for Monet's file manager.

### 8. Notifications

- Read with `UserNotificationListener`; remove with `RemoveNotification` and `ClearNotifications`.
- Without package identity, rustyfiles reports: `GetAccessStatus` and `GetNotificationsAsync` work, but the `NotificationChanged` event fails with `0x80070490`. It polls only while the panel is open and otherwise watches Windows' notification folder (`crates/rf-win/src/toasts/mod.rs`, `listener.rs`). This is that author's test on build 26300.
- It never calls `RequestAccessAsync`; it sends the user to `ms-settings:privacy-notifications`.
- To silence banners it switches Do Not Disturb through the **undocumented** COM interface `IQuietHoursSettings` (`toasts/mute.rs`). The same file says writing the `NOC_GLOBAL_SETTING_TOASTS_ENABLED` registry value does not work. Seelen also has an undocumented quiet-hours binding (`windows_api/undocumented/quiet_hours_settings.rs`).
- Treat this as optional and reversible: record the previous profile and restore it.

## Techniques we reject, and why

| Technique | Where seen | Why rejected |
|---|---|---|
| WebView2 UI | Seelen-UI, Lucent | Against project rules and costly. Seelen issue #2044 reports 18 processes and about 827 MB; #1953 reports 0.9 to 1.0 GB across 13 processes with three displays (user reports, not measured by us). |
| DLL injection into Explorer for tray data | `Seelen-UI: src/hook_dll/`; `yasb: src/core/services/systray/hook/trayhook.cpp`, `systray_hook.py` | A fault crashes Explorer, antivirus may flag it, and the own-window method needs none. |
| DLL guard subclassing the taskbar | `Seelen-UI: src/hook_dll/src/taskbar_guard.rs` | Good fail-open design (it detaches when the owner process dies), but it is injection. Revisit only if re-hide flicker is unacceptable. |
| Windhawk-style global injection | `windhawk: src/` | Same risks on a larger scale; GPL-3.0. |
| Child window parented into `Shell_TrayWnd`, positioned by UI Automation | `perchbar: app/src/strip/window.rs`, `uia.rs` | We replace the taskbar, not extend it. Cross-process UIA can block for hundreds of ms (its own comment). |
| UIA or registry only for tray icons | `Lucent-Obsidian: tray_icons.rs` | UIA sees nothing while the taskbar is hidden; the registry holds only the first icon picture. Fallback only. |
| Hooking `EVENT_MIN..EVENT_MAX` | `Seelen-UI: src/background/platform/hook/windows/mod.rs` | Wakes on every accessibility event. |
| `ABM_SETSTATE` sent on every re-hide | warned against in Seelen and Lucent | Reflows icons, re-triggers Explorer's show, can crash Explorer on 21H2. |
| `SW_HIDE` with no work-area handling | naive approach | Leaves an empty strip (rustyfiles). |
| Opening native Start by synthesising Win | `Seelen-UI: platform/shell/windows.rs` | Acceptable only as an explicit fallback button; it interacts with our own hook. |

## Per-project notes

### Seelen-UI (AGPL-3.0, do not copy)
Rust backend with a privileged helper service and WebView2 widgets. The service owns taskbar hide and restore and restores on its own cleanup (`src/service/main.rs`, `cleanup`). The widest behaviour reference for window filtering and tray semantics. Memory: the changelog records repeated memory fixes and periodic DevTools-protocol cleanup; issues #1888, #2044, #1953 and #2129 report WebView2 growth, process count and a temp icon cache of 346,129 files (user reports). Its start menu reads the Start Menu known folders (`src/background/platform/paths/windows.rs`); its full app index was not read.

### rustyfiles (MIT)
Larger than a file manager: dock, Start, switcher, toasts, clipboard, and a watchdog crate intended for a future `Shell` registry replacement. Its taskbar code is deliberately conservative and separates pure rules from the one file that calls Windows (`rf-shellguard`). That structure is worth imitating. It hides with window visibility only and does not use `ABM_SETSTATE`, because that writes user settings.

### YASB (MIT)
A status bar, not a taskbar replacement. No native taskbar hiding was found in our search. AppBar recovery: one queued re-register per burst of `TaskbarCreated` broadcasts. It can obtain tray data by own window or by injected DLL; which is the default is unverified.

### PerchBar (MIT)
Widgets drawn with Direct2D into a layered child of the taskbar, with a Tauri settings window. Useful ideas: a UI thread that never blocks on Explorer, and a separate window to receive broadcasts that a child window does not get.

### Lucent-Obsidian and Lucent (MIT)
Obsidian is the native Rust and wgpu successor; Lucent is Tauri and React. They share much of the `win32` layer. The comments record field bugs with dates, which makes them the best gotcha list. One: after displays wake, Explorer may drop auto-hide and show a message box; Lucent detects and closes it (`taskbar.rs`, `auto_hide_dropped`, `close_auto_hide_box`).

### GlazeWM (GPL-3.0)
Manageable means visible and not cloaked, not `WS_CHILD`, `WS_EX_NOACTIVATE` or `WS_EX_TOOLWINDOW`, and not an owned window without `WS_CAPTION` (menus in Notepad++ and KeePass). (`packages/wm/src/commands/window/manage_window.rs`.) The caption test is a useful extra for popups.

### komorebi (Komorebi License 2.0, do not copy)
A tiling rule, stricter than a taskbar needs: `WS_CAPTION` and `WS_EX_WINDOWEDGE`, not `WS_EX_DLGMODALFRAME`, not layered unless whitelisted, plus user rules (`komorebi/src/window.rs`, `window_is_eligible`). It listens for `SPI_SETWORKAREA` changes made by other tools.

### Flow Launcher (MIT)
`WH_KEYBOARD_LL` global hotkeys including a lone Win key (`Infrastructure/Hotkey/GlobalHotkey.cs`); icons via `IShellItemImageFactory` (`Infrastructure/Image/ThumbnailReader.cs`); Start Menu folders plus `PackageManager`.

### PowerToys (MIT)
Command Palette's dock is a conventional AppBar with `TaskbarCreated` re-registration (`Dock/DockWindow.xaml.cs`). Its Apps extension uses `PackageManager`. PowerToys Run was not examined.

### Lively (GPL-3.0)
Parents wallpaper windows into the desktop `WorkerW` and watches it with an event hook (`src/Lively/Lively/Core/WinDesktopCore.cs`). Relevant only if Monet draws on the desktop layer.

### Windhawk (GPL-3.0)
Global injection engine; see `ARCHITECTURE.md`. Listed to note that users may run taskbar and Start mods that change Explorer's windows. Monet should not depend on the taskbar's internal structure.

### Yadokari
**Not verified as a public project we can study.** A GitHub search found `Shizub/yadokari-beta-releases` ("Signed Yadokari private beta installers and update manifest (no source code)") and `Shizub/yadokari-pods` (GPL-3.0, an AirPods engine for Yadokari, C#). The author also publishes a Windows Dynamic Island overlay, so Yadokari may be a Windows desktop tool, but we saw no description that says so. Its features, stack and licence are unknown. Other repositories named "yadokari" are unrelated.

### Media integration candidates
Existence, licence and last push only.

| Repository | Licence | Status |
|---|---|---|
| pear-devs/pear-desktop | MIT | active, pushed 2026-12-25, TypeScript |
| ytmdesktop/ytmdesktop | **GPL-3.0** | active, 2026-12-24, TypeScript |
| ramsayleung/rspotify | MIT | active, 2026-12-21, Rust Spotify Web API client |
| librespot-org/librespot | MIT | active, 2026-11-07, Rust Spotify client library |
| FFSKit/desktop | unknown | not found (404) |
| marin-m/SongRec | **GPL-3.0** | active, 2026-12-25, Rust, Linux Shazam client |
| jaedb/Iris | Apache-2.0 | active, 2026-11-01, JavaScript |
| sigma67/ytmusicapi | MIT | active, 2026-12-25, Python, unofficial API |

Terms of service of the streaming providers were not checked.

## Rendering comparison

See docs/benchmarks.md.

## Unverified / could not find

- No behaviour in this document was run or tested by us.
- Whether masking with `0xE8` suppresses Start on build 26200.
- Whether a low-level hook really skips keys while its own process is in the foreground.
- Whether the own-window tray method catches every icon on current Windows 11.
- `UserNotificationListener` behaviour without package identity on build 26200.
- Whether `IQuietHoursSettings` still works on build 26200.
- What Seelen does when both its app and service are killed; only the guard DLL's self-detach and the service cleanup were read.
- YASB's default tray mode.
- Memory figures are users' reports from Seelen's issue tracker.
- `FFSKit/desktop`: 404.
- Yadokari: purpose and features.
- Multi-monitor and mixed-DPI handling was not surveyed.
- Jump lists, badges and `ITaskbarList3` progress were only glimpsed (`Seelen-UI: src/background/system_modules/jump_lists/`; `TaskbandHWND` messages in `src/hook_dll/src/lib.rs`).
