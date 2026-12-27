//! The weather and the light outside as a picture: a landscape in the colours of a theme.

use std::f32::consts::TAU;

use monet_material::{Color, Scheme, sky as seeds};
use monet_ui::{Point, Rect, Ui, point, rect};

use super::scene::{Clock, Dice, hills};
use crate::config::{Light, Outside};

/// How long before and after sunrise and sunset the sky glows, in minutes.
const GLOW: [(i32, i32); 2] = [(30, 45), (45, 30)];

/// The light at a minute of the day, and in how many minutes it changes.
pub fn light(minute: i32, (rise, set): (i32, i32)) -> (Light, i32) {
    let since = |time: i32| (minute - time).rem_euclid(1440);
    let edges = [(rise, GLOW[0]), (set, GLOW[1])];
    let light = if edges.iter().any(|(at, (before, after))| since(at - before) < before + after) {
        Light::Dusk
    } else if since(rise) < (set - rise).rem_euclid(1440) {
        Light::Day
    } else {
        Light::Night
    };
    let changes = edges.iter().flat_map(|(at, (before, after))| [at - before, at + after]);
    (light, changes.map(|at| 1440 - since(at)).min().unwrap_or(1440))
}

/// The colour that the whole theme takes from it.
pub fn seed(outside: Outside, light: Light) -> u32 {
    match (outside, light) {
        (Outside::Clear | Outside::Clouds, Light::Day) => seeds::DAY,
        (Outside::Snow, Light::Day) => seeds::SNOW,
        (Outside::Clear | Outside::Clouds, Light::Dusk) => seeds::DUSK,
        (_, Light::Night) => seeds::NIGHT,
        (Outside::Storm, _) => seeds::STORM,
        _ => seeds::GREY,
    }
}

/// `time` in seconds moves it, and 0 is how it looks when it stands still.
#[allow(clippy::too_many_arguments)]
pub fn draw(ui: &mut Ui, r: Rect, s: &Scheme, outside: Outside, light: Light, number: u32, time: f32, clock: Option<Clock>) {
    let mut dice = Dice::new(number);
    let open = matches!(outside, Outside::Clear | Outside::Clouds);
    let (top, low) = match light {
        Light::Day if open => (s.inverse_primary.lerp(s.primary, 0.3), s.primary_container),
        // Without the sun, the colours are weak.
        Light::Day => (s.outline_variant.lerp(s.secondary, 0.35), s.surface_dim),
        Light::Dusk if open => (s.secondary_container, s.primary),
        Light::Dusk => (s.surface_container, s.secondary_container),
        Light::Night => (s.surface_container_lowest, s.primary_container),
    };
    ui.gradient(r, top, low, 0.0);
    let x = r.x + r.w * dice.within(0.2, 0.8);
    let stars = dice.next();
    if light == Light::Night && open {
        let mut dice = Dice::new((stars * 1e6) as u32);
        for i in 0..110 {
            let at = point(r.x + r.w * dice.next(), r.y + r.h * 0.7 * dice.next());
            let twinkle = 0.75 + 0.25 * (time * TAU / dice.within(4.0, 9.0) + i as f32).sin();
            ui.circle(at, r.h * dice.within(0.0006, 0.0018), s.on_surface.alpha(twinkle * dice.within(0.4, 1.0)));
        }
    }
    if open || outside == Outside::Fog {
        light_of_the_sky(ui, r, s, light, x, if open { 1.0 } else { 0.35 });
    }
    let clouds = match outside {
        Outside::Clear | Outside::Fog => 0,
        Outside::Clouds => 5,
        Outside::Rain | Outside::Snow => 9,
        Outside::Overcast | Outside::Storm => 12,
    };
    let (thin, thick) = match light {
        Light::Day if open => (s.surface_container_lowest, s.surface_container_lowest),
        Light::Day => (s.surface_container_low, s.surface_container_highest),
        Light::Dusk if open => (s.primary_container, s.primary.lerp(s.primary_container, 0.45)),
        _ => (s.surface_container_high, s.surface_bright),
    };
    for i in 0..clouds {
        let t = i as f32 / clouds as f32;
        // The near ones are larger and faster.
        let size = r.h * (0.09 + 0.1 * t) * dice.within(0.8, 1.25);
        let far = size * 2.4 / r.w;
        let start = (i as f32 * 0.382 + dice.within(0.0, 0.2)).rem_euclid(1.0);
        let across = (start + time * (0.0012 + 0.002 * t) + far).rem_euclid(1.0 + 2.0 * far) - far;
        let high = if clouds < 6 { dice.within(0.1, 0.5) } else { dice.within(-0.02, 0.3) };
        cloud(ui, point(r.x + r.w * across, r.y + r.h * high), size, thick.lerp(thin, t), &mut dice);
    }
    if outside == Outside::Storm {
        bolt(ui, r, s, dice.within(0.25, 0.75), time);
    }
    let mut clock = clock;
    if let Some(clock) = clock.take_if(|c| c.behind) {
        (clock.draw)(ui);
    }
    let (far, near) = match (outside, light) {
        (Outside::Snow, Light::Day) => (s.primary_container, s.surface_container_lowest),
        (Outside::Snow, _) => (s.surface_container_highest, s.on_surface.lerp(s.primary_container, 0.35)),
        (_, Light::Day) if !open => (s.outline_variant.lerp(s.secondary, 0.5), s.secondary.lerp(s.on_secondary_container, 0.4)),
        (_, Light::Day) => (s.inverse_primary.lerp(s.primary, 0.35), s.primary.lerp(s.on_primary_container, 0.3)),
        (_, Light::Dusk) if !open => (s.secondary_container.lerp(s.secondary, 0.15), s.surface_container_lowest),
        (_, Light::Dusk) => (s.primary_container.lerp(s.primary, 0.2), s.surface_container_lowest),
        (_, Light::Night) => (s.primary_container.lerp(s.surface_container_lowest, 0.35), s.surface_container_lowest),
    };
    // They stand still: only the weather moves.
    hills(ui, r, &mut dice, 0.0, (0.68, 0.26), 4, far, near);
    match outside {
        Outside::Rain => rain(ui, r, s, &mut dice, 130, time),
        Outside::Storm => rain(ui, r, s, &mut dice, 220, time),
        Outside::Snow => snow(ui, r, s, &mut dice, time),
        Outside::Fog => fog(ui, r, s, time),
        _ => {}
    }
    if let Some(clock) = clock {
        (clock.draw)(ui);
    }
}

/// The sun, or the moon at night.
fn light_of_the_sky(ui: &Ui, r: Rect, s: &Scheme, light: Light, x: f32, strength: f32) {
    let size = r.h * 0.075;
    match light {
        Light::Day => {
            let at = point(x, r.y + r.h * 0.2);
            ui.glow(at, size * 4.5, s.surface_container_lowest.alpha(0.75 * strength));
            ui.circle(at, size, s.surface_container_lowest.alpha(strength));
        }
        Light::Dusk => {
            let at = point(x, r.y + r.h * 0.66);
            ui.glow(at, size * 8.0, s.on_primary_container.alpha(0.6 * strength));
            ui.circle(at, size * 1.5, s.on_primary_container.alpha(strength));
        }
        Light::Night => {
            let at = point(x, r.y + r.h * 0.2);
            ui.glow(at, size * 4.0, s.primary.alpha(0.25 * strength));
            // Half a circle, and back on a narrower one.
            const STEPS: usize = 64;
            let (sin, cos) = (-0.09 * TAU).sin_cos();
            let edge = |i: usize, wide: f32| {
                let a = TAU * (0.25 + 0.5 * i as f32 / STEPS as f32);
                let (dx, dy) = (a.cos() * wide * size * 0.8, a.sin() * size * 0.8);
                point(at.x + dx * cos - dy * sin, at.y + dx * sin + dy * cos)
            };
            let line: Vec<Point> = (0..=STEPS).map(|i| edge(i, 1.0)).chain((0..=STEPS).rev().map(|i| edge(i, 0.35))).collect();
            ui.shape(&line, s.primary_fixed.alpha(strength));
        }
    }
}

/// Round heaps on a flat base. `c` is the middle of the base.
fn cloud(ui: &Ui, c: Point, size: f32, color: Color, dice: &mut Dice) {
    let half = size * dice.within(1.3, 1.9);
    ui.fill(rect(c.x - half, c.y - size * 0.44, half * 2.0, size * 0.44), size * 0.22, color);
    for (at, large) in [(-0.45, 0.36), (0.05, 0.56), (0.5, 0.4)] {
        let radius = size * large * dice.within(0.85, 1.15);
        ui.circle(point(c.x + half * at, c.y - size * 0.2 - radius * 0.5), radius, color);
    }
}

fn rain(ui: &Ui, r: Rect, s: &Scheme, dice: &mut Dice, count: usize, time: f32) {
    const SLANT: f32 = 0.16;
    let color = if s.dark { s.primary } else { s.on_primary_container };
    for _ in 0..count {
        let near = dice.next();
        let long = r.h * (0.02 + 0.035 * near);
        let y = r.y + r.h * ((dice.next() + time * (0.7 + 0.6 * near)).rem_euclid(1.15) - 0.08);
        let x = r.x + r.w * dice.within(0.0, 1.1) - (y - r.y) * SLANT;
        let wide = r.h * (0.0011 + 0.0017 * near);
        let line = [point(x, y), point(x + wide, y), point(x + wide - long * SLANT, y + long), point(x - long * SLANT, y + long)];
        ui.shape(&line, color.alpha(0.3 + 0.4 * near));
    }
}

fn snow(ui: &Ui, r: Rect, s: &Scheme, dice: &mut Dice, time: f32) {
    let color = if s.dark { s.on_surface } else { s.surface_container_lowest };
    for _ in 0..130 {
        let near = dice.next();
        let y = r.y + r.h * ((dice.next() + time * (0.03 + 0.05 * near)).rem_euclid(1.06) - 0.03);
        let sway = (time * TAU / dice.within(5.0, 11.0) + dice.next() * TAU).sin() * 0.008;
        ui.circle(point(r.x + r.w * (dice.next() + sway), y), r.h * (0.0018 + 0.0045 * near), color.alpha(0.55 + 0.45 * near));
    }
}

/// Bands before the hills, each soft above and below.
fn fog(ui: &Ui, r: Rect, s: &Scheme, time: f32) {
    let color = if s.dark { s.surface_container_highest } else { s.surface_container_lowest };
    for i in 0..4 {
        let t = i as f32 / 3.0;
        let breath = 0.6 + 0.12 * (time * TAU / 28.0 + i as f32 * 1.7).sin();
        let (y, high) = (r.y + r.h * (0.6 + 0.3 * t), r.h * (0.1 + 0.03 * t));
        let color = color.alpha(breath);
        // The first one rises high, or it would have an edge before the sky.
        let rise = if i == 0 { high * 3.0 } else { high };
        ui.gradient(rect(r.x, y - rise, r.w, rise), color.alpha(0.0), color, 0.0);
        ui.gradient(rect(r.x, y, r.w, high), color, color.alpha(0.0), 0.0);
    }
}

/// It fades in and out slowly, because flashing light makes some people ill.
fn bolt(ui: &Ui, r: Rect, s: &Scheme, x: f32, time: f32) {
    let part = (time / 14.0).fract();
    let strength = (1.0 - part / 0.12).max((part - 0.93) / 0.07).clamp(0.0, 1.0);
    if strength <= 0.0 {
        return;
    }
    let (at, size) = (point(r.x + r.w * x, r.y + r.h * 0.26), r.h * 0.34);
    let line = [(0.1, 0.0), (-0.16, 0.52), (0.0, 0.52), (-0.12, 1.0), (0.24, 0.38), (0.07, 0.38), (0.26, 0.0)];
    let line = line.map(|(dx, dy)| point(at.x + dx * size, at.y + dy * size));
    let color = if s.dark { s.tertiary } else { s.tertiary_container };
    ui.glow(point(at.x, at.y + size * 0.4), size * 0.9, color.alpha(0.4 * strength));
    ui.shape(&line, color.alpha(strength));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_light_follows_the_sun() {
        let sun = (420, 1140);
        let at = |hour: i32, minute: i32| light(hour * 60 + minute, sun);
        assert_eq!(at(3, 0), (Light::Night, 210));
        assert_eq!(at(6, 30), (Light::Dusk, 75));
        assert_eq!(at(7, 45), (Light::Day, 630));
        assert_eq!(at(18, 15), (Light::Dusk, 75));
        assert_eq!(at(19, 30), (Light::Night, 660));
        // In the north the sun can set after midnight.
        assert_eq!((light(0, (200, 20)).0, light(120, (200, 20)).0, light(720, (200, 20)).0), (Light::Dusk, Light::Night, Light::Day));
    }
}
