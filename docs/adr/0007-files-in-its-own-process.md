# 7. The file manager runs in its own process

Date: 2026-12-27. Status: accepted.

## Problem

A file manager needs the context menu of Windows, and that menu loads libraries of other programs into the process:
archivers, cloud clients, drivers. A fault in one of them ends the process. In the shell that would take the taskbar away.
Property pages, thumbnails and drag and drop have the same problem to a lesser degree.

## Alternatives

- **In the shell** (as everything else, [ADR 3](0003-one-process-and-a-watchdog.md)): least memory, but the taskbar depends on
  code of strangers.
- **Window in the shell, menu in a helper**: the menu needs the window that owns it and the selected items, so nearly
  everything would have to pass between the processes.
- **Process of its own** (chosen).

## Decision

`monet --files` starts the same executable as a separate program with its own window, before the check for a running shell.
It shares the toolkit and reads the shell's colours from `config.toml`. It writes only `files.toml`. There is no channel
between both.

The process stays after its window was closed until its file operations are done, and as long as a library of another program
holds on to it.

## Trade-offs

- About 17 MiB more while a window is open, and nothing while none is.
- Colours changed in the shell reach an open window when it is activated.
- Each window is a process, so tabs cannot be dragged from one window to another.
- An open window keeps `monet.exe` in use. An installer has to close it for an update.
