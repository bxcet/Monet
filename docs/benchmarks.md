# Rendering comparison

Measured 2026-12-26 on Windows 11 build 26200, Ryzen 9 7900, RTX 3080, one 2560x1440 display at 144 Hz and 100 %.

## Method

Each program opens one 2560x56 window with the same scene: 12 rounded buttons, about 6 text labels, a pill and a
widget that grows for two seconds. Then nothing moves. Memory is sampled after 15 seconds, CPU from second 15 to
30. Medians of 3 runs, release builds, one program at a time. Sources and script: `benchmarks/render-compare/`, raw
data: `results.json`.

## Results

Memory in MiB.

| Variant | Private working set | Commit | Threads | GPU dedicated / shared | Exe | CPU megacycles in 15 s |
|---|---|---|---|---|---|---|
| Slint, software | 3.6 | 4.5 | 12 | 0 / 0 | 8.5 | 2.5 |
| iced, tiny-skia (software) | 4.5 | 6.0 | 34 | 0 / 0 | 2.7 | 0 |
| Slint, FemtoVG (OpenGL) * | 42 | 65.5 | 16 | 10 / 13 | 8.2 | 396 ** |
| egui, glow (OpenGL) * | 49.7 | 74.4 | 16 | 10 / 19 | 4.2 | 21 |
| iced, wgpu | 123 | 212 | 60 | 44 / 61 | 6.5 | 148 |
| Vello, wgpu | 128 | 690 | 35 | 496 / 47 | 5.9 | 110 |
| egui, wgpu | 129 | 405 | 41 | 228 / 46 | 8.4 | 119 |
| Vello, wgpu on DirectX 12 | 142 | 623 | 19 | 438 / 105 | 5.9 | 38 |

\* Window content did not show in screen captures, so correct drawing is not confirmed.
\*\* 13.8 in an earlier sweep; probably disturbed.

For comparison, the complete Monet shell (not the test scene) on its own renderer:

| Variant | Private working set | Commit | Threads | GPU dedicated / shared | Exe |
|---|---|---|---|---|---|
| Monet, Direct2D on the GPU | 18.4 | 63.8 | 49 | 13 / 2.1 | 2.6 |
| Monet, Direct2D on the CPU (WARP) | 11.9 | 18.9 | 21 | 0 / 0 | 2.6 |

This is not a like-for-like row. Monet does far more than the scene (media, audio, window and search services, icon
loading), so its numbers are an upper limit for the renderer.

## Reading

- wgpu costs over 120 MiB for one bar. That alone is the budget of the whole desktop.
- The software renderers of Slint and iced use the least memory of all. They were not chosen, because panels of up to
  700x800 with layered shapes have to move at 144 Hz, and because neither offers variable font axes, which carry
  Material's filled icons and emphasised type. Animation cost was not measured for them, so this is a judgement.
- Direct2D gives GPU drawing at a small fraction of the wgpu cost, and has a software mode without a second renderer
  (`MONET_SOFTWARE=1`).

## Not measured

Animation frame cost and hover latency of the other toolkits, other GPUs, other scale factors. GPUI was not tried.
Versions: iced 0.14.0, egui 0.38.1, Slint 1.19.1, Vello 0.12.1.
