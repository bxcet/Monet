# Monet Files

`monet --files [folder or file]`, the folder button in Monet's Start, or **Files** in the menu of a right click on the
Start button. It runs as a process of its own ([ADR 7](adr/0007-files-in-its-own-process.md)) and works without the shell
running. File Explorer stays the default program for folders. Nothing is registered with Windows.

## Code

| Task | File |
|---|---|
| Reading folders, order, filter, watching for changes | `crates/monet-platform/src/listing.rs` |
| Folders of the user and drives | `crates/monet-platform/src/places.rs` |
| Copy, move, delete, rename, new folder, undo | `crates/monet-platform/src/fileops.rs` |
| Menu of Windows, properties, terminal | `crates/monet-platform/src/shellmenu.rs` |
| Cut, copy, paste, dragging | `crates/monet-platform/src/transfer.rs` |
| Thumbnails | `crates/monet-platform/src/icons.rs` (`IconSource::Thumbnail`) |
| Window, tabs, actions | `crates/monet-shell/src/files/mod.rs` |
| One folder view: history, selection, keys | `crates/monet-shell/src/files/pane.rs` |
| Archives: what is in them, packing | `crates/monet-platform/src/archive.rs` |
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
- **Archives are read by Windows.** It shows ZIP, 7z, RAR and TAR files as folders with ordinary paths (`trip.zip\day 1`), and `Op::Extract` copies out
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
- **A hit of a search** is an `Entry` whose `name` is the way from the open folder, such as `sub\file.txt`, and whose `text` is the end of it. So
  `Pane::path_of` and the selection need to know nothing about searching. Use `text` for what people see or type.
- The background of a list with hits takes no dropped files: a short drag would move a file up out of its folder.
- The preview reads one file at a time, on another thread, and never one that is only online.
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
| `Ctrl+Shift+N`, `Ctrl+H`, `Ctrl+A` | New folder, hidden files, select all |
| Letters | Go to the next name that begins with them |

A drag moves within a drive and copies between drives. `Ctrl` copies, `Shift` moves. What comes from another program is
copied unless `Shift` is held.

## Settings

`files.toml`, see [configuration.md](configuration.md). Colours and motion come from the shell's `config.toml`, which Files
reads and never writes.
