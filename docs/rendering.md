# Rendering

Files in `crates/monet-ui/src`: `gfx.rs` (devices, text, bitmaps), `window.rs` (windows, loop,
pacing), `ui.rs` (frame and interaction).

## Devices and surfaces

- One Direct3D 11 device (single-threaded), one Direct2D device, one DirectComposition device.
  Hardware first, WARP (CPU) as fallback. `MONET_SOFTWARE` forces WARP.
- Each window has `WS_EX_NOREDIRECTIONBITMAP`, a composition target, one visual and one
  premultiplied BGRA surface the size of the client area.
- A frame redraws the whole surface of a dirty window, then commits. There is no partial redraw.
- Text is antialiased in grayscale, because the surfaces are translucent.

## Frame model

Immediate mode with retained interaction state. A view function lays out, draws and reads input in
one pass. `Memory` keeps hit regions, focus, springs, ripples, scroll and text-edit state.

1. Window procedures push `Event`s to a thread-local queue.
2. The loop drains the queue into `App::event`. Input is resolved against the regions of the last
   drawn frame. When an event produced an action (click, key, text), the shell draws that window
   before taking more input.
3. `App::frame` draws the windows that are dirty or whose wake time has passed, and returns `Animate`,
   `Wait(until)` or `Quit`.
4. `Memory::finish_frame` asks for another frame if something is still moving or changed.

While Windows runs a modal move or resize loop, an 8 ms timer keeps frames coming.

## Pacing

- `Animate`: `DwmFlush` (sleep 8 ms if it fails). The comment in `window.rs` says why
  `DCompositionWaitForCompositorClock` is not used.
- `Wait`: `MsgWaitForMultipleObjectsEx` until a message or the earliest wake time (clock text, caret
  blink, tooltip delay, stats sample). An idle shell draws nothing.
- Springs use the exact solution, so results do not depend on refresh rate. `dt` is capped at 0.1 s.

## Caches

| Cache | Limit | Cleared |
|---|---|---|
| Text and icon layouts | 400; older half dropped when full | `Gfx::trim` |
| Text formats and ellipsis signs | One per text style | With the device |
| Icon fill steps | 8 per icon and size | As layouts |
| App icon bitmaps (`monet-shell/src/cx.rs`) | 600, then all dropped | Tint change, device loss |

Fonts are compiled into the binary and loaded from memory. `Gfx::trim` also calls `ClearResources`
and `IDXGIDevice3::Trim`; the shell calls it 3 s after a panel closes and 1 s after settings closes.

Icons load on the `monet-icons` thread and fade in when they arrive.

## Device loss

When a frame fails and `GetDeviceRemovedReason` reports an error, the shell creates a new `Gfx`,
drops all bitmaps, re-attaches every window and reloads icons, avatar and artwork.

## Accessibility tree

Hit regions of the last frame, plus drawn text, become AccessKit nodes. It is built only after
assistive technology asked for it. See [accessibility.md](accessibility.md).
