# 3. One process and a separate watchdog

Date: 2026-12-26. Status: accepted.

## Problem

Widgets, panels and providers could each be a process. That isolates crashes and costs memory and IPC. But a
shell that hides the Windows taskbar must never leave the user without one.

## Decision

Everything runs in `monet.exe`. `monet-recovery.exe` runs beside it, waits for the end of the process, holds
the emergency hot key and restores the Windows taskbar. It uses no COM and no graphics.

Explorer is never stopped. Hiding uses the auto-hide state and `ShowWindow`; both are undone. The original
state goes to disk before anything changes.

## Trade-offs

A crash in one widget ends the shell. The watchdog brings Windows back within milliseconds, and three crashes
in a row lead to safe mode. Third-party extensions will need their own process; they are not implemented.

## Migration

The file manager is the first exception: [ADR 7](0007-files-in-its-own-process.md).

Providers already talk to the interface through snapshots and a wake-up call, which fits a process boundary.
