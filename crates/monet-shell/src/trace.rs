//! Timing for `docs/performance.md`. Off unless `MONET_TRACE` is set.

use std::time::Instant;

use crate::cx::Panel;

pub struct Trace {
    started: Instant,
    /// Milliseconds of CPU time in each frame, by window.
    frames: Vec<(&'static str, f32)>,
}

impl Trace {
    pub fn from_env(started: Instant) -> Option<Self> {
        std::env::var_os("MONET_TRACE").map(|_| Self { started, frames: vec![] })
    }

    pub fn frame(&mut self, window: &'static str, since: Instant) {
        self.frames.push((window, since.elapsed().as_secs_f32() * 1000.0));
    }

    pub fn ready(&self) {
        monet_recovery::log(&format!("trace: taskbar on screen after {} ms", self.started.elapsed().as_millis()));
    }

    pub fn opened(&self, panel: &Panel, since: Instant) {
        monet_recovery::log(&format!("trace: {} opened in {:.1} ms", panel.name(), since.elapsed().as_secs_f32() * 1000.0));
    }

    pub fn report(&self) {
        let mut names: Vec<_> = self.frames.iter().map(|f| f.0).collect();
        names.sort_unstable();
        names.dedup();
        for name in names {
            let mut ms: Vec<f32> = self.frames.iter().filter(|f| f.0 == name).map(|f| f.1).collect();
            ms.sort_unstable_by(f32::total_cmp);
            let at = |q: f32| ms[((ms.len() - 1) as f32 * q) as usize];
            monet_recovery::log(&format!(
                "trace: {name} {} frames, p50 {:.2} p95 {:.2} p99 {:.2} max {:.2} ms",
                ms.len(),
                at(0.5),
                at(0.95),
                at(0.99),
                at(1.0)
            ));
        }
    }
}
