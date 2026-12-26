/// A damped spring with unit mass, as Material 3 defines motion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringSpec {
    pub damping: f32,
    pub stiffness: f32,
}

impl SpringSpec {
    pub const fn new(damping: f32, stiffness: f32) -> Self {
        Self { damping, stiffness }
    }
}

/// The expressive motion scheme. Spatial springs move things and may overshoot.
/// Effects springs change colour and opacity and never overshoot.
pub mod motion {
    use super::SpringSpec as S;
    pub const FAST_SPATIAL: S = S::new(0.6, 800.0);
    pub const DEFAULT_SPATIAL: S = S::new(0.8, 380.0);
    pub const SLOW_SPATIAL: S = S::new(0.8, 200.0);
    pub const FAST_EFFECTS: S = S::new(1.0, 3800.0);
    pub const DEFAULT_EFFECTS: S = S::new(1.0, 1600.0);
    pub const SLOW_EFFECTS: S = S::new(1.0, 800.0);
}

/// An animated value. Retargeting keeps the velocity, so every animation can be interrupted.
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub value: f32,
    pub target: f32,
    /// `value - target`, kept apart because the difference of two large numbers is too coarse to
    /// ever reach zero.
    offset: f32,
    velocity: f32,
    tolerance: f32,
}

impl Spring {
    pub fn at(value: f32) -> Self {
        Self { value, target: value, offset: 0.0, velocity: 0.0, tolerance: 0.001 }
    }

    pub fn retarget(&mut self, target: f32) {
        if target != self.target {
            self.target = target;
            self.offset = self.value - target;
            self.tolerance = (self.offset.abs() * 0.002).max(0.0005);
        }
    }

    pub fn snap(&mut self, value: f32) {
        *self = Self::at(value);
    }

    pub fn is_settled(&self) -> bool {
        self.offset == 0.0 && self.velocity == 0.0
    }

    /// Advances by `dt` seconds with the exact solution, so the result does not depend on the
    /// refresh rate and a long pause cannot make it unstable.
    pub fn step(&mut self, spec: SpringSpec, dt: f32) {
        if self.is_settled() {
            return;
        }
        let omega = spec.stiffness.sqrt();
        let x = self.offset;
        let v = self.velocity;
        let (next_x, next_v) = if spec.damping < 1.0 {
            let decay_rate = spec.damping * omega;
            let freq = omega * (1.0 - spec.damping * spec.damping).sqrt();
            let decay = (-decay_rate * dt).exp();
            let (sin, cos) = (freq * dt).sin_cos();
            let c = (v + decay_rate * x) / freq;
            let next_x = decay * (x * cos + c * sin);
            (next_x, decay * (c * freq * cos - x * freq * sin) - decay_rate * next_x)
        } else {
            let decay = (-omega * dt).exp();
            let c = v + omega * x;
            let next_x = (x + c * dt) * decay;
            (next_x, c * decay - omega * next_x)
        };
        if next_x.abs() < self.tolerance && next_v.abs() < self.tolerance * omega {
            self.value = self.target;
            self.offset = 0.0;
            self.velocity = 0.0;
        } else {
            self.value = self.target + next_x;
            self.offset = next_x;
            self.velocity = next_v;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(spec: SpringSpec, dt: f32) -> (f32, f32, f32) {
        let mut s = Spring::at(0.0);
        s.retarget(1.0);
        let (mut time, mut peak) = (0.0, 0.0f32);
        while !s.is_settled() {
            s.step(spec, dt);
            time += dt;
            peak = peak.max(s.value);
            assert!(time < 3.0, "never settles");
        }
        (time, peak, s.value)
    }

    #[test]
    fn springs_settle_on_target_at_any_refresh_rate() {
        for spec in [motion::FAST_SPATIAL, motion::DEFAULT_SPATIAL, motion::SLOW_SPATIAL, motion::DEFAULT_EFFECTS] {
            for hz in [30.0, 60.0, 144.0, 240.0] {
                assert_eq!(run(spec, 1.0 / hz).2, 1.0);
            }
        }
    }

    #[test]
    fn settles_at_the_far_end_of_a_wide_screen() {
        for target in [2281.7, 7679.3] {
            let mut s = Spring::at(target - 300.0);
            s.retarget(target);
            for _ in 0..400 {
                s.step(motion::DEFAULT_SPATIAL, 1.0 / 144.0);
            }
            assert!(s.is_settled() && s.value == target);
        }
    }

    #[test]
    fn spatial_overshoots_and_effects_do_not() {
        assert!(run(motion::FAST_SPATIAL, 1.0 / 144.0).1 > 1.05);
        assert!(run(motion::DEFAULT_EFFECTS, 1.0 / 144.0).1 <= 1.0);
    }

    #[test]
    fn step_size_does_not_change_the_path() {
        let (mut a, mut b) = (Spring::at(0.0), Spring::at(0.0));
        a.retarget(1.0);
        b.retarget(1.0);
        for _ in 0..10 {
            a.step(motion::DEFAULT_SPATIAL, 0.01);
        }
        b.step(motion::DEFAULT_SPATIAL, 0.1);
        assert!((a.value - b.value).abs() < 1e-3);
    }
}
