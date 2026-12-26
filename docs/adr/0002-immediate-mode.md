# 2. Immediate-mode views with retained interaction state

Date: 2026-12-26. Status: accepted.

## Problem

Views change with live data (windows, media, volume). A retained widget tree needs code that keeps the tree
and the data in step, and memory for every node.

## Alternatives

- Retained tree with diffing, as in Xilem or React-like toolkits.
- Retained tree with manual updates, as in Win32 or GTK.
- Immediate mode (chosen): a view is one function that lays out, draws and reads input.

## Decision

`Memory` keeps what outlives a frame: hit regions, focus, springs, ripples, scroll offsets and text carets,
all keyed by a hashed id. Input is resolved against the regions of the last frame. The same list becomes the
accessibility tree.

## Trade-offs

- A view runs in full for each frame. This is cheap because frames happen only when something is dirty; see
  the frame times in `docs/performance.md`.
- A state change may come after part of the frame was drawn, so an action always triggers one more frame.
- Layout is written by hand by cutting rectangles. This is compact but gives no automatic reflow.

## Migration

A view that outgrows this can keep its own model and still draw through `Ui`.
