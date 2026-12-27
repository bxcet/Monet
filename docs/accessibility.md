# Accessibility

## In the code

- AccessKit tree per window, built from hit regions (role, name, toggle state, slider value) and drawn
  text. Assistive technology can invoke and focus elements.
- Tab and Shift+Tab move focus; Enter and Space activate; a focus ring shows keyboard focus.
- Arrow keys: menus, search results, sliders, the layout editor (move a focused widget).
- Page Up and Page Down scroll. Tab scrolls to elements that are out of view.
- The menu key opens the page of a small Quick Settings tile, like the right mouse button.
- Escape closes a panel or menu, or first clears the search text.
- Typing in Start goes to search.
- Reduced motion, animation speed and contrast settings.
- A test checks text contrast of the main colour pairs at standard contrast.
- Per-monitor DPI scaling.

## Gaps

- The taskbar never takes focus, so its widgets cannot be reached with the keyboard. Use
  `Ctrl+Alt+Space` or the command-line switches for panels.
- No recorded testing with Narrator or another screen reader.
- Windows high contrast themes, the Windows text size setting and the Windows "show animations"
  setting are not read.
- The app switcher does not tell assistive technology which window is chosen while Alt is held.
- Tooltips and window previews appear on mouse hover only. The menu of an app button lists the same windows.
- IME composition shows in the default Windows IME window, not inline.
- The buttons in the tile editor are 24 dp, below the 48 dp that Material asks for. Arrow keys move a focused tile.
- Only 100 % scale has been tested.
