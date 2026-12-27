# Widget development and API

Widgets are built into `monet-shell`. There is no plugin interface and no stable API.

## Add a taskbar widget

All paths are in `crates/monet-shell/src`.

1. **`config.rs`**: add a variant to `Widget` (saved in kebab-case). To show it on new installs, add it
   to a zone in `Taskbar::default`. A widget appears at most once; `repair` removes duplicates.
2. **`bar.rs`, `width`**: return the width that it needs, in dp. `compact` is true when the bar is short of space. In a filled taskbar it gets
   more, unless `spread` names it as one that keeps its size. From `WIDE` on, show words with `wide` or `lines`, which leave out what
   would be cut off. Decide by the width of the rectangle and not by the setting.
3. **`bar.rs`, `draw_widget`**: add a match arm calling your `fn name(ui, cx, rect)`.
4. **`settings.rs`**: add the variant to `describe` (icon, name) and `ALL_WIDGETS` (update its length).
5. **New icon**: add it to `crates/monet-ui/src/icons.rs`, then run `tools/fonts.py`, which needs
   fonttools and the upstream font files.

Build. The `match` statements fail to compile until steps 2 to 4 are done.

Widgets on the desktop are in [desktop.md](desktop.md).

## Writing the view

| Need | Call |
|---|---|
| Clickable region with an accessible name | `ui.interact(id(...), r, Sense::CLICK, Info::button(label))` |
| Scroll wheel or drag | add `Sense::WHEEL`, `Sense::DRAG` |
| Pill that tints while its panel is open | `pill(ui, cx, &resp, r, "panel-name", rest_color)` |
| Tooltip | `cx.tip(resp.id, text)` |
| Something to happen | `cx.act(Action::...)` |
| Files dropped on a window | `Window::set_drop_area`, then `Event::Drag` and `Event::Drop` in `app.rs` |
| Dragging out of Monet | `cx.act(Action::DragOut(content))` |
| Redraw later (text that changes with time) | `ui.wake_after(duration)` |
| Animation | `ui.spring(resp.id, channel, target, motion::...)` |

Views never call Windows for slow work. Channels 249 to 251 are used by the toolkit
(`press_morph`, `state_layer`, `scroll`).

## Add a panel

1. `cx.rs`: add a `Panel` variant and its `name()`.
2. `panels.rs`: write the view and a size.
3. `app.rs`: add it to `panel_title`, `panel_size` and the match in `draw_panel`.
4. Open it with `Action::Toggle(Panel::X, r)`.
5. Optional command-line switch: `COMMANDS` in `main.rs` and `Shell::command` in `app.rs`.

## Add live data

1. Put the provider in `monet-platform` or `monet-media`: own thread, takes `Wake`, offers a cheap
   snapshot, stops on drop. See the rules in [architecture.md](architecture.md).
2. In `app.rs`: add a `Topic`, enlarge `PENDING`, start the provider in `Shell::new` with
   `waker(hwnd, Topic::X)`, and handle it in `system_event` under `WM_WAKE`. Add an explicit arm: the
   `_` arm there is the window list.
3. Store the snapshot in `Cx`.

A new setting goes in `config.rs` (field, default, `repair`), `settings.rs` and
[configuration.md](configuration.md). If a settings page grows, raise its `page_height`.
