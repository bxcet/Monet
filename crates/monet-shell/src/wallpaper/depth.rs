//! What stands in front of the clock.
//!
//! Without help, Monet looks for the sky: everything that is connected to the upper edge and changes only little by little.
//! What is left is the front. That fits landscapes, buildings and things before a plain background. For people and things before
//! anything else there is a small model, and the user can give a mask.

use std::{os::windows::process::CommandExt, path::Path, process::Command};

use monet_platform::{Image, image, subject};
use monet_ui::Point;

use super::{paint, write_picture};
use crate::config::{DepthClock, FrontOf};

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

/// The front of a wallpaper: the mask file of the user, what was painted for it, or what Monet finds.
pub fn mask_of(wallpaper: &Path, clock: &DepthClock) -> Option<Mask> {
    let own = &clock.mask;
    if !own.as_os_str().is_empty() {
        return image::load_file(own, LOOK).map(|p| from_picture(&p));
    }
    let painted = paint::file_of(wallpaper);
    if painted.is_file() {
        return image::load_file(&painted, LOOK).map(|p| from_picture(&p));
    }
    look(wallpaper, clock)
}

/// The front as Monet finds it.
pub fn look(wallpaper: &Path, clock: &DepthClock) -> Option<Mask> {
    if clock.front == FrontOf::Sky {
        return find(&image::load_file(wallpaper, LOOK)?, clock.tolerance);
    }
    let file = paint::file_of(wallpaper).with_extension("found.png");
    if !file.is_file() {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // A process of its own, because Windows keeps the memory of the model until it ends.
        let run = std::env::current_exe()
            .and_then(|exe| Command::new(exe).arg("--find-front").arg(wallpaper).arg(&file).creation_flags(CREATE_NO_WINDOW).status());
        if let Err(error) = run {
            monet_recovery::log(&format!("people and things in the wallpaper: {error}"));
        }
    }
    image::load_file(&file, LOOK).map(|p| from_picture(&p))
}

/// What `--find-front <picture> <file>` does: finds people and things, and writes the mask.
pub fn write_things(wallpaper: &Path, file: &Path) -> Result<(), String> {
    let picture = image::load_file(wallpaper, LOOK).ok_or("the picture cannot be read")?;
    let small = image::load_file(wallpaper, 2 * subject::SIDE).ok_or("the picture cannot be read")?;
    let side = subject::SIDE;
    let rough = Mask { width: side, height: side, cover: subject::find(&small).map_err(|e| e.message())? };
    let mask = refine(&picture, &rough);
    let bgra = mask.cover.iter().flat_map(|c| [*c, *c, *c, 255]).collect();
    std::fs::create_dir_all(file.parent().ok_or("no folder")?).map_err(|e| e.to_string())?;
    write_picture(file, &Image { width: mask.width, height: mask.height, bgra })
}

/// The mean of the neighbours of each value, in a square.
fn mean(values: &[f32], w: usize, h: usize, radius: usize) -> Vec<f32> {
    let mut out = values.to_vec();
    let mut line = vec![];
    for (count, length, step, next) in [(h, w, 1, w), (w, h, w, 1)] {
        for start in (0..count).map(|i| i * next) {
            line.clear();
            line.extend((0..length).map(|i| out[start + i * step]));
            let mut sum: f64 = line[..radius.min(length)].iter().map(|v| f64::from(*v)).sum();
            for i in 0..length {
                if i + radius < length {
                    sum += f64::from(line[i + radius]);
                }
                if i > radius {
                    sum -= f64::from(line[i - radius - 1]);
                }
                let around = (i + radius).min(length - 1) - i.saturating_sub(radius) + 1;
                out[start + i * step] = (sum / around as f64) as f32;
            }
        }
    }
    out
}

/// Lets a rough mask follow the edges in the picture. A guided filter: in each neighbourhood, the mask is a multiple of the brightness.
fn refine(picture: &Image, rough: &Mask) -> Mask {
    let (w, h) = (picture.width as usize, picture.height as usize);
    let radius = (w.max(h) / 60).max(1);
    let mean = |v: &[f32]| mean(v, w, h, radius);
    let product = |a: &[f32], b: &[f32]| -> Vec<f32> { a.iter().zip(b).map(|(a, b)| a * b).collect() };
    let gray = |p: &[u8; 4]| (f32::from(p[0]) + 2.0 * f32::from(p[1]) + f32::from(p[2])) / 1020.0;
    let light: Vec<f32> = picture.bgra.as_chunks::<4>().0.iter().map(gray).collect();
    let cover: Vec<f32> = (0..w * h).map(|i| rough.at((i % w) as f32 / w as f32, (i / w) as f32 / h as f32)).collect();
    let (mean_l, mean_c) = (mean(&light), mean(&cover));
    let (both, square) = (mean(&product(&light, &cover)), mean(&product(&light, &light)));
    let slope: Vec<f32> = (0..w * h).map(|i| (both[i] - mean_l[i] * mean_c[i]) / (square[i] - mean_l[i] * mean_l[i] + 0.0005)).collect();
    let rest: Vec<f32> = (0..w * h).map(|i| mean_c[i] - slope[i] * mean_l[i]).collect();
    let (slope, rest) = (mean(&slope), mean(&rest));
    let sharp = |i: usize| {
        let v = ((slope[i] * light[i] + rest[i] - 0.25) / 0.5).clamp(0.0, 1.0);
        (v * v * (3.0 - 2.0 * v) * 255.0) as u8
    };
    Mask { width: picture.width, height: picture.height, cover: (0..w * h).map(sharp).collect() }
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
    fn a_rough_mask_follows_the_edges() {
        // Light on the left, dark on the right, and a mask whose edge is soft and a little beside it.
        let (w, h) = (240u32, 120u32);
        let dot = |i: u32| if i % w < 120 { [230, 230, 230, 255] } else { [20, 20, 20, 255] };
        let picture = Image { width: w, height: h, bgra: (0..w * h).flat_map(dot).collect() };
        let rough =
            Mask { width: 48, height: 24, cover: (0..48 * 24).map(|i| ((i % 48) as f32 * 40.0 - 850.0).clamp(0.0, 255.0) as u8).collect() };
        let fine = refine(&picture, &rough);
        let at = |x: u32| fine.cover[(60 * w + x) as usize];
        assert!(at(10) < 10 && at(117) < 70 && at(122) > 130 && at(230) > 245, "{} {} {} {}", at(10), at(117), at(122), at(230));
        assert_eq!(mean(&[0.0, 3.0, 0.0, 0.0], 4, 1, 1), [1.5, 1.0, 1.0, 0.0]);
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
        let mask = mask_of(&path, &DepthClock::default());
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
