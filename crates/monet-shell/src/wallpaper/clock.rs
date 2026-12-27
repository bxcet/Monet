//! The clock on the desktop.

use monet_material::{Color, Scheme, TextStyle};
use monet_ui::{Align, Bitmap, Gfx, Rect, Ui, rect};
use windows::Win32::Foundation::SYSTEMTIME;

use crate::config::{Clock, ClockColor, DepthClock};

/// A picture and its place, as parts of the display.
pub struct Layer {
    pub bitmap: Bitmap,
    pub area: Rect,
}

impl Layer {
    pub fn draw(&self, ui: &Ui, screen: Rect) {
        ui.image(&self.bitmap, self.on(screen), 0.0, 1.0);
    }

    fn on(&self, screen: Rect) -> Rect {
        let a = self.area;
        rect(screen.x + a.x * screen.w, screen.y + a.y * screen.h, a.w * screen.w, a.h * screen.h)
    }
}

/// What stands in front of the clock.
pub struct Front {
    pub cut: Layer,
    pub shadow: Layer,
}

struct Lines {
    texts: Vec<String>,
    style: TextStyle,
    /// Where all of them are.
    area: Rect,
}

fn lines(gfx: &Gfx, screen: Rect, c: &DepthClock, clock: &Clock, t: &SYSTEMTIME) -> Lines {
    let hour = if clock.hours_24 { t.wHour } else { (t.wHour + 11) % 12 + 1 };
    let hours = if clock.hours_24 || c.stacked { format!("{hour:02}") } else { format!("{hour}") };
    let texts = if c.stacked { vec![hours, format!("{:02}", t.wMinute)] } else { vec![format!("{hours}:{:02}", t.wMinute)] };
    // The figures are about 0.72 of the size of the font.
    let size = screen.h * c.size / 0.72;
    let style = TextStyle { size, line: size * 0.86, weight: c.weight, tracking: -size * 0.02 };
    let width = texts.iter().map(|l| gfx.measure(l, style)).fold(0.0, f32::max);
    let height = style.line * texts.len() as f32;
    let area = rect(screen.x + screen.w * c.x - width / 2.0, screen.y + screen.h * c.y - height / 2.0, width, height);
    Lines { texts, style, area }
}

/// The part of the display that the clock needs, with some air around it.
pub fn area(gfx: &Gfx, screen: Rect, c: &DepthClock, clock: &Clock) -> Rect {
    // No time is wider: all figures have the same width.
    let l = lines(gfx, screen, c, clock, &SYSTEMTIME { wHour: 12, ..Default::default() });
    l.area.inset(-l.style.size * 0.08).intersect(screen)
}

pub fn color(s: &Scheme, c: ClockColor) -> Color {
    match c {
        ClockColor::Primary => s.primary,
        ClockColor::Secondary => s.secondary,
        ClockColor::Tertiary => s.tertiary,
        // The lightest and the darkest tone of the theme, which suit it better than white and black.
        ClockColor::Light => {
            if s.dark {
                s.on_surface
            } else {
                s.surface_bright
            }
        }
        ClockColor::Dark => {
            if s.dark {
                s.surface_container_lowest
            } else {
                s.on_surface
            }
        }
    }
}

/// `front` comes with the place of the picture that it is a part of.
pub fn draw(ui: &mut Ui, screen: Rect, s: &Scheme, c: &DepthClock, clock: &Clock, t: &SYSTEMTIME, front: Option<(&Front, Rect)>) {
    let l = lines(ui.gfx, screen, c, clock, t);
    for (i, line) in l.texts.iter().enumerate() {
        let r = rect(l.area.x - l.style.size, l.area.y + i as f32 * l.style.line, l.area.w + 2.0 * l.style.size, l.style.line);
        ui.text(r, line, l.style, color(s, c.color), Align::Center);
        // The shadow falls on the figures only. The sky is far behind.
        if let Some((Front { shadow, .. }, picture)) = front {
            ui.text_of_picture(r, line, l.style, Align::Center, (&shadow.bitmap, shadow.on(picture)), c.separation);
        }
    }
    if let Some((front, picture)) = front {
        front.cut.draw(ui, picture);
    }
}
