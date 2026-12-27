//! What stands in front of the clock.
//!
//! Without help, Monet looks for the sky: everything that is connected to the upper edge and changes only little by little.
//! What is left is the front. That fits landscapes, buildings and things before a plain background. For everything else
//! the user can give a mask.

use std::path::Path;

use monet_platform::{Image, image};
use monet_ui::Point;

use super::paint;

/// Longest side on which the front is looked for. Finer edges do not show behind a clock.
pub const LOOK: u32 = 1600;

/// How much each pixel belongs to the front, 0 to 255.
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    pub width: u32,
    pub height: u32,
    pub cover: Vec<u8>,
}

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    // The eye sees green best and blue worst.
    let d = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    (0.9 * d[0] * d[0] + 1.8 * d[1] * d[1] + 0.6 * d[2] * d[2]).sqrt()
}

/// Finds the front of a picture. `tolerance` from 0 to 1 is how much the sky may differ from pixel to pixel.
/// None when there is no sky, or nothing else.
pub fn find(picture: &Image, tolerance: f32) -> Option<Mask> {
    let (w, h) = (picture.width as usize, picture.height as usize);
    if w < 8 || h < 8 {
        return None;
    }
    let pixel = |i: usize| -> [f32; 3] { std::array::from_fn(|c| f32::from(picture.bgra[i * 4 + 2 - c])) };
    // Against the colour of the sky so far, which follows slowly, so that it can go from blue to orange.
    let limit = 6.0 + tolerance.clamp(0.0, 1.0) * 60.0;
    let mut sky = vec![false; w * h];
    let mut wave: Vec<(u32, [f32; 3])> = Vec::with_capacity(w * 4);
    sky[..w].fill(true);
    wave.extend((0..w).map(|x| (x as u32, pixel(x))));
    let mut next = vec![];
    while !wave.is_empty() {
        for (i, color) in wave.drain(..) {
            let i = i as usize;
            let (x, y) = (i % w, i / w);
            let around = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)];
            for n in around.into_iter().flatten() {
                if sky[n] {
                    continue;
                }
                let here = pixel(n);
                if far(here, color) < limit {
                    sky[n] = true;
                    next.push((n as u32, std::array::from_fn(|c| color[c] * 0.94 + here[c] * 0.06)));
                }
            }
        }
        std::mem::swap(&mut wave, &mut next);
    }
    keep_large(&mut sky, w, h);
    let part = sky.iter().filter(|s| **s).count() as f32 / (w * h) as f32;
    if !(0.04..=0.97).contains(&part) {
        return None;
    }
    let mut cover: Vec<u8> = sky.iter().map(|s| if *s { 0 } else { 255 }).collect();
    // Twice, which makes the edge soft without corners.
    let radius = (w.max(h) / 1000).max(1);
    soften(&mut cover, w, h, radius);
    soften(&mut cover, w, h, radius);
    Some(Mask { width: w as u32, height: h as u32, cover })
}

/// Birds, stars and noise in the sky are sky, unless they are large.
fn keep_large(sky: &mut [bool], w: usize, h: usize) {
    let smallest = w * h / 150;
    let mut seen = sky.to_vec();
    let mut island = vec![];
    for start in 0..w * h {
        if seen[start] {
            continue;
        }
        island.clear();
        island.push(start);
        seen[start] = true;
        let (mut at, mut lowest) = (0, 0);
        while at < island.len() {
            let i = island[at];
            at += 1;
            let (x, y) = (i % w, i / w);
            lowest = lowest.max(y);
            let around = [(x > 0).then(|| i - 1), (x + 1 < w).then(|| i + 1), (y > 0).then(|| i - w), (y + 1 < h).then(|| i + w)];
            for n in around.into_iter().flatten() {
                if !seen[n] {
                    seen[n] = true;
                    island.push(n);
                }
            }
        }
        if island.len() < smallest && lowest + 1 < h {
            island.iter().for_each(|i| sky[*i] = true);
        }
    }
}

/// The mean of the neighbours, first along the rows and then along the columns.
fn soften(values: &mut [u8], w: usize, h: usize, radius: usize) {
    let mut line = vec![0u8; w.max(h)];
    let mut pass = |start: usize, step: usize, count: usize| {
        for (i, v) in line[..count].iter_mut().enumerate() {
            *v = values[start + i * step];
        }
        let at = |i: isize| u32::from(line[i.clamp(0, count as isize - 1) as usize]);
        let r = radius as isize;
        let mut sum: u32 = (-r..=r).map(at).sum();
        for i in 0..count {
            values[start + i * step] = (sum / (2 * radius as u32 + 1)) as u8;
            sum = sum + at(i as isize + r + 1) - at(i as isize - r);
        }
    };
    (0..h).for_each(|y| pass(y * w, 1, w));
    (0..w).for_each(|x| pass(x, w, h));
}

/// A mask of the user: what is not transparent is the front. A picture without transparency counts by its brightness.
fn from_picture(picture: &Image) -> Mask {
    let pixels = picture.bgra.as_chunks::<4>().0;
    let opaque = pixels.iter().all(|p| p[3] == 255);
    let light = |p: &[u8; 4]| ((u32::from(p[0]) + 2 * u32::from(p[1]) + u32::from(p[2])) / 4) as u8;
    let cover = pixels.iter().map(|p| if opaque { light(p) } else { p[3] }).collect();
    Mask { width: picture.width, height: picture.height, cover }
}

/// The front of a wallpaper: the mask file of the user, what was painted for it, or what is not sky.
pub fn mask_of(wallpaper: &Path, own: &Path, tolerance: f32) -> Option<Mask> {
    if !own.as_os_str().is_empty() {
        return image::load_file(own, LOOK).map(|p| from_picture(&p));
    }
    let painted = paint::file_of(wallpaper);
    if painted.is_file() {
        return image::load_file(&painted, LOOK).map(|p| from_picture(&p));
    }
    find(&image::load_file(wallpaper, LOOK)?, tolerance)
}

/// The front of a part of the picture, premultiplied. `part` is left, top, right and bottom in its pixels. The mask may
/// have another size.
pub fn cut_out(picture: &Image, mask: &Mask, part: [u32; 4]) -> Image {
    let [left, top, right, bottom] = part;
    let (w, h) = (picture.width as f32, picture.height as f32);
    let pixels = picture.bgra.as_chunks::<4>().0;
    let mut bgra = Vec::with_capacity(((right - left) * (bottom - top) * 4) as usize);
    for y in top..bottom {
        for x in left..right {
            let cover = mask.at(x as f32 / w, y as f32 / h);
            bgra.extend(pixels[(y * picture.width + x) as usize].map(|v| (f32::from(v) * cover) as u8));
        }
    }
    Image { width: right - left, height: bottom - top, bgra }
}

/// The front as a black shape on a small picture, which is soft when it is drawn large.
pub fn shadow(mask: &Mask) -> Image {
    const WIDTH: u32 = 160;
    let height = (WIDTH * mask.height / mask.width.max(1)).clamp(1, 640);
    let at = |i: u32| mask.at((i % WIDTH) as f32 / WIDTH as f32, (i / WIDTH) as f32 / height as f32);
    let mut cover: Vec<u8> = (0..WIDTH * height).map(|i| (at(i) * 255.0) as u8).collect();
    soften(&mut cover, WIDTH as usize, height as usize, 1);
    Image { width: WIDTH, height, bgra: cover.into_iter().flat_map(|c| [0, 0, 0, c]).collect() }
}

impl Mask {
    pub fn scaled(&self, width: u32, height: u32) -> Self {
        let at = |i: u32| self.at((i % width) as f32 / width as f32, (i / width) as f32 / height as f32);
        Self { width, height, cover: (0..width * height).map(|i| (at(i) * 255.0) as u8).collect() }
    }

    /// Adds a round spot with a soft edge, or takes it away. All in pixels.
    pub fn dab(&mut self, c: Point, radius: f32, add: bool) {
        let edge = (radius * 0.2).max(1.0);
        let range = |middle: f32, size: u32| {
            let end = |v: f32| (v.max(0.0) as u32).min(size);
            end(middle - radius - 1.0)..end(middle + radius + 2.0)
        };
        for y in range(c.y, self.height) {
            for x in range(c.x, self.width) {
                let away = (x as f32 - c.x).hypot(y as f32 - c.y);
                let strength = (((radius - away) / edge + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                let value = &mut self.cover[(y * self.width + x) as usize];
                *value = if add { (*value).max(strength) } else { (*value).min(255 - strength) };
            }
        }
    }

    /// The value at a place from 0 to 1, between the pixels where needed.
    fn at(&self, x: f32, y: f32) -> f32 {
        let (w, h) = (self.width as usize, self.height as usize);
        let (x, y) = ((x * w as f32).clamp(0.0, w as f32 - 1.0), (y * h as f32).clamp(0.0, h as f32 - 1.0));
        let (left, top) = (x as usize, y as usize);
        let (dx, dy) = (x - left as f32, y - top as f32);
        let v = |x: usize, y: usize| f32::from(self.cover[y.min(h - 1) * w + x.min(w - 1)]);
        let row = |y: usize| v(left, y) * (1.0 - dx) + v(left + 1, y) * dx;
        (row(top) * (1.0 - dy) + row(top + 1) * dy) / 255.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A sky from blue to orange over dark hills, with a bird.
    fn landscape() -> Image {
        let (w, h) = (200u32, 120u32);
        let bgra = (0..w * h).flat_map(|i| {
            let (x, y) = (i % w, i / w);
            let hill = 70.0 + 15.0 * (x as f32 / 20.0).sin();
            let bird = (90..94).contains(&x) && (20..22).contains(&y);
            if y as f32 > hill || bird { [30, 40, 20, 255] } else { [(200 - y) as u8, 150, (60 + 2 * y) as u8, 255] }
        });
        Image { width: w, height: h, bgra: bgra.collect() }
    }

    #[test]
    fn the_sky_ends_at_the_hills() {
        let picture = landscape();
        let mask = find(&picture, 0.35).unwrap();
        let at = |x: usize, y: usize| mask.cover[y * 200 + x];
        assert_eq!((at(5, 5), at(150, 40), at(100, 118), at(60, 100)), (0, 0, 255, 255));
        assert_eq!(at(92, 21), 0, "a bird does not hide the clock");
        // Soft at the edge.
        assert!(mask.cover.iter().any(|v| (30..220).contains(v)));
        let front = cut_out(&picture, &mask, [0, 0, 200, 120]);
        assert_eq!((&front.bgra[..4], front.bgra[(118 * 200 + 100) * 4 + 3]), (&[0u8, 0, 0, 0][..], 255));
        let part = cut_out(&picture, &mask, [50, 100, 70, 119]);
        assert_eq!((part.width, part.height, &part.bgra[..4]), (20, 19, &front.bgra[(100 * 200 + 50) * 4..][..4]));
        assert_eq!(shadow(&mask).width, 160);
    }

    #[test]
    fn pictures_without_a_sky_or_without_a_front() {
        let plain = |f: fn(u32) -> u8| Image { width: 64, height: 64, bgra: (0..64 * 64).flat_map(|i| [f(i), f(i), f(i), 255]).collect() };
        assert_eq!(find(&plain(|_| 90), 0.3), None);
        // Wild noise from the first row on.
        assert_eq!(find(&plain(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8), 0.0), None);
        assert_eq!(find(&Image { width: 2, height: 2, bgra: vec![0; 16] }, 0.3), None);
    }

    #[test]
    fn masks_of_the_user_by_transparency_or_brightness() {
        let clear = Image { width: 2, height: 1, bgra: vec![0, 0, 0, 0, 9, 9, 9, 200] };
        let gray = Image { width: 2, height: 1, bgra: vec![0, 0, 0, 255, 255, 255, 255, 255] };
        assert_eq!((from_picture(&clear).cover, from_picture(&gray).cover), (vec![0, 200], vec![0, 255]));
    }

    /// `MONET_PICTURE=<file> MONET_SHEET=<file.png> cargo test -p monet-shell front_of -- --ignored` writes what is found.
    #[test]
    #[ignore = "writes a picture to look at"]
    fn front_of_a_picture() {
        let path = std::path::PathBuf::from(std::env::var("MONET_PICTURE").unwrap());
        let start = std::time::Instant::now();
        let mask = mask_of(&path, Path::new(""), 0.35);
        println!("{:?} {}", start.elapsed(), mask.is_some());
        if let Some(mask) = mask {
            let picture = image::load_file(&path, 1600).unwrap();
            let mut front = cut_out(&picture, &mask, [0, 0, picture.width, picture.height]);
            // On pink, because the file is written without transparency.
            front.bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|p| {
                let clear = 255 - p[3];
                *p = [p[0].saturating_add(clear), p[1], p[2].saturating_add(clear), 255];
            });
            std::fs::write(std::env::var("MONET_SHEET").unwrap(), image::encode_png(&front).unwrap()).unwrap();
        }
    }
}
