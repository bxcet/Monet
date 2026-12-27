# 9. Videos as a wallpaper

Date: 2026-12-27. Status: accepted.

## Problem

A video wallpaper should cost as little as a video can, make no sound, not keep the computer awake, and take no memory while nobody
sees it.

## Alternatives

- **Read each picture and draw it** (`IMFSourceReader`): full control, but Monet would have to keep the time, repeat, and wake up for
  every picture.
- **Media engine that Monet copies pictures from**: the engine keeps the time, but Monet still wakes up for every picture.
- **Media engine with a swap chain of its own** (chosen): Windows decodes on the graphics card and hands the pictures to the compositor.
  The loop of Monet sleeps.

## Decision

`monet-platform/src/video.rs` opens the file, and `monet-shell/src/wallpaper/live.rs` puts the swap chain under the clock.
Three things did not work as one would expect, and shaped the code:

- **The engine plays muted sound as silence.** `MF_MEDIA_ENGINE_FORCEMUTE` and deselecting the stream both leave an active audio
  stream, which keeps the computer from sleeping. So the engine gets a source that has pictures only (`Pictures`), through the extension
  interface that is meant for own sources. The engine still opens an audio session, which stays inactive.
- **The memory of the swap chain stays until the process ends**, about 40 MiB for each video at 1280x720. So the process on the desktop ends
  when it has played a video and nobody has seen the desktop for 30 seconds. The shell starts a new one two seconds later, which
  opens no video until the desktop is seen again. The still picture under it is the first picture of the video, so it starts without
  a jump.
- **Opening a file can wait for a disk.** It happens on another thread, because the windows on the desktop share their input with Explorer.

The first picture comes from the same engine, and not from a thumbnail, so turned videos and colours look the same in both.

## Trade-offs

- After a longer time under other windows, a video starts from its beginning.
- While the new process starts, the clock is missing for about two seconds. Nobody sees the desktop then.
- An entry "monet" without sound can show in the volume mixer of Windows.
- Which files play depends on Windows. AV1 and HEVC can need an extension from the Microsoft Store. Monet says so when a file cannot be played.
