// Shared scene spec, included by every prototype with #[path]. Units are physical px at 100% scale.
#![allow(dead_code)]
use std::time::Duration;

pub const W: f32 = 2560.0;
pub const H: f32 = 56.0;

pub const BG: [u8; 3] = [0x1D, 0x1B, 0x20];
pub const SURFACE: [u8; 3] = [0x36, 0x34, 0x3B];
pub const PRIMARY: [u8; 3] = [0x4F, 0x37, 0x8B];
pub const ON: [u8; 3] = [0xE6, 0xE0, 0xE9];
pub const HOVER_ALPHA: f32 = 0.08;

/// x, y, w, h, radius
pub type R = (f32, f32, f32, f32, f32);

pub fn button(i: usize) -> R {
    (120.0 + i as f32 * 48.0, 8.0, 40.0, 40.0, 12.0)
}
pub const BUTTONS: usize = 12;

pub const PILL: R = (900.0, 8.0, 360.0, 40.0, 20.0);
pub const WIDGET_X: f32 = 1900.0;
pub const WIDGET_W0: f32 = 120.0;
pub const WIDGET_W1: f32 = 280.0;
pub const ANIM: Duration = Duration::from_secs(2);

pub fn widget(elapsed: Duration) -> R {
    let t = (elapsed.as_secs_f32() / ANIM.as_secs_f32()).min(1.0);
    let e = 1.0 - (1.0 - t).powi(3);
    (WIDGET_X, 8.0, WIDGET_W0 + (WIDGET_W1 - WIDGET_W0) * e, 40.0, 20.0)
}

pub const FONT_SIZE: f32 = 14.0;
/// text, left x (vertically centred in the bar)
pub const LABELS: [(&str, f32); 6] = [
    ("Monet", 24.0),
    ("Now playing: Midnight City \u{2013} M83", 924.0),
    ("Weather 7\u{b0}", 1924.0),
    ("Battery 72%", 2300.0),
    ("14:32", 2410.0),
    ("Sat 26 Dec", 2464.0),
];

pub fn hit_button(x: f32, y: f32) -> Option<usize> {
    (0..BUTTONS).find(|&i| {
        let (bx, by, w, h, _) = button(i);
        x >= bx && x < bx + w && y >= by && y < by + h
    })
}

pub fn lifetime() -> Duration {
    let s = std::env::var("MONET_BENCH_SECS").ok().and_then(|v| v.parse().ok()).unwrap_or(40);
    Duration::from_secs(s)
}
