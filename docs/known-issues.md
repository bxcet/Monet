# Known issues

## Missing or limited

- Lyrics and larger covers are found by title and artist. A video that names its song in another way finds nothing. The cover of the player stays then.
- The equaliser needs Equalizer APO, which installs a driver with administrator rights. The output has to be chosen in its Configurator, or nothing changes. It was never heard on the
  test machine. No own presets, no import or export.
- Win + V, Win + . and Win + R open the panels of Windows while a program with administrator rights is in front, because Windows does not call the hook there.
- Text is put into another program with Ctrl + V or as typed letters. Programs that take neither get nothing; the clipboard still has the entry.
- Monet Task Manager: no processor affinity, programs that start with Windows are only shown, and processes with administrator rights need the Task Manager of Windows.
- Monet Snip: videos are recorded by Windows; no scrolling capture, no upload.
- A key that stopped working (space bar) was reported and never reproduced. The part of the keyboard hook that could hold a key back was removed.

- Tray icons show in Monet only while the Windows taskbar is hidden; otherwise Windows shows them. A program that ignores
  the request to add its icon again appears with its next change, or after it restarts.
- Brightness over DDC/CI has not been confirmed on a real monitor yet. Check with
  `cargo run -p monet-platform --example brightness_dump -- --write`; it changes the brightness by a small step and restores it.
- Two external monitors that show the same picture are told apart by their order, so a brightness slider could move the other one.
- Wi-Fi has never run on hardware: the test machine has no adapter. Listing, joining, the radio switch and forgetting are
  written from the documentation, and so is recognising a wrong password. Only the first adapter is used. Hidden networks, WEP and networks that need an account
  are left to Windows.
- The Wi-Fi icon shows full strength until the Internet page was opened once. Windows gives the strength only together with
  the list, and may ask for location access for that.
- Switching Bluetooth on or off, connecting, disconnecting and removing a device have never been run. Connect works for audio
  devices only. The battery level comes from an undocumented device property.
- Pairing, night light, projecting and focus open Windows, because there is no public way to control them.
- A failed Bluetooth switch, connection or removal is not reported; the panel just shows the old state.
- The tile grid and the tile editor do not scroll. With many large tiles they can be cut off on a small screen at a high scale.
- Weather has no severe weather alerts and no radar.
- Prayer times need a place even with an imported mosque timetable. The Hijri date changes at midnight, not at Maghrib.
- Prayer notices are silent. There is no Adhan audio.
- A place given by coordinates uses the time zone of this computer.
- The sound of a timer is the information sound of Windows, played once. There are no alarms at a time of day, no Pomodoro
  rounds and no choice of sound.
- Monet has to run for a timer to be announced. One that ended before is announced at the next start.
- There is one text widget. It has no font choice, icon, background or moving text. `{weather}` needs the weather widget.
- The clipboard history is not kept over a restart, and has no favourites apart from pins.
  All entries together may take 48 MB; a text over 2 MB or a picture over 128 MB is not kept.
- There is one file shelf with room for 200 files. It has no preview, no sharing and no copies of its own. A file that was moved is shown as not found.
- Files cannot be dragged into or out of programs that run as administrator, because Windows blocks it.
- Usage of Claude and Codex is as old as the last use of the program, and its age is shown. Claude needs its status line set
  up once and reports limits for subscriptions only. The format of the Codex session files is not documented and may change.
  Tokens, costs and history are not shown.
- Monet Files: servers without a share name open in Explorer.
- Monet Files: a search looks at names and not into files, keeps 10,000 hits, does not follow links, and does not notice later changes (F5 repeats it).
  Going back to a folder does not bring the search back. The preview shows pictures, the first 16 KB of a text, and what Windows has as a thumbnail.
  Renaming many files does nothing when one of the new names is taken, also when that file would get another name itself.
- Monet Files: archives other than ZIP need Windows 11 23H2 or later. Only ZIP files can be made, without a password. Things cannot be dragged or copied out of an
  archive, only extracted, and an open archive shows changes after F5 only. Extracting is stopped in the window of Windows and not with "Stop".
- Monet Files: a folder in the Recycle Bin cannot be opened, only restored. The recent files are empty when Windows does not keep them
  (Settings > Personalisation > Start).
- Tags in Monet Files are lost when another program moves or renames the file. A tag cannot be renamed, and its colour cannot be chosen.
- Monet Files: a comparison only shows and cannot take over changes. Long lines are cut off. Pictures are shown beside each other without marks.
- Monet Files is not the default program for folders. "Show in folder" in Monet and in other programs opens Explorer.
- Monet Files: undo covers moving and renaming, one step. Deleted files come back through the Recycle Bin. Changes on network and
  removable drives show after a refresh only.
- An open window of Monet Files keeps `monet.exe` in use, so it has to be closed before an update.
- Desktop icons: Shift adds to the
  selection and does not select a range. A name that is on the desktop of the user and on that of all users is shown once.
- Desktop widgets: moving and changing the size needs a mouse. The settings can add and remove them with the keyboard.
- Widgets behind the front of the wallpaper: not over videos, generated pictures and pictures that follow the mouse. Videos have no depth, no softening and do not follow the mouse.
- Videos: AV1 and HEVC can need an extension from the Microsoft Store. After half a minute under other windows a
  video starts from its beginning. The volume mixer of Windows can list "monet" without sound.
- The editor for masks needs a mouse or a pen. It has no zoom.
- Movement and the clock on the desktop need Windows 11 24H2 or later and an undocumented message ([ADR 8](adr/0008-live-wallpaper-behind-the-icons.md)).
  The clock has no depth with "Stretch" and "Tile".
- A wallpaper that is chosen while its display is not connected is not noticed until it is.
- Windows Spotlight on the desktop cannot be read by other programs. Turning Monet's wallpaper off brings back the picture that it showed,
  not Spotlight itself.
- People and things in front are found with 320 x 320 pixels, so hair and branches are rough, and in abstract pictures it can be wrong. Painting helps.
- Icons that Explorer draws itself, such as network and safe removal, are not in Monet's tray.
- No jump lists.
- Window previews: a minimised window shows its icon, and an app with more windows than fit in one row shows no pictures;
  its button opens a list instead. The pictures have square corners, because the compositor cannot round them.
- The app switcher shows the windows of the current virtual desktop only, one card for each window. A screen reader does not
  hear which one is chosen; use the switcher of Windows with it. With more windows than fit, rows leave at the top.
- Windows still shows its own notification banners. No supported way lets another program stop them. Monet can show its own only
  while Do Not Disturb is on, about two seconds after a notification arrives. Priority programs and alarms break through Do Not
  Disturb, so they show up twice then.
- Notifications have no pictures, progress, buttons, replies or snooze, because Windows gives other programs the text only. A click
  opens the program, not the message. Programs that Windows does not know appear as "Other programs",
  without an icon, and can be muted only together.
- A notification that is dismissed in Windows leaves Monet's panel when it is opened again.
- File search needs voidtools Everything running.
- IME composition is shown by the default Windows IME window, not inline.
- App volume ids do not survive an app restart.
- Elevated windows cannot be minimised or closed by Monet.
- Uninstall in Start opens Windows Settings for programs whose uninstaller is not known for sure. Apps from the Store are removed after a question of Monet, without a window of their own.
- Every taskbar lists the windows of all displays.
- The taskbar is at the bottom only.
- The taskbar cannot be used with the keyboard.
- When the widgets need more room than there is, the app list shrinks first, then some widgets are left out. Settings > Widgets and layout names them.
- The volume panel shows at most 6 apps and 5 outputs.
- The setup program is not signed, so Windows warns before it runs a downloaded copy. Monet is not in the list of installed apps of Windows, and nothing looks for updates.

## Testing limits

- Only Windows 11 build 26200 on one 2560x1440 display at 100 % scale was tested.
- Profiles do not hold the display settings, the sound device, notifications, whether the Windows taskbar is hidden, and whether Monet shows the icons on the
  desktop. When several rules fit, the first profile in the list counts. A rule with a program looks at its file name only.
- Icon packs: no SVG files, no packs of Android, and nothing for icons in the tray. An icon that was chosen for one app is shown on the taskbar and in Start, not on
  the desktop.
- Automation: a rule acts once, when something becomes true. What was true already when Monet started does nothing. Sunset is the time of Maghrib in the
  prayer times of the chosen place. A program counts as open while it has a window.
- Icons on several displays were tried with pretended displays only. Menus and dialogs have the size of the main display on all of them. Groups cannot hold the Recycle Bin or other groups.
- With Monet Files in the place of File Explorer, "Show in folder" of other programs, libraries and the Control Panel still open File Explorer ([file-manager.md](file-manager.md)).
- A profile does not bring or remove the widgets for the clipboard and notifications, because they record something. What was changed while a profile was there by
  itself stays, one part at a time: theme, taskbar, wallpaper or desktop.
- "When a program closes" is noticed with the next change of the open windows when it was hidden before, for example in the tray.
- Files with the same name that are copied or moved together, for example from a search, never replace anything: all are kept, with numbers.
- Copies of files opened out of an archive that were edited stay in `%TEMP%\Monet Files` until somebody removes them.
