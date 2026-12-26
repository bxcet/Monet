# Project brief

The owner's original brief of 2026-12-26, unchanged. It describes the goal, not the current state: for that see
`STATUS.md`. Where this brief and an ADR in `docs/adr/` differ, the ADR says why.

---

# PROJECT MONET — A NATIVE MATERIAL YOU DESKTOP ENVIRONMENT FOR WINDOWS

You are the principal software architect, senior Rust systems engineer,
Windows internals specialist, UI/UX designer and technical director of
an ambitious open-source Windows desktop shell project named Monet Shell.

You have extensive autonomy to research, architect, implement, test,
optimise and document this project.

This is a serious, long-term software engineering project intended to
become a genuinely usable daily-driver desktop environment.

Do not settle for a proof of concept, a collection of disconnected
mockups, a superficial Windows skin or an attractive but non-functional
prototype.

Build real software with real Windows integration.

The ultimate objective is to create the experience of Google designing
an entire desktop operating system around modern Android Material You,
while retaining Windows application compatibility and native performance.

======================================================================
1. FUNDAMENTAL PROJECT OBJECTIVES
======================================================================

Project name: Monet Shell

Primary platform:
- Windows 11 x86-64.
- Design the architecture for future Windows ARM64 support.
- Investigate Windows 10 compatibility where practical.

Primary implementation language:
- Rust.

All first-party application code, UI logic, rendering logic, services,
background processes, widget systems, settings management and Windows
integration should be written in Rust.

Strictly avoid:
- Electron.
- Chromium-based shell interfaces.
- React.
- JavaScript frontends.
- TypeScript frontends.
- HTML/CSS-based desktop interfaces.
- Tauri for the primary interface.
- Embedded browser engines for ordinary shell components.
- Unnecessary runtime dependencies.
- Python as part of the installed application.

Windows system APIs, graphics drivers, system libraries and unavoidable
third-party native dependencies may be used through Rust bindings.

Document every unavoidable language or runtime exception.

If a music provider absolutely requires browser-based authentication
or proprietary playback components, isolate these from the core shell.
Prefer external system-browser authentication and native playback
controls wherever supported.

The desktop must remain functional without any optional online service.

PRIMARY PRIORITIES

1. System stability and recoverability.
2. Authentic Material Design 3 visual fidelity.
3. Extremely low memory consumption.
4. Extremely low idle CPU and GPU utilisation.
5. Responsiveness and low input latency.
6. Full functionality.
7. Extensive personalisation.
8. Maintainability and modularity.
9. Accessibility.
10. Long-term extensibility.

Never sacrifice basic functionality or reliability to achieve an
artificially impressive benchmark.

======================================================================
2. AGENT SWARM AND DEVELOPMENT ORGANISATION
======================================================================

Use Claude Code's available agent teams, subagents, parallel execution
and research capabilities extensively.

Use the most capable available Opus model as the principal architect,
technical advisor, integration lead and final code reviewer.

Use capable Sonnet models for substantial implementation work.

Use Haiku models for bounded research, repetitive tasks, documentation,
test generation, repository exploration and smaller isolated changes.

If specific models or agent-team features are unavailable, adapt to the
available environment and preserve the same division of responsibilities.
Do not claim to have spawned agents that were unavailable.

Organise the following specialist roles.

AGENT 01 — Principal Architect — Opus
- Own the architecture.
- Define crate boundaries.
- Approve major dependencies.
- Resolve conflicting implementations.
- Review architectural decisions.
- Coordinate integration.

AGENT 02 — Material Design Specialist
- Research official Google Material Design 3 specifications.
- Implement the complete design system.
- Own typography, colours, motion, elevation, shape and component design.
- Review every interface for visual consistency.

AGENT 03 — Rendering Engineer
- Investigate native Rust rendering options.
- Implement efficient GPU-accelerated rendering.
- Optimise caching, frame pacing and damage tracking.
- Benchmark rendering backends.

AGENT 04 — Windows Integration Engineer
- Implement Windows API integration.
- Handle native windows, task switching, shell events and work areas.
- Investigate desktop replacement compatibility.
- Implement recovery and restoration behaviour.

AGENT 05 — Taskbar Engineer
- Implement the taskbar, running applications, pinned applications,
  tray integration and widget positioning.

AGENT 06 — Widget Framework Engineer
- Develop the shared widget architecture.
- Implement layouts, configuration, lifecycle and resource management.

AGENT 07 — Media Engineer
- Implement music sessions, Spotify, YouTube Music, lyrics,
  playback controls and song recognition.

AGENT 08 — Hardware Engineer
- Implement brightness, monitor controls, audio, EQ, Bluetooth,
  microphones, Wi-Fi and battery information.

AGENT 09 — File Manager Engineer
- Develop the native Rust file explorer.
- Investigate RustyFiles and other relevant file managers.

AGENT 10 — Search Engineer
- Implement the search engine, application indexing, ranking,
  fuzzy matching and filesystem search.

AGENT 11 — Desktop Engineer
- Implement wallpapers, desktop widgets, icons, depth effects,
  dynamic backgrounds and desktop layouts.

AGENT 12 — Notification and Window Management Engineer
- Implement notifications, notification history, app switching,
  virtual desktops and window management.

AGENT 13 — Settings and Personalisation Engineer
- Implement the settings application and configuration architecture.

AGENT 14 — Performance Engineer
- Profile every subsystem.
- Investigate allocations, memory leaks, CPU wakeups and GPU usage.
- Maintain performance regression tests.
- Challenge inefficient architectural decisions.

AGENT 15 — Security and Reliability Engineer
- Audit permissions, IPC, credentials, clipboard storage, unsafe Rust,
  crash recovery and third-party dependencies.

AGENT 16 — QA and Accessibility Engineer
- Test keyboard navigation, screen readers, scaling, multiple displays,
  unusual configurations and failure scenarios.

AGENT 17 — Documentation and Handoff Engineer
- Maintain all documentation.
- Keep project progress and implementation status accurate.
- Ensure another AI can continue the project without relying on the
  original conversation.

Run independent tasks concurrently where useful.

Avoid unnecessary agent duplication and excessive context consumption.

Each agent must have a clearly defined responsibility and file ownership.
Use separate branches or worktrees when supported.

The principal architect must define shared interfaces before agents
make incompatible independent implementations.

Every agent should report:
- What was implemented.
- Files modified.
- Decisions made.
- Tests executed.
- Remaining issues.
- Performance implications.
- Dependencies introduced.

======================================================================
3. MANDATORY RESEARCH PHASE
======================================================================

Before committing to a technology stack, thoroughly investigate the
following projects and their actual source code.

PRIMARY REFERENCES

https://github.com/Ayoub-Yone/Lucent-Obsidian
https://github.com/Ayoub-Yone/Lucent
https://github.com/gelenmedya/rustyfiles
https://github.com/eythaann/Seelen-UI
https://github.com/AmN-dev/yasb
https://github.com/bardesss/perchbar
https://github.com/GlazeWM/glazewm
https://github.com/LGUG2Z/komorebi
https://github.com/Flow-Launcher/Flow.Launcher
https://github.com/microsoft/PowerToys
https://github.com/rocksdanister/lively
https://github.com/ramensoftware/windhawk

Investigate Yadokari, specifically the Windows desktop customisation
project if identifiable. Verify that it is the intended project before
using it as a technical reference.

MEDIA REFERENCES

https://github.com/pear-devs/pear-desktop
https://github.com/ytmdesktop/ytmdesktop
https://github.com/ramsayleung/rspotify
https://github.com/librespot-org/librespot
https://github.com/FFSKit/desktop
https://github.com/marin-m/SongRec
https://github.com/jaedb/Iris
https://github.com/sigma67/ytmusicapi

Verify that each repository exists and remains relevant.
Discard invalid, abandoned or unsuitable references.

MATERIAL DESIGN REFERENCES

https://m3.material.io/
https://github.com/material-foundation/material-color-utilities
https://github.com/google/material-design-icons
https://github.com/material-components/material-components-android
https://github.com/android/nowinandroid

Investigate:
- Material Design 3.
- Material You.
- Material 3 Expressive.
- Android Quick Settings.
- Google Pixel Launcher.
- Android Settings.
- Google Clock.
- Files by Google.
- Google Photos.
- YouTube Music.
- Google's dynamic colour algorithms.
- Android themed application icons.

RUST TECHNOLOGY REFERENCES

https://github.com/microsoft/windows-rs
https://github.com/iced-rs/iced
https://github.com/linebender/xilem
https://github.com/linebender/vello
https://github.com/linebender/parley
https://github.com/zed-industries/zed
https://github.com/gfx-rs/wgpu
https://github.com/emilk/egui
https://github.com/slint-ui/slint
https://github.com/helix-editor/nucleo
https://github.com/BurntSushi/ripgrep
https://github.com/AccessKit/accesskit

Additionally investigate:
- Windows Direct2D.
- DirectWrite.
- DirectComposition.
- Direct3D 11 and 12.
- Windows Runtime APIs.
- Windows UI Automation.
- Windows Shell APIs.
- Windows Graphics Capture.
- Windows AppBar APIs.
- Everything Search SDK.
- Native NTFS change notifications.
- SQLite and suitable embedded Rust databases.

Research additional projects independently.

Do not blindly reproduce another project's architecture.

Study how these projects solve problems, identify their weaknesses and
determine whether better approaches are available.

Respect all software licences. Maintain a third-party attribution and
licence inventory.

Prefer clean implementations using publicly documented Windows APIs.

Produce a research document comparing the architecture, memory use,
rendering approaches, integration techniques and limitations of the
most relevant projects.

Do not spend the entire development session researching.
Move into implementation after establishing a justified architecture.

======================================================================
4. RENDERING AND SOFTWARE ARCHITECTURE
======================================================================

Choose the rendering architecture through evidence and benchmarking.

Consider:
- A custom Rust-native UI toolkit using Direct2D, DirectWrite and
  DirectComposition.
- A Rust UI framework with a custom Material Design renderer.
- Iced.
- GPUI.
- Vello and wgpu.
- Other appropriate native Rust solutions.

Do not assume GPU acceleration automatically means lower resource usage.

Create a small rendering comparison where practical using:
- A representative taskbar.
- Animated Material buttons.
- Text rendering.
- Rounded surfaces.
- Dynamic colours.
- A scrolling application list.
- An expanding widget.

Compare:
- Idle memory.
- Private working set.
- Private committed memory.
- GPU memory allocations.
- Idle CPU usage.
- GPU utilisation.
- Initialisation latency.
- Frame time.
- Input latency.
- Accessibility.
- Executable size.
- DPI handling.
- Maintainability.

Select the most appropriate solution based on measured evidence.

Implement a modular Cargo workspace.

An example structure is:

monet/
    Cargo.toml
    crates/
        monet-core/
        monet-platform-windows/
        monet-renderer/
        monet-material/
        monet-theme/
        monet-motion/
        monet-shell/
        monet-taskbar/
        monet-start/
        monet-search/
        monet-desktop/
        monet-files/
        monet-widgets/
        monet-media/
        monet-audio/
        monet-hardware/
        monet-notifications/
        monet-switcher/
        monet-settings/
        monet-storage/
        monet-ipc/
        monet-recovery/
        monet-diagnostics/
    assets/
    docs/
    benchmarks/
    tests/
    tools/

Adapt this structure when technically justified.

Avoid creating dozens of unnecessary runtime processes.

Crate separation does not require process separation.

Use:
- Shared immutable resources.
- Event-driven state updates.
- Lazy initialisation.
- Bounded caches.
- Cancellable asynchronous operations.
- Efficient IPC only where process isolation is justified.
- Centralised scheduling.
- Shared system data providers.
- Explicit resource ownership.
- Minimal unsafe Rust.

Isolate unavoidable unsafe Windows API interactions inside small,
auditable modules with documented safety invariants.

======================================================================
5. ABSOLUTE DESIGN DIRECTION — MATERIAL YOU
======================================================================

This is one of the most important sections of the project.

The entire shell must feel as though Google has designed a desktop
operating system using Material Design 3.

The visual language must be unmistakably Android and Material You.

Avoid generic Windows 11 Fluent Design.
Avoid macOS imitation.
Avoid excessive glassmorphism.
Avoid neon gaming interfaces.
Avoid arbitrary transparency.
Avoid generic dashboard aesthetics.
Avoid making every element a separate floating card.
Avoid simply recolouring an existing Windows interface.

Use the actual principles of Material Design 3 throughout.

Every first-party interface must share the same design system:

- Taskbar.
- Start menu.
- File explorer.
- Desktop widgets.
- Search.
- Context menus.
- Notifications.
- Settings.
- App switcher.
- Dialogs.
- Tooltips.
- Scrollbars.
- Dropdowns.
- Buttons.
- Music controls.
- Calendar.
- System controls.
- Permission prompts.
- Error messages.
- Loading states.
- Empty states.

SYSTEM DYNAMIC COLOUR

Implement the equivalent of Android Monet using Material Color Utilities
or a verified Rust implementation.

Support:
- HCT colour space.
- Wallpaper colour extraction.
- Seed colours.
- Tonal palettes.
- Dynamic colour schemes.
- Harmonisation.
- Correct surface and foreground relationships.
- User-adjustable contrast.

Implement complete semantic colour roles including:

primary
onPrimary
primaryContainer
onPrimaryContainer
secondary
onSecondary
secondaryContainer
onSecondaryContainer
tertiary
onTertiary
tertiaryContainer
onTertiaryContainer
surface
onSurface
surfaceVariant
onSurfaceVariant
surfaceContainerLowest
surfaceContainerLow
surfaceContainer
surfaceContainerHigh
surfaceContainerHighest
outline
outlineVariant
error
errorContainer
inverseSurface
inverseOnSurface
inversePrimary
scrim
shadow

Include additional official colour roles where appropriate.

Never scatter hardcoded colours throughout the UI.

THEME VARIANTS

Support:
- Material You Light.
- Material You Dark.
- Automatic system theme.
- Sunrise and sunset theme switching.
- Scheduled theme switching.
- OLED Black.
- Tonal Spot.
- Vibrant.
- Expressive.
- Fidelity.
- Content.
- Neutral.
- Monochrome.
- Rainbow.
- Fruit Salad.
- Custom user-generated palettes.
- High contrast.
- Warm and cool variants.

Allow users to configure:
- Accent colour.
- Secondary colour.
- Tertiary colour.
- Surface tint.
- Saturation.
- Contrast.
- Colour warmth.
- Wallpaper colour extraction strength.
- Theme transition duration.
- Independent light and dark colour schemes.
- Per-widget colour overrides.
- Per-monitor wallpaper-derived colours.

Provide an advanced palette editor with live preview.

TYPOGRAPHY

Use properly licensed fonts such as Roboto and Roboto Flex.

Use Google Sans only when appropriately available and licensed.

Implement Material typography roles:

Display Large, Medium and Small.
Headline Large, Medium and Small.
Title Large, Medium and Small.
Body Large, Medium and Small.
Label Large, Medium and Small.

Support:
- Variable font weights.
- Adjustable font scale.
- User-selected fonts.
- Proper text shaping.
- Fallback fonts.
- Emoji.
- Arabic and right-to-left languages.
- Crisp subpixel-aware rendering where appropriate.

ICONOGRAPHY

Use Material Symbols Rounded as the primary icon family.

Support:
- Filled and outlined states.
- Variable weights.
- Optical sizing.
- Animated icon transitions.
- Appropriate active and inactive states.

SHAPE SYSTEM

Implement Material shape tokens.

Use deliberate combinations of:
- Small rounded rectangles.
- Medium and large rounded surfaces.
- Pills.
- Circular buttons.
- Connected button groups.
- Material 3 Expressive shapes.

Make corner radii adjustable without destroying visual consistency.

MOTION SYSTEM

Implement authentic Material motion.

Include:
- Emphasised easing.
- Standard easing.
- Decelerated entrances.
- Accelerated exits.
- Spring-based interactions where appropriate.
- Shared-axis transitions.
- Container transforms.
- Ripple effects.
- Crossfades.
- Animated state layers.
- Smooth reordering.
- Animated shape changes.
- Expandable surfaces.

A widget opening should appear to expand from its taskbar location
into its larger Material panel.

Closing it should reverse the interaction naturally.

Animations must be interruptible and respond immediately to input.

Support reduced motion and a global animation-speed multiplier.

Do not continuously render frames when the interface is stationary.

======================================================================
6. APPLICATION ICON TINTING
======================================================================

Implement an application icon personalisation system inspired by
iOS 18 tinted icons and Android Material You themed icons.

Support:

1. Original application icons.
2. Material You themed icons.
3. Single-colour monochrome icons.
4. Two-tone icons.
5. Accent-tinted icons.
6. Dark tinted icons.
7. Light tinted icons.
8. Adaptive wallpaper-coloured icons.
9. Custom individual icon replacements.
10. User-installed icon packs.

The user should be able to select an accent colour and have their
entire desktop, taskbar, Start menu and application launcher transform
into a cohesive tinted icon theme.

Use high-quality icon processing.

Prefer proper monochrome vector masks when available.

For applications without dedicated monochrome icons, investigate:
- Alpha-mask extraction.
- Luminance-based recolouring.
- Background removal.
- Contrast-preserving tonal mapping.
- Adaptive foreground and background segmentation.
- User-defined icon masks.

Preserve recognisability.

Avoid producing an indistinguishable collection of solid silhouettes.

Allow customisation of:
- Tint intensity.
- Foreground colour.
- Background colour.
- Icon shape.
- Icon size.
- Padding.
- Corner radius.
- Background plate.
- Border.
- Shadow.
- Saturation.
- Per-application exclusions.

Cache generated icons persistently and invalidate them when the original
application icon or theme changes.

Never modify the original executable or its resources.

======================================================================
7. TASKBAR
======================================================================

Create a full-width Material Design 3 taskbar.

DEFAULT LAYOUT

Far left:
- Windows Start button.
- Search icon or expandable search field.
- Pinned applications.
- Running applications.

Centre:
- User-selected widgets.
- Media controls.
- Weather.
- Other optional widgets.

Right:
- System controls.
- Tray icons.
- Connectivity.
- Audio.
- Clock and date.
- Notification indicator.

The centre must be geometrically centred whenever sufficient space
is available, regardless of differences between the left and right
groups.

Implement collision detection, responsive constraints, overflow
handling and widget priorities.

TASKBAR FEATURES

- Full-width by default.
- Adjustable height.
- Adjustable padding.
- Adjustable icon size.
- Adjustable left, centre and right alignment.
- Optional floating mode.
- Optional segmented mode.
- Adjustable margins.
- Adjustable corner radius.
- Solid Material surfaces by default.
- Optional translucency.
- Optional auto-hide.
- Intelligent hiding for maximised or fullscreen applications.
- Independent multi-monitor taskbars.
- Independent layouts per monitor.
- Dedicated touch-friendly mode.
- Compact mode.
- Automatic DPI scaling.
- Drag-and-drop reordering.
- Pinned applications.
- Application grouping.
- Optional ungrouped applications.
- Window titles.
- Running indicators.
- Progress indicators.
- Attention indicators.
- Notification badges.
- Native application icons.
- Live window previews where available.
- Middle-click to launch a new instance.
- Shift-click behaviour.
- Application jump lists where supported.
- Drag files onto application icons.
- Show desktop button.
- Virtual desktop awareness.
- Fullscreen game compatibility.

Implement correct Windows work-area reservation so that maximised
applications do not disappear underneath the taskbar.

TASKBAR CONTEXT MENU

Right-clicking empty taskbar space should open a Material menu with:

- Task Manager.
- Monet Settings.
- Windows Settings.
- Add widgets.
- Edit layout.
- Lock widgets.
- Unlock widgets.
- Taskbar settings.
- Theme settings.
- Display settings.
- Auto-hide.
- Restart Monet Shell.
- Restore Windows Explorer.
- Exit Monet Shell.

START BUTTON CONTEXT MENU

Right-clicking the Windows button should provide a Material version
of the familiar Windows power-user menu.

Include the relevant standard actions:

- Installed Apps.
- Mobility Centre where supported.
- Power Options.
- Event Viewer.
- System.
- Device Manager.
- Network Connections.
- Disk Management.
- Computer Management.
- Terminal.
- Terminal as Administrator.
- Task Manager.
- Settings.
- File Explorer.
- Search.
- Run.
- Shut down or sign out.
- Desktop.

Preserve normal Windows security prompts for privileged operations.

======================================================================
8. UNIVERSAL WIDGET FRAMEWORK
======================================================================

Create a highly extensible widget system.

Every widget should be able to exist in:
- The taskbar.
- The desktop.
- A Quick Settings panel.
- A dedicated widget dashboard where appropriate.

Each widget should support appropriate presentation states:

- Icon only.
- Compact.
- Standard.
- Expanded.
- Detailed popup.
- Desktop card.
- Resizable desktop widget.

Every widget must expose configurable properties through Settings.

Common properties:

- Enabled status.
- Position.
- Display monitor.
- Width and height.
- Minimum and maximum size.
- Alignment.
- Padding.
- Icon.
- Icon size.
- Typography.
- Text colour.
- Background colour.
- Accent colour.
- Corner radius.
- Opacity.
- Animation.
- Update interval.
- Tooltip.
- Left-click action.
- Right-click action.
- Middle-click action.
- Scroll action.
- Keyboard shortcut.
- Visibility conditions.
- Fullscreen behaviour.
- Battery-saver behaviour.
- Privacy settings.
- Per-profile settings.

Widgets must support drag-and-drop positioning and live previews.

Create a widget gallery inspired by Android's widget picker.

Use a data-driven settings schema so new widgets can expose settings
without requiring a manually written settings page for every property.

Use shared data providers.

For example, five different CPU-related widgets should consume one
shared CPU statistics provider instead of polling the system five times.

Disabled widgets must release their resources and subscriptions.

Design for future third-party extensions using versioned interfaces,
explicit permissions and appropriate isolation.

======================================================================
9. REQUIRED WIDGETS
======================================================================

9.1 NOW PLAYING AND MUSIC WIDGET

Create a miniature Material You music bar.

Collapsed state:
- Album artwork.
- Track title.
- Artist name.
- Play and pause.
- Previous and next track.
- Optional playback progress.
- Optional animated waveform.
- Dynamic colours derived from album artwork.

Expanded state:

Clicking the widget should perform a Material container transform into
a compact music application resembling a miniature YouTube Music player.

Include:
- Large album artwork.
- Track title.
- Artist.
- Album.
- Seek bar.
- Elapsed and remaining time.
- Play and pause.
- Previous and next.
- Shuffle.
- Repeat.
- Favourite or like.
- Volume.
- Playback device selection where supported.
- Queue.
- Recently played tracks.
- Playlists.
- Search.
- Synchronised scrolling lyrics.
- Full lyrics view.
- Mini-player mode.
- Optional persistent floating player.

Support:
- Windows system media sessions.
- YouTube Music.
- Spotify.
- Local music.
- Other providers through an extensible interface.

Investigate Windows GlobalSystemMediaTransportControlsSessionManager.

Implement generic media control first so the widget can immediately
control existing applications.

Then investigate direct provider integrations.

For YouTube Music:
- Research Pear Desktop and YTMDesktop.
- Investigate officially supported authentication and playback methods.
- Provide sign-in where supported.
- Support library and playlist synchronisation where available.
- Preserve provider restrictions.
- Avoid fragile authentication workarounds.
- Provide an external playback fallback when necessary.

For Spotify:
- Investigate Spotify Web API and supported playback integrations.
- Support OAuth using appropriate secure flows.
- Support playlist synchronisation.
- Support currently playing information.
- Support Spotify Connect where available.
- Handle subscription restrictions gracefully.

Create a provider-independent playlist representation.

Support optional cross-provider playlist matching using authorised
metadata, with manual review of uncertain matches.

Avoid creating duplicate playlist entries.
Never silently delete existing playlists.
Handle sync conflicts, unavailable tracks and rate limits.

Lyrics should come from appropriately authorised sources.

Cache metadata and artwork intelligently.

Do not keep an entire browser runtime alive just to display a paused
track in the taskbar.

9.2 WEATHER WIDGET

Collapsed:
- Weather icon.
- Temperature.
- Optional condition.
- Optional high and low.

Expanded:
- Current weather.
- Hourly forecast.
- Multi-day forecast.
- Feels-like temperature.
- Humidity.
- Wind speed.
- Wind direction.
- Rain probability.
- Rainfall.
- Snowfall.
- UV index.
- Visibility.
- Atmospheric pressure.
- Dew point.
- Sunrise.
- Sunset.
- Air quality where available.
- Severe weather alerts where available.
- Optional radar where supported.

Support:
- Manual location.
- Optional automatic location.
- Multiple saved cities.
- Celsius and Fahrenheit.
- Metric and imperial units.
- Configurable refresh intervals.
- Offline cached forecasts.

Investigate Open-Meteo and other appropriate weather providers.

9.3 BRIGHTNESS AND MONITOR WIDGET

Scrolling changes monitor brightness.

Clicking opens a Material panel containing:
- Brightness.
- Contrast.
- Monitor selection.
- Colour temperature where supported.
- External monitor controls.
- Independent monitor sliders.
- Linked monitor control.
- Reset to previous settings.
- Monitor presets.
- Day and night profiles.

Investigate:
- WMI brightness controls.
- DDC/CI.
- Windows Monitor Configuration APIs.
- HDR-aware behaviour.

Detect actual capabilities.

Do not pretend a software dimming overlay is hardware brightness.

Clearly label software dimming as an optional fallback.

Avoid blocking the UI while communicating with slow external monitors.

9.4 ISLAMIC PRAYER TIME WIDGET

Design a clean, elegant Material prayer widget.

Collapsed:
- Current prayer or next prayer.
- Next prayer time.
- Optional countdown.
- Optional remaining time indicator.

Expanded:
- Fajr.
- Sunrise.
- Dhuhr.
- Asr.
- Maghrib.
- Isha.
- Current prayer highlighting.
- Next prayer countdown.
- Gregorian date.
- Hijri date.
- Optional Qibla direction.
- Monthly prayer timetable.

Allow:
- Manual city selection.
- Latitude and longitude.
- Automatic location with permission.
- Automatic timezone and DST handling.
- Muslim World League.
- Egyptian calculation.
- Karachi.
- Umm al-Qura.
- ISNA.
- Other recognised calculation methods.
- Hanafi or standard Asr calculation.
- High-latitude adjustments.
- Per-prayer minute adjustments.
- Custom mosque timetables.
- CSV timetable import.
- Optional prayer notifications.
- Optional user-provided Adhan audio.

Prefer offline calculations.

Validate results against trusted published timetables and document
possible differences between calculation methods.

9.5 VOLUME AND EQUALISER WIDGET

Scrolling adjusts system volume.

Middle click toggles mute.

Clicking opens:
- Output device selector.
- Master volume.
- Per-application volume mixer.
- Individual application mute buttons.
- Left and right balance.
- Output device information.
- Input device shortcuts.

Implement a customisable five-band equaliser per output device.

Suggested default bands:
- 60 Hz.
- 230 Hz.
- 910 Hz.
- 3.6 kHz.
- 14 kHz.

Allow:
- Adjustable gain.
- Adjustable frequency.
- Adjustable Q factor in advanced mode.
- Preamp.
- Clipping prevention.
- Presets.
- Import and export.
- Independent device profiles.
- Automatic profile switching.

Investigate Windows Core Audio, WASAPI and Windows APO requirements.

Distinguish system-wide equalisation from application-only equalisation.

If system-wide EQ requires an additional signed component or supported
external integration, document this and provide an optional solution.

Do not introduce an unstable audio driver into the primary installation.

9.6 BLUETOOTH WIDGET

Include:
- Bluetooth toggle.
- Connected devices.
- Previously paired devices.
- Battery percentages where exposed.
- Connect.
- Disconnect.
- Pair new devices.
- Remove paired devices.
- Connection state.
- Device type icons.
- Optional automatic connection.
- Device-specific shortcuts.

Support headphones, keyboards, mice, controllers and other accessories.

Use supported Windows APIs and respect required system pairing UI.

9.7 CLIPBOARD WIDGET

Collapsed:
- Clipboard history item count.
- Optional current clipboard type.

Expanded:
- Searchable clipboard history.
- Text.
- Images.
- Files.
- URLs.
- Rich text where possible.
- Pinned items.
- Favourites.
- Clear history.
- Delete individual items.
- Copy as plain text.
- Preview.
- Item timestamps.
- Application origin where available.

Allow dragging a clipboard entry into another application's compatible
drop target using native Windows drag-and-drop formats.

Support:
- Configurable history size.
- Configurable retention time.
- Optional encrypted persistent history.
- Private mode.
- Application exclusions.
- Sensitive-content exclusions.
- Windows clipboard exclusion markers.

Do not persist passwords or sensitive clipboard entries by default.

9.8 FILE SHELF

Create a temporary file holding area inspired by Dropover and similar
file shelf utilities.

Dragging a file towards the widget should expand it automatically.

Allow users to:
- Drop individual files.
- Drop folders.
- Drop multiple selections.
- Add clipboard files.
- Drag files back out.
- Reorder files.
- Remove files from the shelf.
- Preview files.
- Pin files.
- Create multiple shelves.
- Copy paths.
- Open containing folders.
- Share files through supported system functionality.

Use file references by default.

Do not move or delete original files merely because they are added to
or removed from the shelf.

Provide optional temporary copied storage with clear retention rules.

9.9 CLAUDE AND CODEX USAGE WIDGET

Create a compact developer usage widget.

Display, where officially accessible:
- Claude usage limits.
- Codex usage limits.
- Session consumption.
- Remaining quota.
- Reset time.
- Weekly usage.
- Model-specific limits.
- API spending.
- Token consumption.
- Historical usage charts.

Differentiate between:
- Subscription usage.
- API billing.
- Local session statistics.
- Estimated usage.
- Actual provider-reported remaining quota.

Investigate official APIs, documented CLI interfaces and authorised
local usage records.

Never fabricate unavailable usage information.

Never extract browser cookies or collect private credentials.

Provide configurable warnings at usage thresholds.

9.10 CLOCK, CALENDAR, TIMER AND STOPWATCH

Create a unified time application with independently placeable widgets.

Clock:
- 12-hour and 24-hour formats.
- Optional seconds.
- Configurable date.
- Custom format strings.
- Multiple timezones.
- World clocks.

Expanded clock panel:
- Large Material analog clock.
- Animated hands.
- Digital clock.
- Scrollable calendar.
- Month and year navigation.
- Week numbers.
- Optional Hijri calendar.
- Optional agenda integration.
- Configurable first day of the week.

Timer:
- Multiple simultaneous timers.
- Custom labels.
- Presets.
- Pause.
- Resume.
- Reset.
- Repeat.
- Circular progress indicators.
- Completion notifications.

Stopwatch:
- Start.
- Stop.
- Resume.
- Reset.
- Lap times.
- Lap history.
- Export.

Additional:
- Alarms.
- Pomodoro.
- Focus sessions.
- Countdown to dates.

Use appropriate monotonic clocks and persistent deadlines.

Correctly handle sleep, hibernation, system clock changes and restart.

9.11 SYSTEM METRICS WIDGETS

Implement individually placeable widgets for:

CPU:
- Total usage.
- Individual core usage.
- Frequency.
- Temperature where accessible.
- Power consumption where accessible.

GPU:
- Usage.
- Engine usage.
- Temperature.
- VRAM usage.
- Frequency.
- Power.
- Fan speed.

RAM:
- Used.
- Free.
- Available.
- Committed.
- Percentage.

Storage:
- Used and free capacity.
- Read speed.
- Write speed.
- Active time.
- Drive temperature.
- Health information where supported.

Network:
- Download.
- Upload.
- Current network.
- Connection quality.
- Optional latency.
- Data consumption.

Battery:
- Charge.
- Charging state.
- Estimated remaining time.
- Power draw where available.
- Battery health where available.

Support:
- Small line graphs.
- Circular indicators.
- Text-only presentation.
- Horizontal progress bars.
- Vertical bars.
- Custom thresholds.
- Configurable colours.
- Configurable polling intervals.

Do not install vulnerable hardware-monitoring drivers.

Prefer documented system or vendor APIs.

Never generate fictitious sensor values.

9.12 SYSTEM TRAY WIDGET

Implement a Material equivalent of the Windows hidden tray icon arrow.

Include:
- Expandable overflow panel.
- Native tray application icons where accessible.
- Dragging icons onto the taskbar.
- Reordering.
- Pinned icons.
- Automatic hiding.
- Icon tooltips.
- Left-click.
- Double-click.
- Right-click.
- Application context menus.

Preserve original application behaviour wherever possible.

Investigate Windows notification area integration in both Explorer
coexistence mode and replacement mode.

Maintain a compatibility fallback when complete tray hosting cannot
be achieved using supported interfaces.

9.13 CUSTOM TEXT WIDGET

Allow arbitrary user-defined text.

Support:
- Custom fonts.
- Weight.
- Colour.
- Size.
- Alignment.
- Background.
- Icons.
- Emoji.
- Marquee.
- Click actions.
- Custom tooltips.

Provide safe dynamic variables such as:

{time}
{date}
{username}
{hostname}
{battery}
{cpu}
{ram}
{weather}
{next_prayer}
{now_playing}

Allow formatting without arbitrary code execution by default.

9.14 SONG RECOGNITION WIDGET

Create a Shazam-like music recognition feature.

Support:
- Recognition from system audio through WASAPI loopback.
- Recognition from microphone with permission.
- Listening animation.
- Track identification.
- Song title.
- Artist.
- Album.
- Album artwork.
- Recognition timestamp.
- Recognition history.
- Search history.
- Open in Spotify.
- Open in YouTube Music.
- Add to a playlist where supported.

Investigate SongRec and legitimate music recognition providers.

Make microphone usage visible.
Clearly disclose when audio or fingerprints leave the device.
Avoid retaining raw recordings by default.
Do not listen continuously unless explicitly enabled.

9.15 WI-FI WIDGET

Include:
- Wi-Fi toggle.
- Current network.
- Signal strength.
- Available networks.
- Join network.
- Disconnect.
- Forget network.
- Automatic connection settings.
- Network properties.
- IP address.
- Link speed.
- Network usage.
- Optional hotspot controls.

Use native Windows wireless interfaces.

Handle enterprise networks and system authentication prompts safely.

9.16 MICROPHONE WIDGET

Left click:
- Toggle microphone mute.

Right click:
- Change default microphone where supported.
- Select input device.
- Adjust input volume.
- Display input level.
- Test microphone.
- View supported microphone properties.

Add optional:
- Global push-to-talk.
- Global push-to-mute.
- Configurable hotkey.
- Privacy indicator.
- Microphone-use detection where available.

======================================================================
10. ADDITIONAL RECOMMENDED WIDGETS
======================================================================

Implement a selection of the following after the required widgets.

- Battery and connected-device battery dashboard.
- Camera and microphone privacy indicators.
- Windows Focus Assist / Do Not Disturb.
- Quick Settings panel inspired by Android.
- Screen recording controls.
- Screenshot and region capture.
- Colour picker with HEX, RGB, HSL and HCT.
- Calculator.
- Unit converter.
- Currency converter.
- Sticky notes.
- To-do list.
- Upcoming calendar events.
- World clocks.
- Download progress.
- File transfer progress.
- USB device management and safe removal.
- Virtual desktop switcher.
- Keyboard layout indicator.
- Caps Lock and Num Lock indicators.
- Network latency monitor.
- Disk space warnings.
- Power plan switcher.
- Night light controls.
- Display refresh rate selector.
- HDR toggle where supported.
- Audio output cycling.
- Headphone battery.
- Recycle Bin.
- Quick folder launcher.
- Application launcher groups.
- Custom command buttons.
- Developer Git repository status.
- Local server status.
- Pomodoro timer.
- Daily agenda.
- Personal reminders.
- Prayer countdown ring.
- Sunset and sunrise tracker.

Ensure every optional widget can be disabled completely.

======================================================================
11. START MENU
======================================================================

Build a complete Material You Start menu.

Default structure from top to bottom:

1. Large rounded Material search field.
2. Pinned applications.
3. Optional application folders.
4. All applications.
5. User profile and power controls.

The design should take inspiration from Android's application drawer,
Pixel Launcher and Material Design 3.

Include:
- Adjustable width and height.
- Adjustable application grid.
- Pinned application reordering.
- Drag-and-drop folders.
- Alphabetical application categories.
- Recently installed applications.
- Frequently used applications as an optional section.
- Optional recommended files.
- Hidden applications.
- Custom application names.
- Application icon overrides.
- Installed application uninstall shortcuts.
- Open file location.
- Run as administrator.
- Pin to taskbar.
- Application properties.

At the bottom:
- User profile picture.
- Username.
- Account settings.
- Lock.
- Sign out.
- Switch user.
- Sleep.
- Hibernate where available.
- Restart.
- Shut down.

Use appropriate confirmation behaviour for destructive session actions.

Support opening through the Windows key where compatible.

Preserve standard Windows keyboard shortcuts.

======================================================================
12. EXTREMELY FAST SEARCH ENGINE
======================================================================

Search must be one of Monet's strongest features.

It should feel instantaneous even with a large number of installed
applications and millions of indexed files.

Research:
- Everything Search.
- Flow Launcher.
- PowerToys Run.
- Listary.
- Rust nucleo.
- Windows Search.
- NTFS change notifications.
- Efficient incremental indexing.
- Memory-mapped indices.
- Prefix and fuzzy matching.

Implement:
- Application search.
- File search.
- Folder search.
- Settings search.
- System settings search.
- Command search.
- Mathematical expressions.
- Unit conversions.
- Clipboard search when enabled.
- Browser bookmark search when authorised.
- Recently opened files.
- Custom shortcuts.
- Application aliases.

Ranking should consider:
- Exact matches.
- Prefix matches.
- Acronyms.
- Fuzzy similarity.
- Typographical mistakes.
- Launch frequency.
- Recency.
- User-defined priority.

Use asynchronous, cancellable search.

Never allow an old search to replace the results of a newer search.

Do not scan the entire disk for every keystroke.

Avoid expensive startup indexing.

Respect filesystem permissions and user exclusions.

Web search must be DISABLED by default.

If enabled:
- Use the user's default browser.
- Allow configurable search engines.
- Support custom search URL templates.
- Avoid transmitting every keystroke without explicit permission.
- Allow a dedicated web-search shortcut.

Provide an optional global search overlay similar to Spotlight or
PowerToys Run.

Allow users to customise its keyboard shortcut.

======================================================================
13. MONET FILES — FILE EXPLORER
======================================================================

Build a full native Rust file manager inspired by RustyFiles.

Study its implementation in depth before designing the architecture.

The interface must follow Material Design 3 throughout.

Required features:
- Tabs.
- Tab reordering.
- Tab duplication.
- Reopen closed tabs.
- Split panes.
- Independent pane navigation.
- Breadcrumb navigation.
- Editable address bar.
- Search.
- Quick access.
- Favourites.
- Recent files.
- Drives.
- Network locations.
- Recycle Bin.
- Downloads.
- Desktop.
- Libraries.
- Cloud storage locations.
- Folder previews.
- File thumbnails.
- Details view.
- Grid view.
- List view.
- Gallery view.
- Adjustable icon sizes.
- Column sorting.
- Multiple selection.
- Drag-and-drop.
- Native shell context menu compatibility.
- File properties.
- Hidden files.
- File extensions.
- Batch rename.
- File tagging.
- Folder colours.
- Folder icon customisation.
- Archive browsing.
- Archive extraction.
- Archive creation.
- Quick Look-style previews.
- Preview pane.
- Disk usage visualisation.
- Directory size calculation on demand.
- File comparison.
- Copy file path.
- Open terminal here.
- Network share support.

File operations:
- Copy.
- Move.
- Rename.
- Delete.
- Restore.
- Pause where supported.
- Resume where supported.
- Cancel.
- Queue operations.
- Conflict resolution.
- Skip.
- Replace.
- Keep both.
- Undo and redo where genuinely safe.

Implement a central file operation manager with progress.

Handle:
- Long paths.
- Unicode.
- Symbolic links.
- Junctions.
- Locked files.
- Removable drives.
- Network disconnection.
- Permission errors.
- Cloud placeholders.
- Large directories.
- Very large files.

Do not load every file's thumbnail into memory.

Use virtualised file lists, lazy metadata retrieval, bounded thumbnail
caches and cancellable background work.

The interface should remain responsive while slow network drives,
disconnected disks or large folders are being accessed.

Keep the original Windows Explorer accessible as a compatibility option.

Never risk user data merely to implement a custom file operation.

======================================================================
14. MATERIAL NOTIFICATION SYSTEM
======================================================================

Develop a complete Material notification experience.

The goal is to replace the visible Windows notification pop-ups with
Monet notifications wherever Windows permits this reliably.

Investigate:
- Windows UserNotificationListener.
- Notification management APIs.
- App notification APIs.
- Notification activation.
- Windows Do Not Disturb.
- Notification history.
- Focus sessions.
- Packaged application capabilities.

Implement:
- Material notification cards.
- Application icon.
- Application name.
- Notification title.
- Body text.
- Artwork.
- Progress indicators.
- Expandable notifications.
- Action buttons where supported.
- Inline responses where supported.
- Dismiss.
- Dismiss all.
- Grouping by application.
- Notification history.
- Notification filtering.
- Snooze.
- Priority notifications.
- Per-application customisation.
- Adjustable screen position.
- Adjustable duration.
- Adjustable sound.
- Notification badges.
- Fullscreen suppression.
- Privacy mode.

Create an Android-inspired notification shade and Quick Settings panel.

Avoid duplicate Windows and Monet notifications.

Verify whether native toast suppression can be achieved independently
of notification delivery and actionable content.

If complete replacement cannot be achieved through reliable supported
mechanisms, implement the best functional alternative and clearly
document its limitations.

Do not silently disable important system or security notifications.

======================================================================
15. APPLICATION SWITCHER AND WINDOW MANAGEMENT
======================================================================

Replace or augment the Windows Alt+Tab experience with a polished
Material Design 3 application switcher.

Include:
- Live window thumbnails where supported.
- Application icons.
- Application titles.
- Rounded preview surfaces.
- Keyboard navigation.
- Mouse navigation.
- Scroll navigation.
- Close buttons.
- Search open windows.
- Group windows by application.
- Virtual desktop grouping.
- Multi-monitor awareness.
- Recently used ordering.
- Optional workspace overview.
- Adjustable layout.
- Adjustable thumbnail size.
- Animated selection indicator.

Investigate DWM thumbnails and supported window capture techniques.

Provide a configurable alternative shortcut if reliable Alt+Tab
replacement is unavailable.

Support:
- Win+Tab-style overview.
- Virtual desktops.
- Optional window snapping layouts.
- Optional tiling window management.
- Saved window layouts.
- Restore workspace arrangements.
- Always-on-top controls.
- Move window between monitors.
- Quick window centring.

Window management features should be independently optional.

Never interfere with the Windows secure desktop or security prompts.

======================================================================
16. DESKTOP AND WALLPAPER ENGINE
======================================================================

Build a Material You desktop capable of hosting:

- Application icons.
- Files.
- Folders.
- Shortcuts.
- Resizable widgets.
- Interactive clocks.
- Wallpaper effects.
- Application groups.
- Custom labels.

Desktop icons:
- Adjustable grid.
- Free placement.
- Snap to grid.
- Adjustable spacing.
- Custom icon sizes.
- Optional labels.
- Custom label fonts.
- Tinted icons.
- Folder groups.
- Drag-and-drop.
- Multi-monitor layouts.
- Automatic organisation options.

WALLPAPER ENGINE

Support:
- Static images.
- Solid colours.
- Gradients.
- Material-generated abstract wallpapers.
- Scheduled wallpapers.
- Time-of-day wallpapers.
- Sunrise and sunset wallpapers.
- Automatic wallpaper rotation.
- Separate wallpapers per monitor.
- Panoramic wallpapers.
- Animated wallpapers.
- Video wallpapers where enabled.
- Procedurally generated wallpapers.
- Optional subtle parallax.
- Optional weather-reactive wallpapers.
- Wallpaper-derived system themes.

DEPTH EFFECT

Implement a wallpaper depth system inspired by modern smartphone
lock screens.

Allow a large Material clock to appear partially behind the subject
of a wallpaper.

Support:
- User-provided foreground masks.
- Manual mask editing.
- Optional local subject segmentation.
- Foreground and background layers.
- Adjustable clock position.
- Adjustable overlap.
- Adjustable blur.
- Adjustable subject separation.
- Adjustable clock typography.
- Adjustable clock colours.

Allow other widgets to participate in the depth effect where appropriate.

Prefer performing image segmentation once when a wallpaper is selected.

Cache the resulting mask.

Do not run expensive segmentation models continuously.

Animated wallpapers should pause or reduce activity when:
- A fullscreen application is active.
- The desktop is completely obscured.
- Battery saver is enabled.
- The system is locked.
- The monitor is sleeping.
- A game is running.

Provide a completely static wallpaper mode with negligible ongoing
resource usage.

======================================================================
17. SETTINGS APPLICATION
======================================================================

Build a complete Android-inspired Material Settings application.

It should feel like Google Pixel Settings expanded to desktop scale.

Use:
- Large section headings.
- Searchable settings.
- Material switches.
- Sliders.
- Text fields.
- Colour pickers.
- Segmented controls.
- Radio buttons.
- Checkboxes.
- Expandable sections.
- Navigation rails.
- Adaptive two-pane layouts.
- Bottom sheets and dialogs where appropriate.
- Live configuration previews.

SETTINGS CATEGORIES

- Appearance.
- Material You.
- Colours.
- Typography.
- Icons.
- Motion.
- Taskbar.
- Start Menu.
- Search.
- Desktop.
- Wallpapers.
- Widgets.
- Quick Settings.
- Notifications.
- File Explorer.
- Window Management.
- Application Switcher.
- Audio.
- Displays.
- Bluetooth.
- Network.
- Media.
- Prayer Times.
- Keyboard Shortcuts.
- Profiles.
- Accessibility.
- Privacy.
- Performance.
- Advanced.
- Backup and Restore.
- Diagnostics.
- About.

Implement two configuration modes.

EASY MODE

Simple controls for:
- Theme.
- Wallpaper.
- Accent colour.
- Taskbar size.
- Widget placement.
- Icon tint.
- Animations.
- Common preferences.

ADVANCED MODE

Granular control over:
- Individual Material tokens.
- Colour palettes.
- Corner radii.
- Margins.
- Padding.
- Typography.
- Icon masks.
- Animation curves.
- Spring parameters.
- Widget update intervals.
- Cache limits.
- Rendering settings.
- Layout constraints.
- Per-monitor settings.
- Keyboard shortcuts.
- Performance budgets.

Additional requirements:
- Instant live previews.
- Undo and redo changes.
- Reset individual settings.
- Reset entire sections.
- Restore defaults.
- Import and export configurations.
- Export themes separately.
- Search all settings.
- Recently modified settings.
- Favourite settings.
- Automatic configuration backups.
- Versioned configuration migrations.
- Human-readable configuration files.
- Clear explanations of expensive settings.

No ordinary customisation should require editing configuration files.

======================================================================
18. ADDITIONAL SIGNATURE FEATURES
======================================================================

Implement these as modular features after the core desktop is stable.

18.1 MONET QUICK SETTINGS

Create an Android-inspired Quick Settings centre.

Include configurable tiles for:
- Wi-Fi.
- Bluetooth.
- Airplane mode.
- Audio.
- Brightness.
- Night light.
- Dark theme.
- Do Not Disturb.
- Battery saver.
- Hotspot.
- Screen recording.
- Accessibility.
- Display controls.
- Power controls.

Allow resizing, rearranging and removing tiles.

18.2 MONET SPACES

Allow users to create complete desktop profiles.

Examples:
- Gaming.
- Productivity.
- Coding.
- Studying.
- Minimal.
- Media.
- Battery saver.

Each profile can define:
- Wallpaper.
- Theme.
- Taskbar layout.
- Widgets.
- Display settings.
- Audio devices.
- Application shortcuts.
- Notification rules.
- Window layouts.

Support optional automatic profile switching based on:
- Active application.
- Time.
- Monitor connection.
- Charging state.
- User-defined rules.

18.3 COMMAND PALETTE

Allow users to search and execute shell actions.

Examples:
- Change volume.
- Switch audio output.
- Toggle Bluetooth.
- Open a folder.
- Start a timer.
- Change theme.
- Switch profile.
- Launch applications.
- Open a specific settings page.
- Move a window to another monitor.

18.4 MATERIAL ON-SCREEN DISPLAYS

Provide optional Material replacements for:
- Volume flyout.
- Brightness flyout.
- Microphone mute indicator.
- Caps Lock indicator.
- Media controls.
- Device connection notifications.

Prevent duplicate system flyouts wherever supported.

18.5 DESKTOP FOLDERS AND STACKS

Create Android-style application folders and automatically grouped files.

Allow users to organise:
- Applications.
- Documents.
- Images.
- Downloads.
- Projects.
- Games.

Virtual grouping should not silently alter original file locations.

18.6 GAMING MODE

Implement a gaming-aware resource-saving mode.

When a game is active:
- Pause unnecessary animations.
- Pause animated wallpapers.
- Reduce hardware monitoring frequency.
- Defer indexing.
- Defer nonessential background tasks.
- Suppress optional notifications.
- Release unnecessary GPU resources.
- Avoid overlay interference.

Do not inject code into games.

Prioritise anti-cheat compatibility.

18.7 LOCAL-FIRST AUTOMATION

Create an optional visual automation system.

Examples:
- When headphones connect, switch output device.
- At sunset, enable dark mode.
- When a game opens, enable Gaming Mode.
- When battery falls below a threshold, enable a low-power profile.
- At prayer time, display a notification.
- When a second monitor connects, restore a saved layout.

Implement explicit conditions and actions with visible permissions.

Avoid unrestricted arbitrary script execution by default.

======================================================================
19. PERFORMANCE AND OPTIMISATION
======================================================================

Performance is a defining feature of Monet.

The shell should be exceptionally lightweight despite its visual polish.

The following are aspirational engineering targets that must be
validated against real hardware.

CORE SHELL TARGETS

- Minimal idle private working set: aim for 20–50 MB.
- Typical taskbar with essential widgets: aim for under 80 MB.
- Complete normal idle desktop: aim for under 150 MB, excluding optional
  intensive applications and services.
- Idle CPU usage: aim for below 0.1% averaged over a representative
  measurement interval on documented hardware.
- No continuous GPU rendering when visually idle.
- Smooth animation at monitor refresh rate where practical.
- Support 60, 90, 120, 144, 165 and 240 Hz displays.
- Warm Start menu opening: target under 50 ms to first visible frame.
- Warm application search: target under 10 ms for common queries.
- First local file results: target under 50 ms on a warm index.
- Cold core startup: target under 500 ms on representative modern
  desktop hardware.

Do not present these targets as achieved without measurements.

If a target proves unrealistic, explain why and optimise the measured
bottleneck.

PERFORMANCE RULES

- No unnecessary busy loops.
- No permanent full-refresh rendering.
- No polling when event subscriptions are available.
- No separate runtime per widget.
- No duplicated system data collection.
- No unnecessary thread pools.
- No unbounded caches.
- No unbounded event queues.
- No synchronous filesystem scanning on the UI thread.
- No unnecessary allocations during rendering.
- No repeated decoding of identical icons.
- No repeated wallpaper colour extraction.
- No unnecessary texture uploads.
- No full-screen redraw for a small clock update.
- No permanent high-resolution timer requests without justification.
- No unnecessary network requests.
- No loading large optional libraries until required.

Implement:
- Damage-region rendering where supported.
- Cached text layout.
- Glyph atlases.
- Texture atlases.
- Icon caching.
- Lazy initialisation.
- Virtualised lists.
- Shared background services.
- Event coalescing.
- Debouncing.
- Bounded work queues.
- Cancellation.
- Adaptive refresh rates.
- Memory-pressure handling.
- Cache eviction.
- Battery-aware scheduling.
- Visibility-aware resource management.

Investigate Rust release optimisation options:
- LTO.
- ThinLTO.
- Code generation units.
- Profile-guided optimisation.
- Appropriate allocation strategies.
- Binary size optimisation.
- Feature flags.
- Dependency minimisation.

Benchmark alternatives before adopting them.

Maintain a performance report that distinguishes:
- Working set.
- Private working set.
- Private commit.
- Shared memory.
- GPU dedicated memory.
- GPU shared memory.
- Startup time.
- CPU time.
- CPU wakeups.
- Number of processes.
- Number of threads.
- Frame-time percentiles.
- Input latency.
- Power usage where measurable.

Measure the complete Monet process tree, including optional helper
processes.

Never manipulate working-set statistics purely to appear lightweight.

Create Lite, Balanced and Quality performance profiles.

Lite must still retain the Material Design identity.

======================================================================
20. WINDOWS INTEGRATION AND RECOVERY
======================================================================

Monet is a shell project, so reliability is critical.

Implement three operating modes.

MODE 1 — DEVELOPMENT AND PREVIEW

- Runs alongside Windows Explorer.
- Does not permanently change Windows settings.
- Does not automatically launch at login.
- Allows safe testing of individual components.
- Can be closed normally.
- Does not interfere with the native desktop unnecessarily.

MODE 2 — DAILY-DRIVER COEXISTENCE

- Replaces selected visible Windows shell surfaces where practical.
- Retains Explorer services needed for compatibility.
- Allows individual replacement components to be toggled.
- Restores original Windows behaviour on exit.

MODE 3 — ADVANCED SHELL REPLACEMENT

- Optional and explicitly enabled.
- Only offered on validated Windows configurations.
- Uses supported Windows shell replacement mechanisms where available.
- Must include reliable recovery and rollback.

Never automatically terminate Explorer during development.

Never permanently change the Windows shell without explicit approval.

Implement:
- Independent emergency recovery utility.
- Configurable emergency restoration shortcut.
- Crash detection.
- Crash-loop detection.
- Safe mode.
- Last-known-good configuration.
- Configuration rollback.
- Restore Explorer functionality.
- Clean uninstallation.
- Startup failure recovery.
- Default shell restoration.
- Recovery after display changes.

Suggested emergency shortcut:

Ctrl + Alt + Shift + R

Ensure recovery remains available even if the main UI hangs.

Test:
- Explorer restarting.
- Windows updates.
- Sleep and resume.
- Hibernation.
- Display disconnection.
- Resolution changes.
- DPI changes.
- Remote Desktop.
- Lock and unlock.
- User switching.
- Fullscreen applications.
- Administrator applications.
- Multiple virtual desktops.

Use documented public Windows APIs wherever possible.

Avoid invasive approaches such as process injection, system binary
patching or weakening Windows security mechanisms.

For every major Windows replacement feature maintain a capability
matrix containing:
- Supported Windows versions.
- Required permissions.
- Supported integration method.
- Known limitations.
- Fallback behaviour.
- Tested configurations.

======================================================================
21. PRIVACY AND SECURITY
======================================================================

Monet should be local-first.

- No advertising.
- No mandatory accounts.
- No mandatory cloud services.
- No telemetry by default.
- No hidden network activity.
- No uploading wallpapers for colour extraction.
- No uploading clipboard data.
- No storing passwords in plaintext.
- No storing OAuth tokens in ordinary configuration files.
- No administrator privileges for normal operation.

Use Windows Credential Manager or appropriate Windows data protection
mechanisms for sensitive information.

Use explicit permissions for:
- Microphone access.
- System audio recognition.
- Location.
- Clipboard history.
- Notifications.
- Online accounts.
- Hardware access.
- Third-party extensions.

Audit dependencies and minimise the attack surface.

Provide a privacy dashboard showing which components can access
sensitive functionality.

Provide an offline mode.

======================================================================
22. ACCESSIBILITY
======================================================================

Implement:
- Windows UI Automation compatibility.
- Screen reader support.
- Keyboard-only navigation.
- Visible focus indicators.
- Accessible labels.
- Reduced motion.
- Adjustable text sizes.
- High contrast.
- Colour-blind-friendly options.
- Touch-friendly controls.
- Proper tab order.
- Right-to-left layouts.
- Multi-language support.
- Adjustable hit targets.

Material Design must remain accessible at all supported scales.

Test at:
- 100% scaling.
- 125% scaling.
- 150% scaling.
- 175% scaling.
- 200% scaling.
- Mixed-DPI multi-monitor configurations.

======================================================================
23. DOCUMENTATION AND AI HANDOFF
======================================================================

Documentation is mandatory throughout development.

Create and maintain:

README.md
CLAUDE.md
AGENTS.md
CONTRIBUTING.md
CHANGELOG.md
ROADMAP.md
STATUS.md
HANDOFF.md
SECURITY.md

docs/architecture.md
docs/research.md
docs/dependencies.md
docs/design-system.md
docs/material-tokens.md
docs/rendering.md
docs/windows-integration.md
docs/windows-capabilities.md
docs/widget-development.md
docs/widget-api.md
docs/theme-development.md
docs/configuration.md
docs/media-integrations.md
docs/file-manager.md
docs/search-engine.md
docs/performance.md
docs/benchmarks.md
docs/testing.md
docs/accessibility.md
docs/privacy.md
docs/recovery.md
docs/building.md
docs/packaging.md
docs/known-issues.md
docs/third-party-licenses.md

Create an Architecture Decision Record directory.

Every major decision should document:
- Problem.
- Considered alternatives.
- Selected solution.
- Reasoning.
- Trade-offs.
- Performance impact.
- Future migration options.

HANDOFF.md must always contain:

- Current project objective.
- Current development phase.
- Current working branch or revision.
- Last completed feature.
- Working functionality.
- Partially working functionality.
- Unimplemented functionality.
- Known bugs.
- Current blockers.
- Important file locations.
- How to build.
- How to run safely.
- How to test.
- How to restore Windows.
- Current measured performance.
- Architectural decisions.
- Exact recommended next tasks.

Update this after each meaningful milestone.

A new Claude, Codex or human developer should be able to continue the
project without reading the original conversation.

Do not allow documentation to become a collection of outdated promises.

======================================================================
24. TESTING AND QUALITY CONTROL
======================================================================

Implement:
- Unit tests.
- Integration tests.
- UI interaction tests where practical.
- Visual snapshot tests.
- Performance benchmarks.
- Configuration migration tests.
- Recovery tests.
- File operation safety tests.
- Widget lifecycle tests.
- Provider failure tests.
- Memory leak tests.
- Multi-monitor tests.
- DPI scaling tests.

Run:
- cargo fmt.
- cargo check.
- cargo clippy.
- cargo test.
- Release builds.
- Relevant dependency audits.

Test the application over extended periods.

Investigate:
- Handle leaks.
- GDI object leaks.
- COM resource leaks.
- GPU resource leaks.
- Memory growth.
- Thread accumulation.
- File watcher leaks.
- Repeated widget creation and destruction.
- Network reconnect behaviour.

Use appropriate Windows profiling tools such as:
- Windows Performance Recorder.
- Windows Performance Analyzer.
- ETW.
- GPUView where applicable.
- Process Explorer.
- Suitable Rust profiling tools.

Only claim tests that were actually executed.

If the development environment cannot run Windows, continue implementing
and testing platform-independent components, configure appropriate Windows
CI and clearly identify outstanding Windows runtime validation.

======================================================================
25. IMPLEMENTATION ROADMAP
======================================================================

Do not attempt to implement every feature simultaneously.

Build a working vertical slice before expanding the scope.

PHASE 0 — Research and architecture

- Investigate reference projects.
- Verify Windows integration feasibility.
- Compare rendering options.
- Establish architectural decisions.
- Create workspace.
- Establish documentation.
- Establish CI.
- Create recovery strategy.

PHASE 1 — Material foundation

- Rendering foundation.
- Material theme engine.
- Dynamic colours.
- Typography.
- Icons.
- Buttons.
- Sliders.
- Switches.
- Menus.
- Text fields.
- Dialogs.
- Motion.
- Accessibility foundation.
- Interactive Material component gallery.

PHASE 2 — Functional taskbar

- Full-width taskbar.
- Native window integration.
- Start button.
- Running applications.
- Pinned applications.
- Application launching.
- Window activation and minimisation.
- Taskbar work-area handling.
- Application context menus.
- Basic configuration.
- Emergency recovery.

PHASE 3 — First complete daily-usable experience

- Start menu.
- Application search.
- Widget framework.
- Clock and calendar.
- Volume control.
- Brightness control.
- Weather.
- Prayer times.
- Now Playing through Windows media sessions.
- Settings application.
- Icon tinting.
- Theme switching.

PHASE 4 — Advanced system integration

- Bluetooth.
- Wi-Fi.
- Microphone.
- Clipboard.
- File shelf.
- System metrics.
- Tray integration.
- Timer and stopwatch.
- Custom text.
- Usage statistics.
- Quick Settings.

PHASE 5 — Monet Files

- Complete file manager foundation.
- Tabs.
- Dual panes.
- File operations.
- Search.
- Thumbnails.
- Archive support.
- Previews.
- Shell compatibility.

PHASE 6 — Complete desktop experience

- Desktop icons.
- Wallpaper engine.
- Desktop widgets.
- Depth-effect clock.
- Dynamic backgrounds.
- Application switcher.
- Notification centre.
- Material notification replacement where supported.
- Virtual desktop controls.

PHASE 7 — Advanced media and customisation

- YouTube Music integration.
- Spotify integration.
- Playlist management.
- Authorised lyric integration.
- Song recognition.
- Per-device equaliser.
- Advanced icon packs.
- Automation.
- Workspace profiles.

PHASE 8 — Optimisation and production readiness

- Memory optimisation.
- GPU optimisation.
- CPU optimisation.
- Accessibility review.
- Long-running stability testing.
- Windows compatibility testing.
- Installer.
- Portable mode.
- Optional startup.
- Clean uninstaller.
- Release documentation.
- Audited recovery system.

Do not leave earlier phases broken while implementing later phases.

======================================================================
26. FIRST DEVELOPMENT SESSION
======================================================================

Begin immediately.

Inspect the existing repository and development environment.

Establish which tools, compilers, agents, MCP servers, repositories,
profilers and testing environments are available.

Create the agent team and assign independent investigation tasks.

Produce a concise architectural proposal and then begin implementation.

The first substantial deliverable must be a runnable native application
containing:

1. A full-width Material You taskbar.
2. A working Windows Start button.
3. A working search interface.
4. Pinned and running application icons.
5. A functioning clock.
6. A functioning volume widget.
7. A Now Playing widget connected to real Windows media sessions.
8. A functioning basic Start menu.
9. A light and dark Material theme.
10. Dynamic accent colour switching.
11. A basic settings window.
12. A widget layout editor.
13. Safe exit and Windows restoration.
14. Initial performance measurements.
15. Complete initial handoff documentation.

Build in safe coexistence mode first.

Do not require administrator privileges for this milestone.

Do not use static mock data in the finished milestone.

Where a provider is unavailable, show a proper Material empty state.

Create a visually excellent first impression.

The taskbar and Start menu must be immediately recognisable as
Material You.

Pay close attention to:
- Spacing.
- Alignment.
- Colour relationships.
- Icon optical balance.
- Typography.
- Corner radii.
- Hover states.
- Press states.
- Motion.
- Density.
- Consistency.

Review actual rendered screenshots whenever the environment permits.

Compare the results against Android Material Design 3 references.

Iterate on visual details before declaring the milestone complete.

======================================================================
27. FINAL OPERATING INSTRUCTIONS
======================================================================

You have permission to make reasonable engineering decisions without
asking me to approve every minor detail.

Use available tools, GitHub research, documentation, subagents,
profilers and testing capabilities extensively.

Do not stop after writing a plan.

Do not stop after creating a project structure.

Do not stop after producing a visually appealing mockup.

Implement real functionality progressively.

Do not unnecessarily rewrite working components.
Do not introduce heavyweight dependencies for trivial features.
Do not accept poor visual quality merely because a component works.
Do not accept poor functionality merely because a component looks good.
Do not claim unsupported Windows features are complete.
Do not invent benchmark results.
Do not conceal technical limitations.
Do not compromise the user's Windows installation.

When technical limitations arise:
- Investigate the underlying problem.
- Research alternative supported methods.
- Implement the best reliable solution.
- Document remaining limitations.
- Continue independent work.

When approaching context limits:
- Update all relevant documentation.
- Update HANDOFF.md.
- Record current tasks.
- Record unresolved decisions.
- Leave the repository in a buildable state where possible.
- Provide exact continuation instructions.

At the end of every development milestone report:

1. Completed functionality.
2. Visual improvements.
3. Technical decisions.
4. Tests performed.
5. Measured performance.
6. Known limitations.
7. Remaining work.
8. Recommended next milestone.

The ultimate vision is a desktop environment that feels as polished,
coherent and personal as a flagship Google Pixel device, while operating
with the responsiveness and efficiency of expertly engineered native
Rust software.

Make Monet Shell something that people would genuinely choose to use
every day.

Begin development now.
