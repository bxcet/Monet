/// Straight-alpha sRGB, 0..1 per channel. Same layout as `D2D1_COLOR_F`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const TRANSPARENT: Self = Self { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    /// `0xRRGGBB`, opaque.
    pub const fn rgb(value: u32) -> Self {
        Self { r: ((value >> 16) & 0xff) as f32 / 255.0, g: ((value >> 8) & 0xff) as f32 / 255.0, b: (value & 0xff) as f32 / 255.0, a: 1.0 }
    }

    pub fn to_rgb(self) -> u32 {
        let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u32;
        channel(self.r) << 16 | channel(self.g) << 8 | channel(self.b)
    }

    /// Multiplies the alpha.
    pub fn alpha(self, a: f32) -> Self {
        Self { a: self.a * a, ..self }
    }

    pub fn lerp(self, to: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self { r: mix(self.r, to.r), g: mix(self.g, to.g), b: mix(self.b, to.b), a: mix(self.a, to.a) }
    }

    /// Draws `top` over `self`, which must be opaque.
    pub fn with_layer(self, top: Self, opacity: f32) -> Self {
        Self { a: self.a, ..self.lerp(Self { a: self.a, ..top }, opacity) }
    }
}
