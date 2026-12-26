# Material 3 tokens for Monet Shell

Collected 2026-12-26. Units: dp (map 1dp = 1 DIP in Direct2D), sp for type. "not found" means no official number was located. Nothing was compiled or run.

Source revisions:

| Key | Repository | Commit (date) |
|---|---|---|
| AX | github.com/androidx/androidx, branch androidx-main | d50d12f162 (2026-12-25) |
| MDC | github.com/material-components/material-components-android | 3271f491bc (2026-12-23) |
| MCU | github.com/material-foundation/material-color-utilities | e7dd2e6b54 (2026-12-10) |
| GF | github.com/google/fonts | main |
| MDI | github.com/google/material-design-icons | 10ecc14790 (2026-10-23) |

`TOK/` = AX `compose/material3/material3/src/commonMain/kotlin/androidx/compose/material3/tokens/`, `M3/` = its parent folder.

## 1. Type scale

Source: `TOK/TypeScaleTokens.kt`, weights in `TOK/TypefaceTokens.kt` (Regular 400, Medium 500, SemiBold 600, Bold 700). Baseline family in the tokens is Roboto Flex.

| Role | Size | Line height | Tracking | Weight | Emphasized weight |
|---|---|---|---|---|---|
| displayLarge | 57 | 64 | -0.25 | 400 | 500 |
| displayMedium | 45 | 52 | 0 | 400 | 500 |
| displaySmall | 36 | 44 | 0 | 400 | 500 |
| headlineLarge | 32 | 40 | 0 | 400 | 500 |
| headlineMedium | 28 | 36 | 0 | 400 | 500 |
| headlineSmall | 24 | 32 | 0 | 400 | 500 |
| titleLarge | 22 | 28 | 0 | 400 | 500 |
| titleMedium | 16 | 24 | 0.15 | 500 | 700 |
| titleSmall | 14 | 20 | 0.1 | 500 | 700 |
| bodyLarge | 16 | 24 | 0.5 | 400 | 500 |
| bodyMedium | 14 | 20 | 0.25 | 400 | 500 |
| bodySmall | 12 | 16 | 0.4 | 400 | 500 |
| labelLarge | 14 | 20 | 0.1 | 500 | 700 |
| labelMedium | 12 | 16 | 0.5 | 500 | 700 |
| labelSmall | 11 | 16 | 0.5 | 500 | 700 |

Emphasized roles keep size, line height and tracking. Display, headline and titleLarge use the "Brand" face; the others use "Plain".

## 2. Shape scale

Source: `TOK/ShapeTokens.kt`.

| Token | dp |
|---|---|
| none | 0 |
| extra-small | 4 |
| small | 8 |
| medium | 12 |
| large | 16 |
| large-increased | 20 |
| extra-large | 28 |
| extra-large-increased | 32 |
| extra-extra-large | 48 |
| full | height / 2 (circle) |

Directional: extra-small-top (4,4,0,0), large-top (16,16,0,0), large-start (16,0,0,16), large-end (0,16,16,0), extra-large-top (28,28,0,0). Order: top-left, top-right, bottom-right, bottom-left.

## 3. State layers and disabled

Source: `TOK/StateLayerTokens.kt` and component token files. A state layer is the content colour painted over the container at this alpha.

| State | Opacity |
|---|---|
| hover | 0.08 |
| focus | 0.10 |
| pressed | 0.10 |
| dragged | 0.16 |
| disabled content (label, icon) | 0.38 |
| disabled button container | 0.10 (FilledButton, OutlinedButton) |
| disabled switch track, slider inactive track | 0.12 |
| disabled filled text field container | 0.04 |
| scrim | 0.32 (`TOK/ScrimTokens.kt`) |

## 4. Motion

### 4.1 Springs (use these for expressive UI)

Sources: `TOK/ExpressiveMotionTokens.kt`, `TOK/StandardMotionTokens.kt`; used by `M3/MotionScheme.kt`. Damping is the damping ratio. Stiffness is for unit mass: damping coefficient c = 2 * ratio * sqrt(stiffness).

| Spring | Expressive ratio / stiffness | Standard ratio / stiffness |
|---|---|---|
| fast spatial | 0.6 / 800 | 0.9 / 1400 |
| default spatial | 0.8 / 380 | 0.9 / 700 |
| slow spatial | 0.8 / 200 | 0.9 / 300 |
| fast effects | 1.0 / 3800 | 1.0 / 3800 |
| default effects | 1.0 / 1600 | 1.0 / 1600 |
| slow effects | 1.0 / 800 | 1.0 / 800 |

Spatial = position, size, shape (may overshoot). Effects = colour, opacity (never overshoots).

### 4.2 Durations (ms)

Source: `TOK/MotionTokens.kt`.

| Group | 1 | 2 | 3 | 4 |
|---|---|---|---|---|
| short | 50 | 100 | 150 | 200 |
| medium | 250 | 300 | 350 | 400 |
| long | 450 | 500 | 550 | 600 |
| extra-long | 700 | 800 | 900 | 1000 |

### 4.3 Easing (cubic-bezier x1, y1, x2, y2)

| Name | Points |
|---|---|
| emphasized | 0.2, 0, 0, 1 |
| emphasized decelerate | 0.05, 0.7, 0.1, 1 |
| emphasized accelerate | 0.3, 0, 0.8, 0.15 |
| standard | 0.2, 0, 0, 1 |
| standard decelerate | 0, 0, 0, 1 |
| standard accelerate | 0.3, 0, 1, 1 |
| legacy | 0.4, 0, 0.2, 1 |
| legacy decelerate | 0, 0, 0.2, 1 |
| legacy accelerate | 0.4, 0, 1, 1 |
| linear | 0, 0, 1, 1 |

The single-cubic "emphasized" equals "standard" in this file. The two-segment emphasized path curve: not found in these tokens.

## 5. Elevation and surface roles

Levels (`TOK/ElevationTokens.kt`): 0 = 0, 1 = 1, 2 = 3, 3 = 6, 4 = 8, 5 = 12 dp.

| Component | Container role | Level | Token file |
|---|---|---|---|
| window / app background | surface | 0 | - |
| nav rail | surface | 0 | NavigationRailCollapsed/Expanded |
| modal expanded rail | surfaceContainer | 2 | NavigationRailExpanded |
| menu (baseline) | surfaceContainer | 2 | Menu |
| expressive vertical menu | surfaceContainerLow (standard) | 2 | StandardMenu, SegmentedMenu |
| dialog | surfaceContainerHigh | 3 | Dialog |
| search bar, search view | surfaceContainerHigh | 3 | SearchBar, SearchView |
| bottom sheet | surfaceContainerLow | 1 | SheetBottom |
| elevated card | surfaceContainerLow | 1 | ElevatedCard |
| filled card | surfaceContainerHighest | 0 | FilledCard |
| outlined card | surface + 1dp outlineVariant | 0 | OutlinedCard |
| rich tooltip | surfaceContainer | 2 | RichTooltip |
| snackbar | inverseSurface | 3 | Snackbar |
| FAB | primaryContainer | 3 | FabPrimaryContainer |

## 6. Components

All from `TOK/<Name>Tokens.kt` unless noted. Spacing tokens resolved through `TOK/MeasurementTokens.kt` (Space25=2, 50=4, 75=6, 100=8, 125=10, 150=12, 175=14, 200=16, 300=24, 400=32, 600=48, 800=64, 900=72).

### 6.1 Common buttons (ButtonXSmall ... ButtonXLarge)

| Size | Height | Side padding | Icon | Icon gap | Label type | Square radius | Pressed radius | Selected (round start / square start) | Outline width |
|---|---|---|---|---|---|---|---|---|---|
| XS | 32 | 12 | 20 | 4 | labelLarge | 12 | 8 | 12 / full | 1 |
| S | 40 | 16 | 20 | 8 | labelLarge | 12 | 8 | 12 / full | 1 |
| M | 56 | 24 | 24 | 8 | titleMedium | 16 | 12 | 16 / full | 1 |
| L | 96 | 48 | 32 | 12 | headlineSmall | 28 | 16 | 28 / full | 2 |
| XL | 136 | 64 | 40 | 16 | headlineLarge | 28 | 16 | 28 / full | 3 |

Round shape = full. Pressing morphs to the pressed radius (use fast spatial spring).

| Style | Container / content | Toggle unselected | Toggle selected | Level |
|---|---|---|---|---|
| filled | primary / onPrimary | surfaceContainer / onSurfaceVariant | primary / onPrimary | 0 |
| tonal | secondaryContainer / onSecondaryContainer | same | secondary / onSecondary | 0 |
| elevated | surfaceContainerLow / primary | same | primary / onPrimary | 1 |
| outlined | none, outlineVariant border / onSurfaceVariant | same | inverseSurface / inverseOnSurface | 0 |
| text | none / primary | - | - | 0 |

### 6.2 Icon buttons (IconButtonXSmall ... XLarge)

Width = icon + 2 x side space (width columns below are computed from that).

| Size | Height | Icon | Narrow side / width | Default side / width | Wide side / width | Square radius | Pressed radius |
|---|---|---|---|---|---|---|---|
| XS | 32 | 20 | 4 / 28 | 6 / 32 | 10 / 40 | 12 | 8 |
| S | 40 | 24 | 4 / 32 | 8 / 40 | 14 / 52 | 12 | 8 |
| M | 56 | 24 | 12 / 48 | 16 / 56 | 24 / 72 | 16 | 12 |
| L | 96 | 32 | 16 / 64 | 32 / 96 | 48 / 128 | 28 | 16 |
| XL | 136 | 40 | 32 / 104 | 48 / 136 | 72 / 184 | 28 | 16 |

Selected shape: same rule as common buttons. Outline widths 1/1/1/2/3.

| Style | Default | Toggle unselected | Toggle selected |
|---|---|---|---|
| standard | icon onSurfaceVariant | onSurfaceVariant | primary |
| filled | primary / onPrimary | surfaceContainer / onSurfaceVariant | primary / onPrimary |
| tonal | secondaryContainer / onSecondaryContainer | same | secondary / onSecondary |

### 6.3 Button groups

| Property | Value | Source |
|---|---|---|
| standard (S) height / gap | 40 / 12 | StandardButtonGroupSmall |
| pressed item width growth | 15% (neighbours compress) | same; `M3/ButtonGroup.kt` ExpandedRatio=0.15 |
| connected (S) height / gap | 40 / 2 | ConnectedButtonGroupSmall |
| connected outer shape | full | same |
| connected inner corner: rest / pressed / selected | 8 / 4 / 50% (full) | same |
| connected values for XS, M, L, XL | not found in Compose tokens | |

### 6.4 Segmented button (legacy; expressive prefers connected group)

OutlinedSegmentedButton: height 40, shape full, 1dp `outline`, icon 18, labelLarge. Selected secondaryContainer / onSecondaryContainer; unselected onSurface.

### 6.5 Switch (Switch)

| Property | Value |
|---|---|
| track | 52 x 32, full, 2dp outline |
| handle unselected / selected / pressed | 16 / 24 / 28 diameter |
| handle with icon (unselected) | not found in token file |
| icon | 16 |
| state layer | 40 circle |
| selected | track primary, handle onPrimary, icon onPrimaryContainer (token file notes this icon value is outdated) |
| unselected | track surfaceContainerHighest, outline and handle `outline`, icon surfaceContainerHighest |

### 6.6 Slider

Sources: `TOK/SliderTokens.kt`; sizes from MDC `lib/java/com/google/android/material/slider/res/values/` (dimens / tokens xml).

| Size | Track height | Handle height | Outer track corner | Inset icon |
|---|---|---|---|---|
| XS | 16 | 44 | 8 | - |
| S | 24 | 44 | 8 | - |
| M | 40 | 44 | 12 | 24 |
| L | 56 | 68 | 16 | 24 |
| XL | 96 | 108 | 28 | 32 |

| Common | Value |
|---|---|
| handle width / pressed width | 4 / 2, full radius |
| handle gap (each side) | 6 |
| inside track corner (next to gap) | 2 (MDC styles.xml) |
| stop indicator | 4 diameter, 4 from track end |
| active / inactive / handle | primary / secondaryContainer / primary |
| stop on active / inactive | onPrimary / onSecondaryContainer |
| value bubble | inverseSurface / inverseOnSurface, labelLarge, 12 above |

Compose's XS token track is 16 high; its corner token is "full" whereas MDC uses 8.

### 6.7 Checkbox and radio

| | Checkbox | Radio |
|---|---|---|
| size | 18 box, corner 2 | 20 icon |
| state layer | 40 | 40 |
| outline | 2 unselected, 0 selected | - |
| selected | primary box, onPrimary check | primary |
| unselected | onSurfaceVariant outline | not found |
| error | error / onError | - |

### 6.8 Chips (AssistChip, FilterChip, InputChip, SuggestionChip)

Height 32, corner 8, labelLarge, icon 18, avatar 24 (full). Unselected: 1dp outlineVariant, label onSurfaceVariant (assist: onSurface). Selected: secondaryContainer / onSecondaryContainer, no outline. Elevated: surfaceContainerLow, level 1. Spacing between elements 8 (`M3/Chip.kt`).

### 6.9 Text fields

| Property | Filled | Outlined |
|---|---|---|
| min height / min width (`M3/TextFieldDefaults.kt`) | 56 / 280 | 56 / 280 |
| shape | extra-small top (4,4,0,0) | 4 |
| container | surfaceContainerHighest | none |
| indicator / outline | 1 rest, 2 focus; onSurfaceVariant | 1; `outline` |
| input / label / supporting | bodyLarge / bodyLarge / bodySmall | same |
| icons | 24 | 24 |
| caret, error | primary, error | primary, error |

### 6.10 Search bar and search view (SearchBar, SearchView)

| Property | Value |
|---|---|
| bar height / shape | 56 / full |
| colour / level | surfaceContainerHigh / 3 |
| leading, trailing space; icon-label gap | 16 |
| icon / avatar | 24 / 30 |
| text | bodyLarge; input onSurface, hint onSurfaceVariant |
| contained style margins | 24 sides (bar), 12 in search view |
| docked view | corner 28, header 56 |
| contained docked view | bar full, results corner 12, bar-results gap 2, background surfaceContainerLow |
| full-screen view | corner 0, header 72 |

### 6.11 Menus

| Property | Baseline (Menu, `M3/Menu.kt`) | Expressive vertical (SegmentedMenu) |
|---|---|---|
| container corner | 4 | 16 (active group 24, inactive 8) |
| group gap / padding | - | 2 / 4 |
| item height | not found | 44 |
| item corner | 0 | 4; first/last outer 12, their inner 4; selected 12 |
| horizontal padding | 12 | 16 (leading and trailing); gap between elements 12 |
| vertical padding | - | 8 |
| icons | not found | 20 |
| label / supporting | not found | bodyLarge / bodyMedium |
| width min / max | 112 / 280 | 112 / 280 |

Expressive colours (StandardMenu): container and items surfaceContainerLow, label onSurface, icons onSurfaceVariant, selected item tertiaryContainer / onTertiaryContainer. VibrantMenuTokens is the tertiary-container variant.

### 6.12 Lists (List)

| Property | Value |
|---|---|
| heights one / two / three line | 56 / 72 / 88 |
| side padding / top-bottom / element gap | 16 / 10 / 12 |
| expressive segmented gap | 2 |
| expressive item corner: rest / hover / focus, pressed, selected, dragged | 4 / 12 / 16 |
| segmented outer corner of first/last item | 16 (container "large") |
| icon (baseline / expressive) | 24 / 20 |
| avatar / image | 40 full / 56 |
| text | label bodyLarge onSurface, supporting bodyMedium onSurfaceVariant, overline and trailing labelSmall |
| selected | secondaryContainer / onSecondaryContainer |
| divider | 1dp outlineVariant, 16 inset |

### 6.13 Navigation rail (NavigationRail*)

| Property | Value |
|---|---|
| collapsed width / narrow | 96 / 80 |
| expanded width min / max | 220 / 360 |
| top space / item gap | 44 / 4 |
| vertical item indicator (collapsed) | 56 x 32, full; icon-label gap 4; labelMedium |
| horizontal item indicator (expanded) | height 56, full; side padding 16; icon-label gap 8; labelLarge |
| item height / short | 64 / 56 |
| icon | 24 |
| active | indicator secondaryContainer, icon onSecondaryContainer, label secondary |
| inactive | onSurfaceVariant |
| modal expanded | surfaceContainer, corner 16, level 2 |

### 6.14 Dialog, tooltips, snackbar

| Property | Value |
|---|---|
| dialog corner / colour / level | 28 / surfaceContainerHigh / 3 |
| dialog width min / max; padding | 280 / 560; 24 (20 with precision pointer) (`M3/AlertDialog.kt`) |
| dialog title / body / actions | headlineSmall onSurface / bodyMedium onSurfaceVariant / labelLarge primary |
| dialog icon; title bottom space; button gap | 24 secondary; 16; 8 |
| plain tooltip | inverseSurface / inverseOnSurface, corner 4, padding 8 x 4, min 40 x 24, bodySmall, gap 4; max width 200 in `M3/Tooltip.kt` (token says 320) |
| rich tooltip | surfaceContainer, corner 12, level 2, max width 320, side padding 16 |
| snackbar | inverseSurface, corner 4, level 3, height 48 (two-line 68), max width 600, side padding 16, vertical 14; action inversePrimary |

### 6.15 Cards, FAB, bottom sheet

Cards: corner 12, icon 24; colours in section 5.

| FAB | Size | Corner | Icon |
|---|---|---|---|
| small (legacy) | 40 | 12 | 24 |
| baseline | 56 | 16 | 24 |
| medium | 80 | 20 | 28 |
| large | 96 | 28 | 36 |
| extended small | height 56, padding 16, gap 8 | 16 | 24 |

Bottom sheet: top corner 28, drag handle 32 x 4 onSurfaceVariant.

### 6.16 Progress, including wavy

Sources: `TOK/LinearProgressIndicatorTokens.kt`, `CircularProgressIndicatorTokens.kt`, `M3/WavyProgressIndicator.kt`.

| Property | Linear | Circular |
|---|---|---|
| size | wave container 10 high, flat 4; default width 240 | 40 flat, 48 wavy |
| indicator / track thickness | 4 / 4 | 4 / 4 |
| indicator-track gap | 4 | 4 |
| wave amplitude | 3 | 1.6 |
| wavelength determinate / indeterminate | 40 / 20 | 15 / not found |
| wave speed | one wavelength per second | same |
| stop indicator | 4, trailing space 0 | - |
| colours | primary on secondaryContainer, round caps | same |

### 6.17 Scrollbar

No Material 3 scrollbar spec or token file found. Choose your own (approximation).

## 7. Colour roles

### 7.1 Tonal Spot, spec 2021, contrast 0

Sources: MCU `typescript/dynamiccolor/color_spec_2021.ts`, `dynamic_scheme.ts`; cross-check `TOK/ColorLightTokens.kt`, `ColorDarkTokens.kt`.

Palettes (seed hue h): primary (h, chroma 36), secondary (h, 16), tertiary (h+60, 24), neutral (h, 6), neutralVariant (h, 8), error (MCU default error palette; numbers not extracted here).

| Role | Palette | Light | Dark |
|---|---|---|---|
| primary | P | 40 | 80 |
| onPrimary | P | 100 | 20 |
| primaryContainer | P | 90 | 30 |
| onPrimaryContainer | P | 30 | 90 |
| inversePrimary | P | 80 | 40 |
| surfaceTint | P | 40 | 80 |
| secondary | S | 40 | 80 |
| onSecondary | S | 100 | 20 |
| secondaryContainer | S | 90 | 30 |
| onSecondaryContainer | S | 30 | 90 |
| tertiary | T | 40 | 80 |
| onTertiary | T | 100 | 20 |
| tertiaryContainer | T | 90 | 30 |
| onTertiaryContainer | T | 30 | 90 |
| error | E | 40 | 80 |
| onError | E | 100 | 20 |
| errorContainer | E | 90 | 30 |
| onErrorContainer | E | 30 | 90 |
| primary/secondary/tertiaryFixed | P/S/T | 90 | 90 |
| ...FixedDim | P/S/T | 80 | 80 |
| on...Fixed | P/S/T | 10 | 10 |
| on...FixedVariant | P/S/T | 30 | 30 |
| background, surface | N | 98 | 6 |
| onBackground, onSurface | N | 10 | 90 |
| surfaceDim | N | 87 | 6 |
| surfaceBright | N | 98 | 24 |
| surfaceContainerLowest | N | 100 | 4 |
| surfaceContainerLow | N | 96 | 10 |
| surfaceContainer | N | 94 | 12 |
| surfaceContainerHigh | N | 92 | 17 |
| surfaceContainerHighest | N | 90 | 22 |
| surfaceVariant | NV | 90 | 30 |
| onSurfaceVariant | NV | 30 | 80 |
| outline | NV | 50 | 60 |
| outlineVariant | NV | 80 | 30 |
| inverseSurface | N | 20 | 90 |
| inverseOnSurface | N | 95 | 20 |
| shadow, scrim | N | 0 | 0 |

Note: Compose's static baseline tokens use tone 10 for light on*Container; MCU dynamic colour uses 30. These are nominal tones: MCU can adjust them for contrast ratios and tone-delta pairs, so use the library, not this table, at run time.

### 7.2 What spec 2025 changes (Tonal Spot, phone)

Source: MCU `color_spec_2025.ts`, `dynamic_scheme.ts`. MCU TypeScript still defaults to spec 2021; 2025 is opt-in. 2025 covers only Neutral, TonalSpot, Vibrant and Expressive; other variants fall back to 2021.

| Item | 2025 |
|---|---|
| palettes | primary chroma 26 dark, 32 light; secondary 16; neutral 5; neutralVariant 8.5 (5 x 1.7); error 60; tertiary chroma/hue rule: see source (not extracted) |
| surface light / dark | 98 (99 if yellow hue) / 4 |
| surfaceDim | 87 (90 yellow) / 4 |
| surfaceBright | 98 (99) / 18 |
| containerLowest | 100 / 0 |
| containerLow | 96 (98) / 6 |
| container | 94 (96) / 9 |
| containerHigh | 92 (94) / 12 |
| containerHighest | 90 (92) / 15 |
| primary | light: highest-chroma tone; dark: 80 |
| primaryContainer | light: highest-chroma tone capped at 90; dark: minimum-chroma tone clamped 35..93 |
| secondaryContainer | 90 / 25 |
| on* colours | no fixed tone: solved for contrast against their background (6:1 for onPrimary, onPrimaryContainer) |
| outline / outlineVariant | contrast 3 / 1.5 against surface, chroma-boosted neutral (multiplier 1.7 region) |
| new roles | primaryDim, secondaryDim, tertiaryDim, errorDim |

## 8. Android system UI observations

| Item | Value | Status / source |
|---|---|---|
| QS tile height | 72 | verified: AOSP `frameworks/base` main, SystemUI `qs/panels/ui/compose/infinitegrid/CommonTile.kt` |
| QS tile inactive corner | 50 (pill) | verified, same |
| QS tile active corner | 24 (animated) | verified, `Tile.kt` |
| QS active icon-target corner | 16 | verified, `Tile.kt` |
| QS tile padding / gap / icon / large-tile icon / toggle target | 8 / 6 / 32 / 28 / 56 | verified, `CommonTile.kt` |
| QS panel corner | 28 (`qs_corner_radius`); legacy tile height 80, quick tile 60 | verified: SystemUI `res/values/dimens.xml` |
| Volume dialog slider | 52 x 254 | verified, same |
| Settings list group | outer corner 20, inner 4, gap 2, fill surfaceBright on a surfaceContainer page | corners, gap, fill verified: AOSP SettingsLib `SettingsTheme/res/drawable-v35/settingslib_round_background_*.xml`, `values-v35/dimens.xml` (selected corner 28). Page colour: approximation |
| Launcher search field height | 48 | verified: AOSP Launcher3 `res/values/dimens.xml` (`all_apps_search_bar_field_height`) |
| Launcher search pill shape | full | approximation |
| App drawer columns | 3 to 6 by grid profile (`device_profiles.xml`) | verified range |
| Pixel drawer 4 or 5 columns | 5 for large phones | approximation (Pixel Launcher is closed source) |

## 9. Fonts and icons

Raw URLs returned HTTP 200 on 2026-12-26; sizes are Content-Length in bytes.

| Font | Licence | Axes | Bytes | URL |
|---|---|---|---|---|
| Google Sans Flex | OFL 1.1 | ROND 0..100, opsz 1..144, slnt -10..0, wdth 25..151, wght 1..1000 (no GRAD) | 3910784 | https://raw.githubusercontent.com/google/fonts/main/ofl/googlesansflex/GoogleSansFlex%5BROND,opsz,slnt,wdth,wght%5D.ttf |
| Google Sans | OFL 1.1 | GRAD -50..200, opsz 17..18, wght 400..700 | 4974940 | https://raw.githubusercontent.com/google/fonts/main/ofl/googlesans/GoogleSans%5BGRAD,opsz,wght%5D.ttf |
| Roboto Flex | OFL 1.1 | GRAD -200..150, opsz 8..144, slnt -10..0, wdth 25..151, wght 100..1000, plus XOPQ, XTRA, YOPQ, YTAS, YTDE, YTFI, YTLC, YTUC | 1787292 | https://raw.githubusercontent.com/google/fonts/main/ofl/robotoflex/RobotoFlex%5BGRAD,opsz,slnt,wdth,wght%5D.ttf |
| Material Symbols Rounded | Apache 2.0 | FILL, GRAD, opsz, wght | 15235612 | https://raw.githubusercontent.com/google/material-design-icons/master/variablefont/MaterialSymbolsRounded%5BFILL,GRAD,opsz,wght%5D.ttf |
| its codepoints | Apache 2.0 | "name hex" per line | 79421 | https://raw.githubusercontent.com/google/material-design-icons/master/variablefont/MaterialSymbolsRounded%5BFILL,GRAD,opsz,wght%5D.codepoints |

Licence files: `ofl/<family>/OFL.txt` in GF, `LICENSE` in MDI.

Trademark (GF `ofl/googlesansflex/TRADEMARKS.md`): "Google Sans" may name the original font but must not suggest affiliation with Google and must not be part of a product name. Keep it out of Monet branding and ship OFL.txt with the font.

Sample codepoints: apps e5c3, battery_full e1a5, bluetooth e1a7, search ef7a, settings e8b8, wifi e63e.

## 10. Rust colour crate

| Crate | Latest | Released | Licence | Verdict |
|---|---|---|---|---|
| material-colors | 0.5.0 | 2026-10-01 | MIT OR Apache-2.0 | use this |
| material_color_utilities | 1.0.0-dev.18 | 2025-10-19 | Apache-2.0 | pre-release; not inspected |
| material-color-utils | 0.1.3 | 2026-03-04 | non-standard | not inspected |
| material-color-utilities-rs | 0.2.1 | 2023-02-04 | non-standard | stale |
| material-color | 0.1.5 | 2023-07-12 | MIT | stale |
| matugen | 4.2.0 | 2026-08-17 | GPL-2.0-or-later | an application; licence unsuitable |

material-colors 0.5.0 (source read from the published crate): variants Monochrome, Neutral, TonalSpot, Vibrant, Expressive, Fidelity, Content, Rainbow, FruitSalad (plus Cmf); contrast level; Celebi/Wu/WSMeans quantize and Score; SpecVersion 2021 (default), 2025, 2026. `quantize` is a non-default feature.

```toml
material-colors = { version = "0.5", features = ["quantize"] }
```

```rust
use material_colors::{
    color::Rgb,
    dynamic_color::{DynamicScheme, Platform, SpecVersion, Variant},
    image::extract_color,
    scheme::Scheme,
};

fn scheme(argb: u32, variant: Variant, dark: bool, contrast: f64) -> Scheme {
    let seed = Rgb::new((argb >> 16) as u8, (argb >> 8) as u8, argb as u8);
    DynamicScheme::from_spec(seed.into(), variant, dark, Some(contrast), Platform::Phone, SpecVersion::Spec2025)
        .into() // Scheme has 49 Rgb fields: primary, on_primary, surface_container_high, ...
}

fn seed_from_pixels(pixels: &[Rgb]) -> Rgb {
    extract_color(pixels) // Celebi quantize (128) + Score; downscale to about 128x128 first
}
```

Not compiled: signatures were checked against source only. `Scheme` has no `*_dim` fields.
