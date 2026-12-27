//! Monet's own Material Design toolkit on Direct2D and DirectComposition.
//!
//! `docs/rendering.md` explains the frame model.

pub mod clipboard;
mod components;
mod geom;
mod gfx;
mod icons;
mod ui;
mod window;

pub use accesskit::Role;
pub use components::*;
pub use geom::{Corners, Point, Rect, point, rect};
pub use gfx::{Align, Gfx, Rendered};
pub use icons::Icon;
pub use ui::{Id, Info, Key, Memory, Motion, Response, Sense, Ui, id};
pub use window::{App, Button, Event, Kind, Next, Window, desktop_layer, modifiers, run, run_modal};
pub use windows::Win32::Graphics::Direct2D::ID2D1Bitmap1 as Bitmap;
