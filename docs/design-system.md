# Design system

How `monet-ui` applies Material. Token values and their sources: [material-tokens.md](material-tokens.md).

## Sources of truth

| What | Where |
|---|---|
| Colour roles | `monet_material::Scheme` |
| Type roles (15, plus `emphasized()`) | `monet_material::text` |
| Corner radii | `monet_material::shape` |
| State layer opacities | `monet_material::state` |
| Springs | `monet_material::motion` |

## Components (`crates/monet-ui/src/components.rs`)

All are methods on `Ui`.

| Component | Notes |
|---|---|
| `button` | `Emphasis`: `Filled`, `Tonal`, `Outlined`, `Plain`; optional icon |
| `icon_button` | Optional toggle state, which changes shape, colour and icon fill |
| `switch`, `switch_visual` | 52 x 32; the second draws the look for a row that is clickable as a whole |
| `slider` | Thick track, thin handle; drag, wheel and arrow keys |
| `choice` | Connected button group |
| `search_bar` | Pill with icon, text field and clear button |
| `group_shape` | Corners for rows of a grouped list |
| `row_content` | Icon, title and optional subtitle of a row |
| `press_morph` | Corner radius that tightens while pressed |
| `button_width` | Width a `button` needs |

Drawing primitives in `ui.rs`: `fill`, `stroke`, `circle`, `line`, `arc`, `wave`, `shadow`, `text`,
`paragraph`, `icon`, `image`, `edit`, `scroll`.

Menus, empty states, the calendar and the player are app views (`monet-shell/src/panels.rs`), not
toolkit components.

## Shape morphs

- `press_morph` springs the radius (`FAST_SPATIAL`) from rest to pressed. `FULL` is clamped to half
  the shorter side first so that the change is visible.
- Containers change shape with state: the Start button, a widget whose panel is open, a selected
  icon button, segment or card.
- A panel grows out of the widget that opened it, with size and radius on one spring.

## State layers

`Ui::state_layer` draws in the content colour: hover (8 %), a press ripple (10 %) and a focus ring in
`secondary` for keyboard focus. With reduced motion the ripple becomes a flat tint.

## Motion

| Kind | Springs | Use |
|---|---|---|
| Spatial (may overshoot) | `FAST_`, `DEFAULT_`, `SLOW_SPATIAL` | Position, size, shape |
| Effects (no overshoot) | `FAST_`, `DEFAULT_`, `SLOW_EFFECTS` | Colour, opacity |

`ui.spring(id, channel, target, spec)` keeps velocity when retargeted, so animations can be
interrupted. The user's animation speed scales time; reduced motion snaps to the target. A few call
sites use their own critically damped `SpringSpec`.

## Type and icons

Google Sans Flex with the `ROND` axis at 100 and tabular figures. Icons are Material Symbols Rounded
glyphs listed in `crates/monet-ui/src/icons.rs`; their `FILL` axis animates.
