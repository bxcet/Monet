use material_colors::{
    color::Rgb,
    dynamic_color::{SpecVersion, Variant as McuVariant},
    image::extract_color,
    theme::ThemeBuilder,
};
use serde::{Deserialize, Serialize};

use crate::Color;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Variant {
    #[default]
    TonalSpot,
    Vibrant,
    Expressive,
    Fidelity,
    Content,
    Neutral,
    Monochrome,
    Rainbow,
    FruitSalad,
}

impl Variant {
    pub const ALL: [(Self, &'static str); 9] = [
        (Self::TonalSpot, "Tonal spot"),
        (Self::Vibrant, "Vibrant"),
        (Self::Expressive, "Expressive"),
        (Self::Fidelity, "Fidelity"),
        (Self::Content, "Content"),
        (Self::Neutral, "Neutral"),
        (Self::Monochrome, "Monochrome"),
        (Self::Rainbow, "Rainbow"),
        (Self::FruitSalad, "Fruit salad"),
    ];
}

/// Everything that decides a scheme's colours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SchemeSpec {
    /// `0xRRGGBB`
    pub seed: u32,
    pub variant: Variant,
    pub dark: bool,
    /// -1 (reduced) to 1 (high); 0 is standard.
    pub contrast: f32,
    /// Pure black background in dark mode.
    pub oled: bool,
}

macro_rules! scheme {
    ($($role:ident)*) => {
        /// The colour roles of one theme. Interfaces use these and never literal colours.
        #[derive(Clone, Debug, PartialEq)]
        pub struct Scheme { pub dark: bool, $(pub $role: Color,)* }

        impl Scheme {
            pub fn lerp(&self, to: &Self, t: f32) -> Self {
                Self { dark: to.dark, $($role: self.$role.lerp(to.$role, t),)* }
            }

            pub fn new(spec: SchemeSpec) -> Self {
                let variant = match spec.variant {
                    Variant::TonalSpot => McuVariant::TonalSpot,
                    Variant::Vibrant => McuVariant::Vibrant,
                    Variant::Expressive => McuVariant::Expressive,
                    Variant::Fidelity => McuVariant::Fidelity,
                    Variant::Content => McuVariant::Content,
                    Variant::Neutral => McuVariant::Neutral,
                    Variant::Monochrome => McuVariant::Monochrome,
                    Variant::Rainbow => McuVariant::Rainbow,
                    Variant::FruitSalad => McuVariant::FruitSalad,
                };
                let schemes = ThemeBuilder::with_source(Rgb::from_u32(spec.seed))
                    .variant(variant)
                    .contrast_level(f64::from(spec.contrast.clamp(-1.0, 1.0)))
                    .spec_version(SpecVersion::Spec2021)
                    .build()
                    .schemes;
                let s = if spec.dark { schemes.dark } else { schemes.light };
                let color = |c: Rgb| Color::rgb(c.as_u32() & 0xff_ffff);
                let mut scheme = Self { dark: spec.dark, $($role: color(s.$role),)* };
                if spec.dark && spec.oled {
                    scheme.blacken();
                }
                scheme
            }
        }
    };
}

scheme! {
    primary on_primary primary_container on_primary_container
    secondary on_secondary secondary_container on_secondary_container
    tertiary on_tertiary tertiary_container on_tertiary_container
    error on_error error_container on_error_container
    surface on_surface surface_variant on_surface_variant
    surface_dim surface_bright
    surface_container_lowest surface_container_low surface_container
    surface_container_high surface_container_highest
    outline outline_variant
    inverse_surface inverse_on_surface inverse_primary
    scrim shadow
    primary_fixed primary_fixed_dim on_primary_fixed on_primary_fixed_variant
    secondary_fixed secondary_fixed_dim on_secondary_fixed on_secondary_fixed_variant
    tertiary_fixed tertiary_fixed_dim on_tertiary_fixed on_tertiary_fixed_variant
}

impl Scheme {
    /// OLED black: the background becomes black and containers move halfway to it,
    /// which keeps their order and their contrast with text.
    fn blacken(&mut self) {
        let black = Color::rgb(0);
        self.surface = black;
        self.surface_dim = black;
        self.surface_container_lowest = black;
        for c in [
            &mut self.surface_container_low,
            &mut self.surface_container,
            &mut self.surface_container_high,
            &mut self.surface_container_highest,
        ] {
            *c = c.lerp(black, 0.45);
        }
    }
}

/// Picks the seed colour of an image. Pass at most about 128 x 128 pixels (`0xRRGGBB`).
pub fn seed_from_pixels(pixels: impl Iterator<Item = u32>) -> u32 {
    let pixels: Vec<Rgb> = pixels.map(Rgb::from_u32).collect();
    extract_color(&pixels).as_u32() & 0xff_ffff
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color) -> f32 {
        let l = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
        0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b)
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_stays_readable_in_every_variant() {
        for (variant, name) in Variant::ALL {
            for dark in [false, true] {
                for seed in [0x4285f4, 0xb33b15, 0x3c6e47, 0x808080, 0xffff00] {
                    for oled in [false, true] {
                        let s = Scheme::new(SchemeSpec { seed, variant, dark, contrast: 0.0, oled });
                        for (fg, bg) in [
                            (s.on_surface, s.surface),
                            (s.on_surface, s.surface_container_highest),
                            (s.on_surface_variant, s.surface_container),
                            (s.on_primary, s.primary),
                            (s.on_primary_container, s.primary_container),
                            (s.on_secondary_container, s.secondary_container),
                        ] {
                            assert!(contrast(fg, bg) >= 4.4, "{name} dark={dark} seed={seed:06x}: {}", contrast(fg, bg));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn baseline_matches_the_published_purple_theme() {
        let s = Scheme::new(SchemeSpec { seed: 0x6750a4, variant: Variant::TonalSpot, dark: false, contrast: 0.0, oled: false });
        assert_eq!(format!("{:06x}", s.primary.to_rgb()), "65558f");
        assert_eq!(format!("{:06x}", s.surface.to_rgb()), "fdf7ff");
    }

    #[test]
    fn seed_comes_from_the_dominant_colour() {
        let blue = std::iter::repeat_n(0x1a5fb4, 900).chain(std::iter::repeat_n(0xffffff, 100));
        let seed = Color::rgb(seed_from_pixels(blue));
        assert!(seed.b > seed.r && seed.b > seed.g);
    }
}
