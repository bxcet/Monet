# Theme development

There are no theme files and no theme packs. A theme is a `Scheme` computed from a few settings.

## Inputs (`SchemeSpec`)

| Input | From |
|---|---|
| Seed colour | Wallpaper (if `wallpaper-color` and it is a readable picture), else `appearance.accent` |
| Variant | `appearance.variant` (nine) |
| Dark | `appearance.mode`; `auto` follows the Windows app theme |
| Contrast | `appearance.contrast` |
| Pure black | `appearance.oled-black` |

`Scheme::new` uses the `material-colors` crate. OLED black sets the background roles to black and
moves the other containers part of the way. A theme change fades over a spring.

The Windows accent colour is not used.

## Other schemes

- Now Playing widget and panel use a scheme seeded from the album artwork.
- Settings previews each variant with its own scheme.

## Changing the look

| Change | Where |
|---|---|
| Add an accent swatch | `ACCENTS` in `monet-shell/src/settings.rs` |
| Add a variant | `Variant` and its mapping in `monet-material/src/scheme.rs` (limited to what `material-colors` offers) |
| Add a colour role | the `scheme!` list in `scheme.rs` |
| Themed icon recolouring | `monet-shell/src/tint.rs` (`primary_container` and `on_primary_container`) |
| Radii, type, springs | `monet-material/src/lib.rs`, `spring.rs` |

`text_stays_readable_in_every_variant` in `scheme.rs` checks contrast of the main text/background
pairs for every variant. Run `cargo test -p monet-material` after colour changes.
