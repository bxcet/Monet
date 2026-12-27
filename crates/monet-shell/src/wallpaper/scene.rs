//! Generated pictures in the colours of a theme. The same number always gives the same picture.

use std::f32::consts::TAU;

use monet_material::{Color, Scheme};
use monet_ui::{Point, Rect, Ui, point};

use crate::config::Style;

/// Small and always the same, which the random numbers of Rust are not.
pub struct Dice(u32);

impl Dice {
    pub fn new(number: u32) -> Self {
        let mut dice = Self(number.wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995 | 1);
        // The first ones of near numbers look alike.
        (0..4).for_each(|_| _ = dice.next());
        dice
    }

    /// From 0 to 1.
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / 16_777_216.0
    }

    pub fn within(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.next()
    }
}

/// A closed outline around `c`. `radius` gets the angle in radians.
fn outline(c: Point, turn: f32, radius: impl Fn(f32) -> f32) -> Vec<Point> {
    const STEPS: usize = 360;
    (0..STEPS)
        .map(|i| {
            let angle = i as f32 / STEPS as f32 * TAU;
            let (sin, cos) = (angle + turn * TAU).sin_cos();
            let r = radius(angle);
            point(c.x + cos * r, c.y + sin * r)
        })
        .collect()
}

/// Whether something of it can stand in front of the clock.
pub fn has_front(style: Style) -> bool {
    // The other ones would hide nearly all of it.
    style == Style::Waves
}

/// Draws the clock, and whether that is to stand behind the front of the picture.
pub struct Clock<'a> {
    pub draw: &'a mut dyn FnMut(&mut Ui),
    pub behind: bool,
}

/// `time` in seconds moves the picture. 0 is how it looks when it stands still.
pub fn draw(ui: &mut Ui, r: Rect, s: &Scheme, style: Style, number: u32, time: f32, clock: Option<Clock>) {
    let mut dice = Dice::new(number);
    let mut clock = clock;
    match style {
        Style::Shapes => shapes(ui, r, s, &mut dice, time),
        // The hills stand before the clock, so it is drawn in between.
        Style::Waves => {
            let between = clock.take_if(|c| c.behind);
            waves(ui, r, s, &mut dice, time, between);
        }
        Style::Rings => rings(ui, r, s, &mut dice, time),
        Style::Aurora => aurora(ui, r, s, &mut dice, time),
        Style::Contours => contours(ui, r, s, &mut dice, time),
    }
    if let Some(clock) = clock {
        (clock.draw)(ui);
    }
}

/// Large Material shapes, partly outside.
fn shapes(ui: &Ui, r: Rect, s: &Scheme, dice: &mut Dice, time: f32) {
    ui.fill(r, 0.0, s.surface_container);
    let unit = r.w.min(r.h);
    let colors = [s.secondary_container, s.primary_container, s.tertiary_container, s.inverse_primary, s.surface_container_highest];
    let shift = (dice.next() * 5.0) as usize;
    // One for each part of the picture, so that they spread over it.
    for i in 0..6 {
        let (column, row) = (i % 3, i / 3);
        let c = point(r.x + r.w * (column as f32 + dice.within(0.0, 1.0)) / 3.0, r.y + r.h * (row as f32 + dice.within(-0.1, 1.1)) / 2.0);
        let size = unit * dice.within(0.24, 0.44);
        let teeth = [4.0, 6.0, 8.0, 9.0, 12.0][(dice.next() * 5.0) as usize % 5];
        let depth = dice.within(0.05, 0.13);
        let way = if dice.next() < 0.5 { 1.0 } else { -1.0 };
        let turn = dice.next() + way * time / dice.within(180.0, 420.0);
        let color = colors[(i + shift) % colors.len()];
        let kind = dice.next();
        if kind < 0.6 {
            ui.shape(&outline(c, turn, |a| size * (1.0 - depth + depth * (a * teeth).cos())), color);
        } else if kind < 0.8 {
            // A pill: the points that are near a line.
            ui.shape(&outline(c, turn, |a| pill(a, size * 1.25, size * 0.5)), color);
        } else {
            ui.circle(c, size * 0.9, color);
        }
    }
    let c = point(r.x + r.w * dice.within(0.15, 0.85), r.y + r.h * dice.within(0.2, 0.8));
    ui.shape(&outline(c, time / 90.0, |a| unit * 0.075 * (0.88 + 0.12 * (a * 8.0).cos())), s.primary);
}

/// Distance from the middle of a pill to its edge.
fn pill(angle: f32, half: f32, radius: f32) -> f32 {
    let (sin, cos) = (angle.sin().abs(), angle.cos().abs());
    let straight = half - radius;
    if sin > 1e-4 && radius / sin * cos <= straight {
        return radius / sin;
    }
    // Where the ray meets the round end.
    straight * cos + (radius * radius - (straight * sin).powi(2)).max(0.0).sqrt()
}

/// Hills in front of a sun.
fn waves(ui: &mut Ui, r: Rect, s: &Scheme, dice: &mut Dice, time: f32, clock: Option<Clock>) {
    let (near, far) = if s.dark { (s.surface_container_lowest, s.primary_container) } else { (s.primary, s.primary_container) };
    ui.gradient(r, s.surface_container, s.secondary_container, 0.0);
    let sun = point(r.x + r.w * dice.within(0.2, 0.8), r.y + r.h * dice.within(0.26, 0.42));
    let size = r.h * dice.within(0.1, 0.16);
    let light = if s.dark { s.tertiary } else { s.tertiary_container };
    ui.glow(sun, size * 3.6, light.alpha(if s.dark { 0.45 } else { 0.9 }));
    ui.circle(sun, size, light);
    if let Some(clock) = clock {
        (clock.draw)(ui);
    }
    hills(ui, r, dice, time, (0.48, 0.44), 6, far, near);
}

/// One behind the other. The first begins at `top` of the height, and the last one `deep` below it.
#[allow(clippy::too_many_arguments)]
pub fn hills(ui: &Ui, r: Rect, dice: &mut Dice, time: f32, (top, deep): (f32, f32), layers: usize, far: Color, near: Color) {
    for i in 0..layers {
        let t = i as f32 / (layers - 1) as f32;
        let base = r.y + r.h * (top + deep * t) + r.h * dice.within(-0.02, 0.02);
        let (long, short) = (dice.within(0.7, 1.3), dice.within(1.7, 2.9));
        let (a, b) = (dice.next() * TAU, dice.next() * TAU);
        let speed = time * TAU / (90.0 - 45.0 * t);
        let high = r.h * dice.within(0.035, 0.075);
        const STEPS: usize = 160;
        let mut line: Vec<Point> = (0..=STEPS)
            .map(|k| {
                let x = k as f32 / STEPS as f32;
                let y = (x * long * TAU + a + speed).sin() + 0.45 * (x * short * TAU + b - speed * 0.7).sin();
                point(r.x + x * r.w, base - high * y)
            })
            .collect();
        line.extend([point(r.right(), r.bottom()), point(r.x, r.bottom())]);
        ui.shape(&line, far.lerp(near, t));
    }
}

/// Rings around a point at the edge.
fn rings(ui: &Ui, r: Rect, s: &Scheme, dice: &mut Dice, time: f32) {
    ui.fill(r, 0.0, s.surface_container_low);
    let corner = (dice.next() * 4.0) as u32;
    let across = |low: bool, d: &mut Dice| if low { d.within(-0.02, 0.22) } else { d.within(0.78, 1.02) };
    let c = point(r.x + r.w * across(corner & 1 == 0, dice), r.y + r.h * across(corner & 2 == 0, dice));
    let colors =
        [s.surface_container, s.secondary_container, s.primary_container, s.tertiary_container, s.primary, s.primary_container, s.tertiary];
    let reach = r.w.hypot(r.h) * 0.86;
    let teeth = [0.0, 0.0, 6.0, 9.0][(dice.next() * 4.0) as usize % 4];
    for (i, color) in colors.into_iter().enumerate() {
        let t = 1.0 - i as f32 / colors.len() as f32;
        // They breathe one after the other.
        let breath = 1.0 + 0.02 * (time * TAU / 40.0 - i as f32 * 0.7).sin() * f32::from(u8::from(time > 0.0));
        let size = reach * t.powf(1.25) * breath;
        let wave = if teeth > 0.0 { 0.045 } else { 0.0 };
        ui.shape(&outline(c, time / 600.0, |a| size * (1.0 - wave + wave * (a * teeth).cos())), color);
    }
}

/// Soft lights.
fn aurora(ui: &Ui, r: Rect, s: &Scheme, dice: &mut Dice, time: f32) {
    ui.fill(r, 0.0, if s.dark { s.surface } else { s.surface_container_low });
    let strength = if s.dark { 0.62 } else { 0.8 };
    let colors = if s.dark {
        [s.primary_container, s.tertiary_container, s.inverse_primary, s.secondary_container, s.primary, s.tertiary]
    } else {
        [s.primary_container, s.tertiary_container, s.inverse_primary, s.secondary_container, s.primary_container, s.tertiary_container]
    };
    for (i, color) in colors.into_iter().enumerate() {
        let small = i >= 4;
        let (x, y) = (dice.within(0.02, 0.98), dice.within(0.0, 1.0));
        let (a, b, span) = (dice.next() * TAU, dice.next() * TAU, dice.within(45.0, 85.0));
        let drift = |phase: f32| ((time / span * TAU + phase).sin() - phase.sin()) * 0.07;
        let c = point(r.x + r.w * (x + drift(a)), r.y + r.h * (y + drift(b)));
        let size = r.w * if small { dice.within(0.16, 0.26) } else { dice.within(0.36, 0.58) };
        ui.glow(c, size, color.alpha(if small { strength * 0.5 } else { strength }));
    }
}

/// The height lines of a map.
fn contours(ui: &Ui, r: Rect, s: &Scheme, dice: &mut Dice, time: f32) {
    ui.fill(r, 0.0, s.surface_container);
    let c = point(r.x + r.w * dice.within(0.25, 0.75), r.y + r.h * dice.within(0.3, 0.75));
    let waves: Vec<(f32, f32, f32)> = (2..6).map(|k| (k as f32, dice.within(0.05, 0.24) / k as f32 * 1.6, dice.next() * TAU)).collect();
    let end = if s.dark { s.primary_container } else { s.inverse_primary };
    const LINES: usize = 9;
    for i in 0..LINES {
        let t = i as f32 / (LINES - 1) as f32;
        let size = r.w.hypot(r.h) * 0.62 * (1.0 - t * 0.9);
        let edge = |a: f32| {
            let bump = |(k, high, phase): &(f32, f32, f32)| high * (a * k + phase + t * 0.9 + time * TAU / 120.0 * (k - 3.4)).sin();
            size * (1.0 + waves.iter().map(bump).sum::<f32>())
        };
        ui.shape(&outline(c, 0.0, edge), s.surface_container.lerp(end, (i + 1) as f32 / LINES as f32));
    }
    ui.shape(
        &outline(c, time / 120.0, |a| r.h * 0.035 * (0.88 + 0.12 * (a * 6.0).cos())),
        if s.dark { s.primary } else { s.on_primary_container },
    );
}

/// A transition between two colours, or one colour.
pub fn gradient(ui: &Ui, r: Rect, from: u32, to: u32, turns: f32) {
    if from == to {
        ui.fill(r, 0.0, Color::rgb(from));
    } else {
        ui.gradient(r, Color::rgb(from), Color::rgb(to), turns);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pill_is_round_at_the_ends_and_straight_between() {
        assert!((pill(0.0, 10.0, 4.0) - 10.0).abs() < 1e-3 && (pill(TAU / 4.0, 10.0, 4.0) - 4.0).abs() < 1e-3);
        // No step where both parts meet.
        let all: Vec<f32> = (0..=900).map(|i| pill(i as f32 / 900.0 * TAU / 4.0, 10.0, 4.0)).collect();
        assert!(all.windows(2).all(|w| (w[0] - w[1]).abs() < 0.08 && w[0] >= w[1] - 1e-3));
    }

    #[test]
    fn numbers_are_spread_and_repeat() {
        let first: Vec<f32> = (0..200).map(|n| Dice::new(n).next()).collect();
        assert_eq!(first[7], Dice::new(7).next());
        let mean = first.iter().sum::<f32>() / 200.0;
        assert!((mean - 0.5).abs() < 0.08 && first.iter().all(|v| (0.0..1.0).contains(v)), "{mean}");
    }
}
