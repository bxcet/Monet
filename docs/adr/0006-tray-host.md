# 6. Host tray icons with an own taskbar window

Date: 2026-12-26. Status: accepted.

## Problem

With the Windows taskbar hidden, its tray icons are out of reach. Windows has no interface that lists them with their
pictures and passes on clicks.

## Alternatives

- **DLL injection into Explorer**: complete, but a fault crashes Explorer, and Monet does not inject code.
- **UI Automation of Explorer's tray**: sees nothing while the taskbar is hidden, and has no pictures.
- **Registry history of icons**: only the first picture, no clicks.
- **Own window of class `Shell_TrayWnd`** (chosen): `Shell_NotifyIcon` sends its messages to the first window of that
  class.

## Decision

`monet-platform/src/tray.rs` keeps an invisible window in front of Explorer's, notes each message and forwards it. All
other messages to the taskbar are forwarded too. It exists only while Monet hides the Windows taskbar. It goes away when
Explorer ends, because a starting Explorer that finds a foreign taskbar does not create its own.

Explorer's tray stays complete all the time. When Monet ends, in whatever way, the window is gone and Explorer carries on.

## Trade-offs

- The class name and the two header fields of the message are not documented. They have been stable for many Windows
  versions, all reads are bounds-checked, and an unknown layout is only forwarded.
- Programs are asked to add their icons again with the `TaskbarCreated` broadcast. One that ignores it shows up with its
  next change, or not before it restarts.
- Programs that look for child windows of the taskbar, such as `TrayNotifyWnd`, do not find them.
- `SHAppBarMessage` loses the returned position when the taskbar window belongs to the calling process. Monet removes the
  window for its own calls (`TrayHost::step_aside`).
- Moving the window to the front fails while a flyout of Explorer is open. A new window does land in front, so the window
  is replaced instead of moved.

## Performance

No measurable idle cost: the thread sleeps until a message arrives. Changes of icons in the closed panel cause no frame.

## Migration

`TrayHost` has five methods and knows nothing about the interface. A supported Windows interface could replace it.
