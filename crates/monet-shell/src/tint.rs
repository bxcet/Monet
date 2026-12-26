//! Material You themed icons: recolours an application icon with two colours of the theme.

use monet_material::Color;
use monet_platform::Image;

fn luminance(p: &[u8]) -> f32 {
    (0.0722 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.2126 * f32::from(p[2])) / 255.0
}

/// Maps the icon's own light and dark parts to `plate` and `glyph`.
///
/// Most icons are either a shape on nothing or a shape on an opaque plate. For the second kind the
/// plate's brightness is read from the edge and becomes the theme's plate colour, so that a dark
/// logo on white and a white logo on blue look the same.
pub fn themed(image: &Image, plate: Color, glyph: Color) -> Image {
    let (w, h) = (image.width as usize, image.height as usize);
    let pixels = image.bgra.as_chunks::<4>().0;
    // Pixels a little inside the edge, where rounded plates are already opaque.
    let inset = w.min(h) / 8;
    let (mut opaque, mut edge, mut count) = (0, 0.0, 0);
    for (i, p) in pixels.iter().enumerate() {
        let (x, y) = (i % w, i / w);
        let on_ring = (x == inset || x + inset + 1 == w || y == inset || y + inset + 1 == h)
            && (inset..w - inset).contains(&x)
            && (inset..h - inset).contains(&y);
        if on_ring {
            count += 1;
            if p[3] > 200 {
                opaque += 1;
                edge += luminance(p);
            }
        }
    }
    let has_plate = count > 0 && opaque * 10 > count * 8;
    let base = if has_plate { edge / opaque as f32 } else { 0.0 };
    // Stretch the brightness range that the icon uses over the whole colour range.
    let distance = |p: &[u8; 4]| {
        let l = (luminance(p) * 255.0 / f32::from(p[3].max(1))).min(1.0);
        if has_plate { (l - base).abs() } else { l }
    };
    let (mut low, mut high) = (f32::MAX, 0.0f32);
    for p in pixels.iter().filter(|p| p[3] > 128) {
        let d = distance(p);
        (low, high) = (low.min(d), high.max(d));
    }
    let range = high - low;
    let mut out = Vec::with_capacity(image.bgra.len());
    for p in pixels {
        let t = if range > 0.08 { ((distance(p) - low) / range).clamp(0.0, 1.0) } else { 1.0 };
        // Without a plate the darkest part must still be visible on the taskbar.
        let c = if has_plate { plate.lerp(glyph, t) } else { plate.lerp(glyph, 0.45 + 0.55 * t) };
        let a = f32::from(p[3]) / 255.0;
        out.extend([c.b * a, c.g * a, c.r * a, a].map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
    }
    Image { width: image.width, height: image.height, bgra: out }
}

/// Recolours an icon that uses only white or only black, as many tray icons do. Such an icon is drawn
/// for one theme of Windows and would vanish on the other kind of background.
pub fn single_color(image: &Image, color: Color) -> Option<Image> {
    let pixels = image.bgra.as_chunks::<4>().0;
    let (mut low, mut high) = (1.0f32, 0.0f32);
    for p in pixels.iter().filter(|p| p[3] > 100) {
        let straight = |c: u8| f32::from(c) / f32::from(p[3]);
        let (b, g, r) = (straight(p[0]), straight(p[1]), straight(p[2]));
        low = low.min(b.min(g).min(r));
        high = high.max(b.max(g).max(r));
    }
    // Also false when nothing is visible, where `low` is still 1 and `high` still 0.
    if !(low > 0.8 && high > 0.8 || high < 0.2 && low < 0.2) {
        return None;
    }
    let bgra = pixels
        .iter()
        .flat_map(|p| {
            let a = f32::from(p[3]) / 255.0;
            [color.b * a, color.g * a, color.r * a, a].map(|v| (v * 255.0).round() as u8)
        })
        .collect();
    Some(Image { width: image.width, height: image.height, bgra })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(plate: [u8; 4], glyph: [u8; 4]) -> Image {
        let bgra =
            (0..32 * 32).flat_map(|i| if (12..20).contains(&(i % 32)) && (12..20).contains(&(i / 32)) { glyph } else { plate }).collect();
        Image { width: 32, height: 32, bgra }
    }

    #[test]
    fn plates_and_glyphs_get_the_theme_colours_whichever_is_lighter() {
        let (plate, glyph) = (Color::rgb(0x102030), Color::rgb(0xd0e0f0));
        for (p, g) in [([255; 4], [0, 0, 0, 255]), ([200, 80, 0, 255], [255; 4])] {
            let out = themed(&icon(p, g), plate, glyph);
            assert_eq!(out.bgra[..4], [0x30, 0x20, 0x10, 255]);
            let middle = (16 * 32 + 16) * 4;
            assert_eq!(out.bgra[middle..middle + 4], [0xf0, 0xe0, 0xd0, 255]);
        }
    }

    #[test]
    fn only_single_coloured_icons_are_recoloured() {
        let red = Color::rgb(0xff0000);
        for (glyph, expected) in [
            ([255; 4], true),
            ([128, 128, 128, 128], true),
            ([0, 0, 0, 255], true),
            ([0, 0, 255, 255], false),
            ([128, 128, 128, 255], false),
        ] {
            let out = single_color(&icon([0; 4], glyph), red);
            assert_eq!(out.is_some(), expected, "{glyph:?}");
            if let Some(out) = out {
                let middle = (16 * 32 + 16) * 4;
                assert_eq!(out.bgra[middle..middle + 4], [0, 0, glyph[3], glyph[3]]);
            }
        }
        assert!(single_color(&icon([0; 4], [0; 4]), red).is_none());
        assert!(single_color(&icon([255; 4], [0, 0, 0, 255]), red).is_none());
    }

    #[test]
    fn transparent_parts_stay_transparent() {
        let out = themed(&icon([0; 4], [10, 10, 200, 255]), Color::rgb(0), Color::rgb(0xffffff));
        assert_eq!(out.bgra[..4], [0; 4]);
        assert_eq!(out.bgra[(16 * 32 + 16) * 4 + 3], 255);
    }
}
