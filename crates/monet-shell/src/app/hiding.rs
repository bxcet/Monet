//! The taskbar that slides away and comes back at the edge of the screen.

use std::time::{Duration, Instant};

use monet_material::{Spring, SpringSpec, motion};
use monet_ui::{Event, Kind, Window, rect};
use windows::{
    Win32::{
        Foundation::{POINT, RECT},
        UI::WindowsAndMessaging::GetCursorPos,
    },
    core::w,
};

use super::Shell;
use crate::config::{Hide, Pace};

/// Where one bar is.
pub struct Slide {
    /// 0 in its place, 1 out of sight.
    away: Spring,
    hidden: bool,
    /// When it changes its mind.
    pub at: Option<Instant>,
    /// Lies at the edge and waits for the mouse while the bar is away.
    pub edge: Option<Window>,
}

impl Slide {
    pub fn new() -> Self {
        Self { away: Spring::at(0.0), hidden: false, at: None, edge: None }
    }

    pub fn is_moving(&self) -> bool {
        !self.away.is_settled()
    }

    pub fn is_away(&self) -> bool {
        self.hidden && !self.is_moving()
    }
}

/// Whether it is hidden from now on, and when to look again.
fn decide(hidden: bool, wanted: bool, at: Option<Instant>, now: Instant, wait: Duration) -> (bool, Option<Instant>) {
    if hidden != wanted {
        return (hidden, None);
    }
    let at = at.unwrap_or(now + wait);
    if at <= now { (!hidden, None) } else { (hidden, Some(at)) }
}

fn has_mouse(r: RECT) -> bool {
    let mut p = POINT::default();
    // SAFETY: plain query.
    unsafe { GetCursorPos(&mut p) }.is_ok() && p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

impl Shell {
    /// Called on every frame, which every reason to come or go brings about.
    pub(super) fn slide_bars(&mut self, now: Instant, dt: f32) {
        let hide = self.cx.config.taskbar.auto_hide.clone();
        let height = self.bar_height();
        let still = self.cx.config.appearance.reduced_motion || hide.pace == Pace::AtOnce;
        let spec: SpringSpec = match hide.pace {
            Pace::Slow => motion::SLOW_EFFECTS,
            Pace::Fast => motion::FAST_EFFECTS,
            _ => motion::DEFAULT_EFFECTS,
        };
        let windows = &self.cx.windows;
        let called = hide.attention && windows.windows.iter().any(|w| w.attention);
        let open = self.panel.as_ref().filter(|p| !p.closing).map(|p| p.bar);
        let (preview, files) = (self.preview.as_ref().map(|p| p.bar), self.shelf_opens.map(|s| s.1));
        for bar in &mut self.bars {
            let id = Some(bar.window.id());
            let covered = windows.fullscreen_monitor == Some(bar.monitor);
            let free = || !windows.windows.iter().any(|w| w.is_low && !w.minimized && w.monitor == bar.monitor);
            let in_use = called || open == id || preview == id || files == id || bar.window.mem.pointer().is_some();
            let at_edge = bar.slide.edge.as_ref().is_some_and(|e| e.mem.pointer().is_some());
            let stays = in_use
                || match hide.when {
                    Hide::Never => true,
                    Hide::Always => false,
                    Hide::Covered => free(),
                };
            let s = &mut bar.slide;
            let wait = match s.hidden {
                // Whatever is not the mouse at the edge has a reason that needs no second thought.
                true if stays => 0,
                true => hide.show_after,
                false => hide.hide_after,
            };
            let was = s.hidden;
            (s.hidden, s.at) = decide(s.hidden, stays || at_edge, s.at, now, Duration::from_millis(u64::from(wait)));
            // Windows does not say that the mouse is over a window that has moved under it.
            if s.hidden && !was && !covered && has_mouse(bar.window.area()) {
                (s.hidden, s.at) = (false, Some(now + Duration::from_millis(250)));
            }
            let target = f32::from(u8::from(s.hidden));
            s.away.retarget(target);
            if still {
                s.away.snap(target);
            }
            if s.is_moving() || was != s.hidden {
                s.away.step(spec, dt);
                bar.window.slide(&self.gfx, s.away.value.clamp(0.0, 1.0) * height * bar.scale);
            }
            let show = !covered && !s.is_away();
            if show != bar.window.is_visible() {
                if show {
                    bar.window.show(false);
                    bar.window.dirty = true;
                } else {
                    bar.window.hide();
                    // Nobody tells a hidden window that the mouse is gone.
                    bar.window.input(Event::PointerLeave);
                    (self.tooltip, self.preview) = (None, None);
                }
            }
            // The strip at the edge.
            let strip = !covered && s.hidden;
            if !strip {
                s.edge = None;
            } else if s.edge.is_none() {
                let r = bar.window.area();
                let area = RECT { top: r.bottom - ((hide.edge * bar.scale).round() as i32).max(1), ..r };
                if let Ok(mut edge) = Window::new(&self.gfx, Kind::Bar, w!("MonetEdge"), "Monet taskbar", area) {
                    // Files that are dragged there call it too.
                    edge.set_drop_area(Some(rect(0.0, 0.0, 1e5, 1e3)), monet_platform::transfer::files);
                    edge.show(false);
                    s.edge = Some(edge);
                }
            }
            if let Some(edge) = s.edge.as_mut().filter(|e| e.dirty) {
                let motion = monet_ui::Motion { speed: 1.0, reduced: true };
                let line = hide.line;
                let _ = edge.draw(&self.gfx, &self.cx.scheme, motion, |ui| {
                    if line {
                        let r = ui.bounds;
                        ui.fill(rect(r.center().x - 64.0, r.bottom() - r.h.min(3.0), 128.0, r.h.min(3.0)), 1.5, ui.s.primary);
                    }
                });
                edge.dirty = false;
            }
        }
    }

    /// What a strip at the edge was told. Returns whether the window is one.
    pub(super) fn edge_event(&mut self, window: isize, event: &Event) -> bool {
        let Some(bar) = self.bars.iter_mut().find(|b| b.slide.edge.as_ref().is_some_and(|e| e.id() == window)) else { return false };
        match event {
            Event::Drag(Some(_)) => {
                // As if the mouse were there.
                let at = monet_ui::point(1.0, 0.0);
                bar.slide.edge.as_mut().unwrap().input(Event::PointerMove(at));
            }
            Event::PointerMove(_) | Event::PointerLeave => bar.slide.edge.as_mut().unwrap().input(event.clone()),
            _ => {}
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_before_it_comes_and_goes() {
        let now = Instant::now();
        let ms = Duration::from_millis;
        // The mouse leaves, and it goes half a second later.
        let (hidden, at) = decide(false, false, None, now, ms(500));
        assert_eq!((hidden, at), (false, Some(now + ms(500))));
        assert_eq!(decide(false, false, at, now + ms(499), ms(500)), (false, at));
        assert_eq!(decide(false, false, at, now + ms(500), ms(500)), (true, None));
        // The mouse comes back in time.
        assert_eq!(decide(false, true, at, now + ms(400), ms(500)), (false, None));
        // Away, and called without a wait.
        assert_eq!(decide(true, true, None, now, ms(0)), (false, None));
        assert_eq!(decide(true, false, None, now, ms(0)), (true, None));
    }
}
