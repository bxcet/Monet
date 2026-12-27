# Wallpaper

**Settings > Wallpaper**. Off by default: Monet leaves the wallpaper alone until you let it choose.

## Two parts

| Part | Who draws | Cost |
|---|---|---|
| Pictures, folders, colours, gradients, generated pictures | Windows, from a file that Monet gives it | None after the change |
| Movement of generated pictures, the large clock | `monet --live-wallpaper <pid>`, a process of its own ([ADR 8](adr/0008-live-wallpaper-behind-the-icons.md)) | See [performance.md](performance.md) |

## Code

| Task | File |
|---|---|
| Reading, setting and restoring the wallpaper of Windows, noticing changes | `crates/monet-platform/src/desktop.rs` |
| When to stop moving | `crates/monet-platform/src/rest.rs` |
| What to show when, files for Windows | `crates/monet-shell/src/wallpaper/mod.rs` |
| The old wallpaper, and what Monet set since | `note.rs` in the same folder |
| Generated pictures | `scene.rs` |
| Finding the front of a picture | `depth.rs` |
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

## Order

A display with a wallpaper of its own shows that. All others show what the time of the day says, or the general one without times.
Slots begin at `sunrise`, `sunset` or a time such as `18:30`. The sun is that of the place in the weather settings, otherwise it
rises at 7 and sets at 19.

A folder shows its pictures by the clock, so all displays and every restart agree on whose turn it is.

## Depth

`depth.rs` looks for the sky: everything that is connected to the upper edge and changes only little from pixel to pixel. Small
islands in it, such as birds, count as sky. What is left stands before the clock. This takes about 70 ms, happens once for a picture, and
nothing leaves the computer. It suits landscapes, buildings and things before a plain background, and fails where the front touches the upper
edge in the colour of the sky, or where the sky is wild. Then the slider helps, or a mask of your own: a picture of the same shape
in which only the front is not transparent. Paint and Photos of Windows can remove the background of a picture and save such a file.

On a light picture the clock takes the dark tone of its colour.

## See a style

`MONET_SHEET=<file.bmp> cargo test -p monet-shell sheet_of -- --ignored` draws all styles into one picture, and
`MONET_PICTURE=<file> MONET_SHEET=<file.png> cargo test -p monet-shell front_of -- --ignored` shows what is taken for the front.
