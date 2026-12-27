# Wallpaper

**Settings > Wallpaper**. Off by default: Monet leaves the wallpaper alone until you let it choose.

## Two parts

| Part | Who draws | Cost |
|---|---|---|
| Pictures, folders, colours, gradients, generated pictures | Windows, from a file that Monet gives it | None after the change |
| Movement of generated pictures, videos, following the mouse, the large clock | `monet --live-wallpaper <pid>`, a process of its own ([ADR 8](adr/0008-live-wallpaper-behind-the-icons.md)) | See [performance.md](performance.md) |

## Code

| Task | File |
|---|---|
| Reading, setting and restoring the wallpaper of Windows, noticing changes | `crates/monet-platform/src/desktop.rs` |
| When to stop moving, where the mouse is on the desktop | `crates/monet-platform/src/rest.rs` |
| Videos | `crates/monet-platform/src/video.rs` ([ADR 9](adr/0009-videos-as-wallpaper.md)) |
| What to show when, files for Windows | `crates/monet-shell/src/wallpaper/mod.rs` |
| The old wallpaper, and what Monet set since | `note.rs` in the same folder |
| Generated pictures | `scene.rs` |
| The weather as a picture | `sky.rs` |
| Finding the front of a picture | `depth.rs`, with the model in `crates/monet-platform/src/subject.rs` |
| Painting the front | `paint.rs` |
| The clock | `clock.rs` |
| The process on the desktop | `live.rs` |
| Settings page | `page.rs` |

## Rules

- **The wallpaper of the user is never lost** (`note.rs`). Before the first change, `wallpaper-before.toml` notes what each display shows, and the
  pictures are copied to `wallpaper-before`: the original can be deleted, or be the cache of Windows that the next wallpaper overwrites.
  Turning the switch off brings it back, also later for displays that are not connected. Quitting Monet leaves the wallpaper as it is.
- **The last word is not Monet's.** The note also says what Monet has set. Whatever else a display shows is a choice that somebody made in
  Windows, in another program or while Monet was closed. Monet then turns its own wallpaper off, leaves that display alone, and
  gives the others their old one back.
- Only files with names that Monet makes are ever deleted from its folder `wallpaper`.
- Generated pictures have the size of the display, are drawn with 16 bits for each colour and written as PNG with invisible noise.
  Windows keeps PNG files as they are. JPEG files it compresses again, which shows steps in dark transitions.
- A generated picture brings its own colour, and the theme takes that colour (it is in the file name) and not one found in the
  picture. Otherwise theme and wallpaper would chase each other.
- Where the clock is the only thing that Monet draws, its window is only as large as the clock.
- Everything that moves stops while windows cover the display, a program has the whole screen, the battery saver is on, the computer is
  locked or the displays are off.
- Pictures are turned upright by what the camera noted (Exif), because Windows does so with wallpapers.

## Order

A display with a wallpaper of its own shows that. All others show what the time of the day says, or the general one without times.
Slots begin at `sunrise`, `sunset` or a time such as `18:30`. The sun is that of the place in the weather settings, otherwise it
rises at 7 and sets at 19.

A folder shows its pictures and videos by the clock, so all displays and every restart agree on whose turn it is.

## Weather

The source `weather` becomes the source `sky` that fits now: seven kinds of weather by day, at dusk (from half an hour before sunrise and
three quarters before sunset) and at night. It needs the weather switched on and a place, both in **Settings > Weather**, but not the
widget. Until the weather is known, the sky is clear. A report older than two hours gives way to the forecast for the hour. Its colours
come from `monet_material::sky`, and by day it is bright also in the dark theme.

## Following the mouse

With `parallax`, a picture is drawn 2.4 % larger than the display and moves against the mouse, the clock half as much. That is only done
with "Fill", "Stretch" and "Span", and only while the mouse is on the desktop itself. While it rests, Monet looks for it ten times in a second.

## Depth

**Settings > Wallpaper** has two ways to find the front.

**All but the sky**: `depth.rs` looks for the sky: everything that is connected to the upper edge and changes only little from pixel to pixel. Small
islands in it, such as birds, count as sky. What is left stands before the clock. This takes about 70 ms, happens once for a picture, and
nothing leaves the computer. It suits landscapes, buildings and things before a plain background, and fails where the front touches the upper
edge in the colour of the sky, or where the sky is wild. Then the slider helps, or a mask of your own: a picture of the same shape
in which only the front is not transparent. Paint and Photos of Windows can remove the background of a picture and save such a file.

**People and things**: a small model (U²-Net, 4.6 MB, part of the program) marks what stands out, and a guided filter lets the mark follow the edges in the
picture. Windows runs the model (`Windows.AI.MachineLearning`) on the processor, in a short process `monet --find-front <picture> <file>`, because it keeps the
memory until its process ends. That took 0.4 to 0.6 s for the pictures of Windows. The result is kept in `masks` as `….found.png`. The model sees
the picture with 320 x 320 pixels, so thin things such as hair and branches are rough. Abstract pictures can give anything, or nothing.

With **Settings > Desktop > Behind the front of the wallpaper** the widgets stand behind the same front. That works for pictures that Monet shows and that do not
follow the mouse. The clock does not have to be on.

**Paint the front yourself** opens an editor with a brush for what Monet found. The mask is kept in `masks` for this picture (by path and
size of the file). It goes before what Monet finds, but after a mask from a file. "Look for the sky again" and then "Done" delete it.

On a light picture the clock takes the dark tone of its colour.

## See a style

`MONET_SHEET=<file.bmp> cargo test -p monet-shell sheet_of_all_styles -- --ignored` draws all styles into one picture,
`MONET_SHEET=<file.png> cargo test -p monet-shell sheet_of_all_skies -- --ignored` every weather in every light, and
`MONET_PICTURE=<file> MONET_SHEET=<file.png> cargo test -p monet-shell front_of -- --ignored` shows what is taken for the front.
