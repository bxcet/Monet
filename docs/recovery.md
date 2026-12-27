# Recovery

With **Settings > Taskbar > Replace the Windows taskbar** on, Monet hides the Windows taskbar while it
runs. With **Settings > Desktop > Icons of Monet on the desktop** on, it hides the icons that Explorer has there. The first is on by default, except in safe mode, the second is off. Monet
never stops Explorer. It changes taskbar auto-hide and "Show desktop icons", and puts the previous values back.

## Getting the taskbar and the icons back

Try these in order.

1. Press **Ctrl+Alt+Shift+R**. The watchdog restores the taskbar, asks Monet to quit, and brings back the icons. If Monet is
   still running after 3 seconds, the watchdog ends it.
2. Run `monet-recovery.exe` (same as `monet-recovery.exe --restore`), from the Monet folder. It
   works whether or not Monet is running. A running Monet may hide the taskbar again.
3. Without Monet's files: press **Ctrl+Shift+Esc**, end `monet.exe` and `monet-recovery.exe`. Then
   end "Windows Explorer" and use **Run new task** > `explorer.exe`. The taskbar returns. If it
   still hides itself, turn off **Settings > Personalisation > Taskbar > Taskbar behaviours >
   Automatically hide the taskbar**. For the icons, right-click the desktop and choose **View > Show desktop icons**.

`monet-recovery.exe --status` shows the saved state, the current auto-hide flags and whether each
taskbar is visible.

## What happens on its own

- Monet exits normally: it restores the taskbar and the icons.
- Monet crashes or is killed: the watchdog sees the process end and restores both.
- Icons that were hidden before Monet hid them stay hidden.
- Monet and the watchdog both die (or power is lost): run `monet-recovery.exe`, or start Monet
  again, which restores first and then hides.
- Monet fails to stay up for 60 seconds three starts in a row: the next start is in safe mode.

## What is stored

In `%LOCALAPPDATA%\Monet`, or the folder named by the `MONET_HOME` environment variable:

| File | Contents |
|---|---|
| `taskbar.state` | The `ABM_GETSTATE` flags from before hiding. Present only while the taskbar is hidden. |
| `icons.state` | Empty. Present only while Monet has hidden the icons of Explorer. |
| `crash.marker` | Count of starts that neither exited cleanly nor lasted 60 seconds. |
| `recovery.log` | Hide, restore and watchdog events. Starts over after 64 KB. |

If `MONET_HOME` is set for Monet, set it the same way when running `monet-recovery.exe` by hand.

## Limits

- Ctrl+Alt+Shift+R needs a running watchdog. If another program owns the combination, the watchdog
  logs it and keeps watching.
- The quit request goes to a top-level window of class `MonetMain` belonging to the watched process.
