//! Material Design 3 in numbers: colour, type, shape and motion. No drawing, no platform code.
//!
//! Token sources are listed in `docs/material-tokens.md`.

mod color;
mod scheme;
mod spring;

pub use color::Color;
pub use scheme::{Scheme, SchemeSpec, Variant, seed_from_pixels};
pub use spring::{Spring, SpringSpec, motion};

/// Opacity of the state layer that is drawn in the content colour over a container.
pub mod state {
    pub const HOVER: f32 = 0.08;
    pub const FOCUS: f32 = 0.10;
    pub const PRESS: f32 = 0.10;
    pub const DRAG: f32 = 0.16;
    pub const DISABLED_CONTENT: f32 = 0.38;
    pub const DISABLED_CONTAINER: f32 = 0.10;
}

/// The colours from which the themes of the weather wallpaper are made, `0xRRGGBB`.
pub mod sky {
    pub const DAY: u32 = 0x2f80d8;
    pub const DUSK: u32 = 0xe07a3c;
    pub const NIGHT: u32 = 0x4650a8;
    pub const GREY: u32 = 0x5b7a8c;
    pub const SNOW: u32 = 0x7fa9c9;
    pub const STORM: u32 = 0x6a5a9c;
}

/// Corner radii in dp.
pub mod shape {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const L_INCREASED: f32 = 20.0;
    pub const XL: f32 = 28.0;
    pub const XL_INCREASED: f32 = 32.0;
    pub const XXL: f32 = 48.0;
    /// Larger than any element; the renderer clamps a radius to half the shorter side.
    pub const FULL: f32 = 9999.0;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub line: f32,
    pub weight: f32,
    pub tracking: f32,
}

impl TextStyle {
    pub const fn new(size: f32, line: f32, weight: f32, tracking: f32) -> Self {
        Self { size, line, weight, tracking }
    }

    /// The emphasized counterpart of a role: same metrics, one step heavier.
    pub const fn emphasized(self) -> Self {
        let weight = if self.weight >= 500.0 { 700.0 } else { 500.0 };
        Self { weight, ..self }
    }
}

/// The 15 type roles.
pub mod text {
    use super::TextStyle as T;
    pub const DISPLAY_LARGE: T = T::new(57.0, 64.0, 400.0, -0.25);
    pub const DISPLAY_MEDIUM: T = T::new(45.0, 52.0, 400.0, 0.0);
    pub const DISPLAY_SMALL: T = T::new(36.0, 44.0, 400.0, 0.0);
    pub const HEADLINE_LARGE: T = T::new(32.0, 40.0, 400.0, 0.0);
    pub const HEADLINE_MEDIUM: T = T::new(28.0, 36.0, 400.0, 0.0);
    pub const HEADLINE_SMALL: T = T::new(24.0, 32.0, 400.0, 0.0);
    pub const TITLE_LARGE: T = T::new(22.0, 28.0, 400.0, 0.0);
    pub const TITLE_MEDIUM: T = T::new(16.0, 24.0, 500.0, 0.15);
    pub const TITLE_SMALL: T = T::new(14.0, 20.0, 500.0, 0.1);
    pub const BODY_LARGE: T = T::new(16.0, 24.0, 400.0, 0.5);
    pub const BODY_MEDIUM: T = T::new(14.0, 20.0, 400.0, 0.25);
    pub const BODY_SMALL: T = T::new(12.0, 16.0, 400.0, 0.4);
    pub const LABEL_LARGE: T = T::new(14.0, 20.0, 500.0, 0.1);
    pub const LABEL_MEDIUM: T = T::new(12.0, 16.0, 500.0, 0.5);
    pub const LABEL_SMALL: T = T::new(11.0, 16.0, 500.0, 0.5);
}

/// Colours to draw on pictures with: strong ones, the same in every theme. The last two are white and black.
pub fn mark_color(number: usize) -> Color {
    const ALL: [u32; 10] = [0xE53935, 0xFB8C00, 0xFDD835, 0x43A047, 0x00ACC1, 0x1E88E5, 0x8E24AA, 0xEC407A, 0xFFFFFF, 0x000000];
    Color::rgb(ALL[number.min(ALL.len() - 1)])
}

/// Colours of tags. They have to differ from each other, which the roles of a scheme do not. Light ones for dark themes.
pub fn tag_color(number: usize, dark: bool) -> Color {
    const ALL: [(u32, u32); 8] = [
        (0xBA1A1A, 0xFFB4AB),
        (0x8B5000, 0xFFB870),
        (0x6D5E00, 0xE0C62A),
        (0x006E2C, 0x6EDB87),
        (0x00696E, 0x4CD9E2),
        (0x005AC1, 0xADC6FF),
        (0x7B4397, 0xE9B3FF),
        (0x984061, 0xFFB0C8),
    ];
    let (light, bright) = ALL[number % ALL.len()];
    Color::rgb(if dark { bright } else { light })
}
