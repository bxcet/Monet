# Monet Files

`monet --files [folder or file]`, the folder button in Monet's Start, or **Files** in the menu of a right click on the
Start button. It runs as a process of its own ([ADR 7](adr/0007-files-in-its-own-process.md)) and works without the shell
running. File Explorer stays the default program for folders until you change that.

## Instead of File Explorer

**Replace File Explorer with Monet Files** is a switch in the setup program, where it is on at first, and in **Settings > Recovery and about**, where it is off
until you or the setup program turned it on. It makes these open in Monet Files, in every program that asks Windows to open them:

- folders and drives, also with a double click in a window of File Explorer
- `Win + E`, and a new window from the button of File Explorer
- the Recycle Bin and This PC

This is the only thing that Monet writes to the registry (`crates/monet-platform/src/folders.rs`), for this user only and without administrator rights. Below
`HKCU\Software\Classes`:

| Key | What changes |
|---|---|
| `Directory\shell`, `Drive\shell`, `CLSID\{645FF040-5081-101B-9F08-00AA002F954E}\shell` (Recycle Bin), `CLSID\{20D04FE0-3AEA-1069-A2D8-08002B30309D}\shell` (This PC) | The default value becomes `MonetFiles`, and a key of that name holds the command |
| `CLSID\{52205fd8-5dfb-447d-801a-d0b52f2e83e1}\shell\opennewwindow\command` | The command for `Win + E`, with an empty `DelegateExecute` |

What was there before is noted beside it and comes back when the switch is turned off or Monet is removed with "Remove Monet". Keys that are empty then are removed.
**If you delete the program by hand while the switch is on, folders and `Win + E` stop working** until these entries are deleted.

What still opens File Explorer, because Windows offers no way to change it: "Show in folder" of other programs, libraries, the Control Panel, and
`explorer.exe` when a program starts it by its name. "Open in File Explorer" in Monet Files does that on purpose. The process `explorer.exe` also stays: it
holds the desktop, the tray, notifications and the apps of the Store together, and Monet needs it.

## Code

| Task | File |
|---|---|
| Reading folders, order, filter, watching for changes | `crates/monet-platform/src/listing.rs` |
| Folders of the user and drives | `crates/monet-platform/src/places.rs` |
| Copy, move, delete, rename, new folder, undo | `crates/monet-platform/src/fileops.rs` |
| Menu of Windows, terminal | `crates/monet-platform/src/shellmenu.rs` |
| Properties: reading, and the window | `crates/monet-platform/src/props.rs`, `crates/monet-shell/src/files/properties.rs` |
| Cut, copy, paste, dragging | `crates/monet-platform/src/transfer.rs` |
| Thumbnails | `crates/monet-platform/src/icons.rs` (`IconSource::Thumbnail`) |
| Window, tabs, actions | `crates/monet-shell/src/files/mod.rs` |
| One folder view: history, selection, keys | `crates/monet-shell/src/files/pane.rs` |
| Archives: what is in them, packing | `crates/monet-platform/src/archive.rs` |
| Disk usage as a picture | `crates/monet-platform/src/space.rs`, `crates/monet-shell/src/files/space.rs` |
| Comparing two files or folders | `crates/monet-platform/src/compare.rs`, `crates/monet-shell/src/files/compare.rs` |
| Questions and progress of file operations | `crates/monet-platform/src/talk.rs`, drawn by `crates/monet-shell/src/files/ask.rs` |
| Tags | `crates/monet-shell/src/files/tags.rs` |
| Choosing a file for the shell | `crates/monet-platform/src/dialog.rs`, `--files --pick` |
| Recycle Bin and recent files | `crates/monet-platform/src/lists.rs` |
| Preview pane and quick look | `crates/monet-shell/src/files/preview.rs` |
| New names for many files | `crates/monet-shell/src/files/batch.rs` |
| Drawing and shortcuts | `crates/monet-shell/src/files/view.rs` |

## Rules

- **Only `fileops.rs` changes files, and only through `IFileOperation`**, the copy engine of Windows. It brings the Recycle Bin,
  the questions about conflicts, progress, pause, cancel and administrator prompts. Never replace it with own code.
- Everything that touches a disk runs on another thread. A folder is read by a thread of its own and shows up in parts. Two calls
  of the shell have to run in the thread of the window: the menu of Windows, after another thread has seen that the folder
  answers, and the start of a drag.
- **A command works on what the user chose.** Work that ends later selects what it made only if nothing was selected or opened
  since (`Pane::touched`). A command that is about one file carries its full path.
- A list keeps names, sizes, dates and attributes. Pictures are asked for only for rows on the screen, not while the list
  flies by, and never for files that are only online, because that would download them.
- Dragging out offers copy and link only, so no other program can delete the original. Monet's own moves go through `fileops.rs`.
- **ZIP files are packed by `archive.rs` and unpacked by `unzip.rs`**, on several cores and with checks of paths and sums. Everything that `unzip.rs` does not know falls back to Windows.
- **Archives are shown by Windows.** It shows ZIP, 7z, RAR and TAR files as folders with ordinary paths (`trip.zip\day 1`), and `Op::Extract` copies out
  of them with the same engine as everything else, which also asks for passwords and leaves out paths that lead out of the folder. `tar.exe` of Windows was
  tried first and must not be used: it leaves out files with names that the code page of the system does not have, and ends with an access
  violation when it packs some of them.
- Nothing is changed in an archive. `Act::needs_files` lists what is refused there; a new action that works on files has to be added to it.
- What comes out of an archive gets its mark of the internet (`Zone.Identifier`), or Windows would not warn before opening it.
- Extracting makes a new folder, or takes the one folder that the archive has. Nothing is replaced. A file that is opened out of an archive is a copy in
  `%TEMP%\Monet Files`, which is removed after a day.
- Packing is the only thing that is not done by Windows, because its copy engine refuses it. It makes one new file, stops at the first file that
  cannot be read, and removes the unfinished file then. Links are left out.
- Folders are measured only when somebody asks. The sizes are kept with the folder that is open (`Order::sizes`) and forgotten with F5.
- **Disk usage** keeps things from 1 MB on, and at most 60 in a folder. The rest is one area. So a whole drive needs a few megabytes. The sizes are those of the
  files: a file with several names counts several times, and one that is only online not at all.
- **Comparing** looks at every byte, also of files with the same size and date. Texts up to 4 MB are shown line by line (Myers). With more than 3000
  changed lines everything between the first and the last change counts as changed. Files that are only online are not read.
- Both are read on a thread of their own, which ends when the view is closed.
- **Files draws all dialogs itself.** A file operation runs on its own thread, asks through `Talk::ask` and waits there. `prepare` asks before anything is
  touched: before deleting for good, and when names are there already. `Talk` also takes the place of the progress window of Windows
  (`IOperationsProgressDialog`), with pause and cancel. When nobody can answer, every question is a no.
- The engine is told not to ask only for what the user has just answered. Something unexpected, such as a file that appears after the question, still brings up
  the window of Windows, which is better than guessing. What does not fit into the Recycle Bin is caught in `PreDeleteItem` and asked for.
- What stays with Windows: the prompt for administrators, the password of an archive, "Open with", its own context menu, changing who has access, and formatting a drive.
- A window with a running operation stays open until that is done, so that its progress and questions can be seen.
- Tags are kept in `tags.toml` by path and never in the files. They follow what Files moves and renames, and not what other programs do.
  The files of a tag are a list with the path `::tag Name` (`Order::only`).
- **The Recycle Bin and the recent files** are lists with the paths `::bin` and `::recent`. The `name` of an entry there is the real path of the file, so
  opening, previews and commands need nothing special. `Pane::is_list` says that there is no folder in which something could be made or pasted.
- Things leave the Recycle Bin through its own items (`Op::Restore`, `Op::Purge`), found again by their path. Windows leaves its small note `$I...` of a
  restored file behind, also when Explorer does it. Windows would **not** ask before something is
  deleted out of the bin: it was gone at once in a test. The question in `prepare` must stay. Files dropped on the bin are deleted to it.
- **Recent files are only those that Windows keeps.** Monet Files keeps no list of its own, because who has switched that off in Windows does not want one.
- **A hit of a search** is an `Entry` whose `name` is the way from the open folder, such as `sub\file.txt`, and whose `text` is the end of it. So
  `Pane::path_of` and the selection need to know nothing about searching. Use `text` for what people see or type.
- The background of a list with hits takes no dropped files: a short drag would move a file up out of its folder.
- The preview reads one file at a time, on another thread, and never one that is only online.
- A pause waits in `Window::UpdateProgress` (`talk.rs`). Told `PDOPS_PAUSED`, Windows ends an operation with many small files half done.
- "Replace" is never used when two of the chosen files have the same name, or the second one would replace the first: all are kept.
- Undo covers the last operation, if that moved or renamed. It leaves out what would replace something that is at the old place
  now, folders that were merged with one of the same name, and files that replaced another.
- The process ends when its window is closed, its operations are done and no command of the menu of Windows holds on to it
  (`ProcessRef`). "Send to" copies in this process.

- **No OneDrive.** The owner does not want it in Files, although `docs/brief.md` lists cloud storage: no entry in the sidebar or on
  the start page, no marks, no commands. Its folder is an ordinary folder. Not downloading files for a thumbnail stays, because
  that protects the user from surprise downloads.

## Keys

| Keys | Action |
|---|---|
| `Ctrl+T`, `Ctrl+W`, `Ctrl+Shift+T`, `Ctrl+Tab` | New tab, close, reopen, next |
| `Ctrl+N`, `Ctrl+\` | New window, two panes |
| `Alt+Left`, `Alt+Right`, `Alt+Up`, `Backspace` | Back, forward, up. Mouse side buttons work too |
| `Ctrl+L` or `F4`, `Ctrl+F` or `F3`, `F5` | Path field, filter or search, refresh. `*` and `?` work, the folder button beside the field includes subfolders |
| `Space`, `Alt+P` | Quick look (arrows go on, `Space` or `Esc` closes), preview pane |
| `Enter`, `Alt+Enter`, `F2` | Open, properties, rename. With several files `F2` renames all |
| `Delete`, `Shift+Delete` | To the Recycle Bin, delete for good (Windows asks) |
| `Ctrl+C`, `Ctrl+X`, `Ctrl+V`, `Ctrl+Z`, `Ctrl+Shift+C` | Copy, cut, paste, undo, copy path |
| `Ctrl+G` | Tags |
| `Ctrl+Shift+N`, `Ctrl+H`, `Ctrl+A` | New folder, hidden files, select all |
| Letters | Go to the next name that begins with them |

A drag moves within a drive and copies between drives. `Ctrl` copies, `Shift` moves. What comes from another program is
copied unless `Shift` is held.

## Settings

`files.toml`, see [configuration.md](configuration.md). Colours, motion and what is chosen in **Settings > Files** come from the shell's `config.toml`, which Files
reads and never writes. The shell tells open windows when the page changed something.
