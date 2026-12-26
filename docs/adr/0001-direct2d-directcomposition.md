# 1. Draw with Direct2D, DirectWrite and DirectComposition

Date: 2026-12-26. Status: accepted.

## Problem

The shell is on screen all day. It needs very low idle memory, no idle rendering, crisp text with variable
font axes, transparency per pixel, and frames at the refresh rate while something moves.

## Alternatives

- **iced, egui, Slint, Vello with wgpu**: measured, see `docs/benchmarks.md`.
- **GPUI**: built for one large editor window; no benefit here over the choices above.
- **Own toolkit on Direct2D and DirectComposition** (chosen).

## Reasoning

- The system already contains these libraries, so they add nothing to the executable and share memory
  with every other program that uses them.
- DirectComposition windows have no redirection bitmap and draw nothing when nothing changes.
- DirectWrite handles variable fonts, fallback fonts, emoji and right-to-left text.
- Direct2D falls back to WARP, the software device of Windows, without a second renderer.

## Trade-offs

Every component is ours to write, and the renderer runs on Windows only. The first is wanted: Material 3
Expressive needs shapes and motion that no toolkit offers. The second is the scope of the project.

## Performance

Measured in `docs/performance.md`.

## Migration

Views call `Ui` only. `gfx.rs` and the drawing methods in `ui.rs` are the only code that knows Direct2D.
