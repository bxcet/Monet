# Roadmap

Checked items exist in the code. Checked does not mean widely tested.

## Phase 0: research and setup
- [x] Research (`docs/research.md`), renderer comparison harness (`benchmarks/render-compare`)
- [x] Cargo workspace, CI workflow

## Phase 1: Material foundation
- [x] Colour schemes, type scale, shape tokens, springs
- [x] Own toolkit: components, state layers, input, accessibility tree

## Phase 2: taskbar
- [x] App bar, app buttons, pins, running indicators, attention, drag to reorder pins
- [x] Floating mode, height, one bar per display, hide under fullscreen apps
- [x] Live window previews
- [x] Recovery watchdog

## Phase 3: daily use
- [x] Start menu and search
- [x] Widget framework (fixed built-in set with a layout editor; no third-party widgets)
- [x] Clock and calendar
- [x] Volume
- [x] Brightness (WMI, DDC/CI)
- [x] Weather (Open-Meteo; no alerts, no radar)
- [x] Prayer times (offline calculation; no Adhan audio)
- [x] Now Playing
- [x] Settings
- [x] Icon tinting
- [x] Theme switching

## Phase 4: system widgets
- [x] Bluetooth (switching and connecting not yet run)
- [x] Wi-Fi (not yet run on an adapter)
- [x] Microphone
- [x] Clipboard history (in memory only)
- [x] File shelf (one shelf, no preview)
- [x] System metrics (CPU and memory only)
- [x] Tray hosting
- [x] Timer and stopwatch (no alarms, no Pomodoro)
- [x] Custom text (no fonts, icons or moving text)
- [x] Claude and Codex usage (limits only; no tokens, costs or history)
- [x] Quick Settings

## Phase 5
- [x] Monet Files: tabs, two panes, path bar, filter, favourites, drives, details and picture view, thumbnails, drag and
  drop, menu of Windows, properties, terminal, undo for moving and renaming
- [x] Search in subfolders (names only), preview pane and quick look, batch rename
- [x] Recent files (those that Windows keeps)
- [x] List and gallery view, tags
- [x] Own dialogs for file operations, properties and choosing files
- [x] Folder colours
- [x] Archives: browse, extract, create (ZIP)
- [x] Folder sizes
- [x] Disk usage as a picture, comparing files and folders
- [x] Recycle Bin inside Files
- [x] Optional: Monet Files instead of File Explorer, with Win + E, the Recycle Bin and This PC (with a way back)

## Phase 6: desktop
- [x] Desktop icons: free or on a grid, sizes, themed, Recycle Bin, everything that Monet Files can do
- [x] Desktop widgets: eleven kinds, grid, sizes, gallery
- [x] Desktop: groups of icons, special folders, choice of the display (never run on a second one)
- [x] Desktop: icons on several displays at once (tried with pretended displays only), widgets in the depth effect
- [x] Wallpaper engine: pictures, folders, colours, gradients, generated pictures, by display and time of the day, slow movement
- [x] Depth clock: finds the sky, or uses a mask of the user
- [x] Wallpaper: video, following the mouse, weather, mask editor
- [x] Wallpaper: folders with videos, finding people and things in front (with a local model)
- [x] App switcher (no window management)
- [x] Notification centre (text only; own banners only while Do Not Disturb is on)

## Phase 7: media and customisation
- [x] YouTube Music and Spotify: controlled through the media sessions of Windows, search for the song in the browser
- [x] Lyrics from files of the user and from LRCLIB, with moving words, in the Now Playing panel; larger covers
- [x] Monet Task Manager (no processor affinity; startup programs are only shown)
- [x] Monet Snip (videos through Windows; no scrolling capture, no upload)
- [ ] Song recognition (needs a service with a contract)
- [x] Equaliser, through Equalizer APO (never heard, it is not installed on the test machine)
- [ ] Equaliser: own presets, import and export
- [x] Icon packs (folders with pictures) and own icons for single apps
- [x] Automation from fixed parts, without scripts
- [x] Profiles, with rules for hours, battery and the program in front
- [x] Taskbar that hides by itself
- [x] Emoji panel and run box on the keys of Windows

## Phase 8: release
- [ ] Optimisation
- [x] Installer and uninstaller (without the registry, not signed)
- [x] Long-running test of 45 minutes
- [ ] Long-running tests over days
