/// Device-independent pixels, y down.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

pub const fn point(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// Layout works by cutting pieces off a rectangle, so most views need no other layout code.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn center(&self) -> Point {
        point(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.right() && p.y >= self.y && p.y < self.bottom()
    }

    pub fn inset(&self, d: f32) -> Self {
        self.inset_xy(d, d)
    }

    pub fn inset_xy(&self, dx: f32, dy: f32) -> Self {
        rect(self.x + dx, self.y + dy, (self.w - 2.0 * dx).max(0.0), (self.h - 2.0 * dy).max(0.0))
    }

    pub fn translate(&self, dx: f32, dy: f32) -> Self {
        rect(self.x + dx, self.y + dy, self.w, self.h)
    }

    pub fn lerp(&self, to: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        rect(mix(self.x, to.x), mix(self.y, to.y), mix(self.w, to.w).max(0.0), mix(self.h, to.h).max(0.0))
    }

    pub fn intersect(&self, o: Self) -> Self {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(x, y, (self.right().min(o.right()) - x).max(0.0), (self.bottom().min(o.bottom()) - y).max(0.0))
    }

    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }

    /// A `w` x `h` rectangle with the same centre.
    pub fn centered(&self, w: f32, h: f32) -> Self {
        rect(self.x + (self.w - w) / 2.0, self.y + (self.h - h) / 2.0, w, h)
    }

    pub fn cut_left(&mut self, w: f32) -> Self {
        let w = w.min(self.w);
        let piece = rect(self.x, self.y, w, self.h);
        self.x += w;
        self.w -= w;
        piece
    }

    pub fn cut_right(&mut self, w: f32) -> Self {
        let w = w.min(self.w);
        self.w -= w;
        rect(self.right(), self.y, w, self.h)
    }

    pub fn cut_top(&mut self, h: f32) -> Self {
        let h = h.min(self.h);
        let piece = rect(self.x, self.y, self.w, h);
        self.y += h;
        self.h -= h;
        piece
    }

    pub fn cut_bottom(&mut self, h: f32) -> Self {
        let h = h.min(self.h);
        self.h -= h;
        rect(self.x, self.bottom(), self.w, h)
    }
}

/// Corner radii, clockwise from the top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corners(pub [f32; 4]);

impl From<f32> for Corners {
    fn from(r: f32) -> Self {
        Self([r; 4])
    }
}

impl Corners {
    /// Corners of item `index` in a connected list or row of `count` items.
    pub fn connected(index: usize, count: usize, outer: f32, inner: f32, vertical: bool) -> Self {
        let first = if index == 0 { outer } else { inner };
        let last = if index + 1 == count { outer } else { inner };
        if vertical { Self([first, first, last, last]) } else { Self([first, last, last, first]) }
    }

    pub fn lerp(self, to: Self, t: f32) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + (to.0[i] - self.0[i]) * t))
    }

    pub(crate) fn clamped(self, w: f32, h: f32) -> Self {
        let max = w.min(h) / 2.0;
        Self(self.0.map(|r| r.clamp(0.0, max.max(0.0))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutting_never_leaves_the_parent() {
        let mut r = rect(10.0, 0.0, 100.0, 20.0);
        assert_eq!(r.cut_left(30.0), rect(10.0, 0.0, 30.0, 20.0));
        assert_eq!(r.cut_right(30.0), rect(80.0, 0.0, 30.0, 20.0));
        assert_eq!(r.cut_left(500.0), rect(40.0, 0.0, 40.0, 20.0));
        assert!(r.is_empty());
    }

    #[test]
    fn connected_corners_round_only_the_ends() {
        assert_eq!(Corners::connected(0, 3, 20.0, 4.0, true).0, [20.0, 20.0, 4.0, 4.0]);
        assert_eq!(Corners::connected(1, 3, 20.0, 4.0, true).0, [4.0; 4]);
        assert_eq!(Corners::connected(0, 1, 20.0, 4.0, false).0, [20.0; 4]);
    }
}
