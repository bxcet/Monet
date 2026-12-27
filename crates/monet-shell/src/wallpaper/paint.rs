//! Painting what stands in front of the clock. The mask is kept for each picture in the folder `masks`.

use std::{
    fs,
    path::{Path, PathBuf},
};

use monet_material::{shape, text};
use monet_platform::{Image, image};
use monet_ui::{Align, Bitmap, Emphasis, Icon, Info, Point, Rect, Role, Sense, Ui, id, point, rect};

use super::{depth, depth::Mask, write_picture};
use crate::{
    cx::{Action, Cx},
    settings::{group, slider_row},
};

/// Strokes that can be taken back.
const UNDO: usize = 12;

/// Where the painted mask of a picture is, whether there is one or not. A picture that was changed has none.
pub fn file_of(picture: &Path) -> PathBuf {
    let length = fs::metadata(picture).map_or(0, |m| m.len());
    let name = format!("{} {length}", picture.to_string_lossy().to_lowercase());
    // FNV-1a, because the hash of Rust may change with a new version, and then all masks would be lost.
    let hash = name.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    monet_recovery::state_dir().join("masks").join(format!("{hash:016x}.png"))
}

/// What the editor needs from files.
pub struct Start {
    picture: PathBuf,
    pixels: Image,
    mask: Mask,
    /// What Monet found, and not what somebody painted.
    found: bool,
}

/// Reads a picture and its mask. `anew` leaves out what was painted before.
pub fn start(picture: PathBuf, own: &Path, tolerance: f32, anew: bool) -> Option<Start> {
    let pixels = image::load_file(&picture, depth::LOOK)?;
    let found = anew || own.as_os_str().is_empty() && !file_of(&picture).is_file();
    let mask = if found { depth::find(&pixels, tolerance) } else { depth::mask_of(&picture, own, tolerance) };
    // Every place of the picture gets its own value, whatever size the mask of the user has.
    let (width, height) = (pixels.width, pixels.height);
    let mask = match mask {
        Some(m) if (m.width, m.height) != (width, height) => m.scaled(width, height),
        Some(m) => m,
        None => Mask { width, height, cover: vec![0; (width * height) as usize] },
    };
    Some(Start { picture, pixels, mask, found })
}

/// A mask that is being painted.
pub struct Painting {
    start: Start,
    bitmap: Option<Bitmap>,
    /// The front in the colour of the theme. None when it has to be made again.
    tint: Option<Bitmap>,
    before: Vec<Vec<u8>>,
    /// Paints the front, or takes away from it.
    adds: bool,
    /// Width of the brush, as a part of the width of the picture.
    brush: f32,
    last: Option<Point>,
}

impl Painting {
    pub fn new(start: Start) -> Self {
        Self { start, bitmap: None, tint: None, before: vec![], adds: true, brush: 0.05, last: None }
    }

    /// Paints from one place to another. Both are parts of the picture.
    fn stroke(&mut self, from: Point, to: Point) {
        let (w, h) = (self.start.mask.width as f32, self.start.mask.height as f32);
        let radius = (self.brush * w / 2.0).max(1.0);
        let (from, to) = (point(from.x * w, from.y * h), point(to.x * w, to.y * h));
        let steps = ((to.x - from.x).hypot(to.y - from.y) / (radius * 0.3)).ceil().max(1.0);
        for i in 0..=steps as u32 {
            let t = i as f32 / steps;
            self.start.mask.dab(point(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t), radius, self.adds);
        }
        (self.start.found, self.tint) = (false, None);
    }

    /// Keeps it, or forgets it when it is only what Monet finds by itself.
    fn save(&self) -> Result<(), String> {
        let file = file_of(&self.start.picture);
        if self.start.found {
            return match fs::remove_file(&file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        fs::create_dir_all(file.parent().unwrap_or(&file)).map_err(|e| e.to_string())?;
        let mask = &self.start.mask;
        let bgra = mask.cover.iter().flat_map(|c| [*c, *c, *c, 255]).collect();
        write_picture(&file, &Image { width: mask.width, height: mask.height, bgra })
    }
}

/// The editor, instead of the wallpaper page. Returns the height that it needs.
pub fn draw(ui: &mut Ui, cx: &mut Cx, area: Rect) -> f32 {
    let mut c = area;
    let Some(paint) = &mut cx.wallpapers.paint else { return 0.0 };
    let about = "Paint over everything that is to stand in front of the clock.";
    ui.text(c.cut_top(32.0), about, text::BODY_LARGE, ui.s.on_surface_variant, Align::Start);

    let pixels = &paint.start.pixels;
    let shape_of = pixels.width as f32 / pixels.height.max(1) as f32;
    let high = (c.w / shape_of).min(460.0);
    let r = c.cut_top(high).centered(high * shape_of, high);
    if paint.bitmap.is_none() {
        paint.bitmap = ui.gfx.bitmap(pixels.width, pixels.height, &pixels.bgra);
    }
    let resp =
        ui.interact(id("paint"), r, Sense::DRAG, Info { role: Role::Canvas, label: "Picture to paint on", toggled: None, value: None });
    if let Some(at) = resp.drag {
        let at = point((at.x - r.x) / r.w, (at.y - r.y) / r.h);
        if paint.last.is_none() {
            paint.before.push(paint.start.mask.cover.clone());
            if paint.before.len() > UNDO {
                paint.before.remove(0);
            }
        }
        if paint.last != Some(at) {
            paint.stroke(paint.last.unwrap_or(at), at);
        }
        paint.last = Some(at);
    } else {
        paint.last = None;
    }
    let mask = &paint.start.mask;
    if paint.tint.is_none() {
        let color = ui.s.primary;
        // Premultiplied, and half transparent so that the picture can be seen.
        let part = [color.b, color.g, color.r, 1.0].map(|v| v * 0.6);
        let bgra: Vec<u8> = mask.cover.iter().flat_map(|c| part.map(|v| (v * f32::from(*c)) as u8)).collect();
        paint.tint = ui.gfx.bitmap(mask.width, mask.height, &bgra);
    }
    ui.with_shape(r, shape::M, |ui| {
        for bitmap in [&paint.bitmap, &paint.tint].into_iter().flatten() {
            ui.image(bitmap, r, 0.0, 1.0);
        }
        if let Some(at) = ui.pointer().filter(|p| resp.hovered || resp.drag.is_some() || r.contains(*p)) {
            let size = (paint.brush * r.w).max(2.0);
            let ring = rect(at.x - size / 2.0, at.y - size / 2.0, size, size);
            // Dark and light, to be seen on every picture.
            ui.stroke(ring.inset(-1.0), shape::FULL, 1.0, ui.s.scrim);
            ui.stroke(ring, shape::FULL, 1.5, ui.s.primary_fixed);
        }
    });

    c.cut_top(12.0);
    if let Some(i) = ui.choice(id("paint-way"), c.cut_top(48.0), &["Add to the front", "Take away"], usize::from(!paint.adds)) {
        paint.adds = i == 0;
    }
    c.cut_top(8.0);
    let mut rows = group(&mut c, 1, 84.0);
    let mut size = paint.brush * 100.0;
    if slider_row(ui, &mut rows, Icon::FORMAT_PAINT, "Brush", &mut size, (0.5, 25.0), 0.5, |v| format!("{v:.1} %")) {
        paint.brush = size / 100.0;
    }
    c.cut_top(12.0);
    let mut line = c.cut_top(40.0);
    let mut button = |ui: &mut Ui, label: &str, icon: Icon, emphasis: Emphasis| {
        let width = ui.button_width(label, true);
        let at = line.cut_left(width);
        line.cut_left(8.0);
        ui.button(id(("paint", label)), at, label, Some(icon), emphasis).clicked
    };
    let mut done = false;
    if button(ui, "Done", Icon::CHECK, Emphasis::Filled) {
        match paint.save() {
            Ok(()) => (done, cx.wallpapers.error) = (true, None),
            Err(error) => cx.wallpapers.error = Some(format!("the mask could not be kept: {error}")),
        }
    }
    let cancelled = button(ui, "Cancel", Icon::CLOSE, Emphasis::Outlined);
    if !paint.start.found && button(ui, "Look for the sky again", Icon::AUTO_AWESOME, Emphasis::Tonal) {
        cx.actions.push(Action::PaintMask(paint.start.picture.clone(), true));
    }
    if !paint.before.is_empty()
        && button(ui, "Undo", Icon::UNDO, Emphasis::Tonal)
        && let Some(cover) = paint.before.pop()
    {
        (paint.start.mask.cover, paint.tint) = (cover, None);
        ui.redraw();
    }
    if let Some(error) = &cx.wallpapers.error {
        c.cut_top(8.0);
        ui.text(c.cut_top(24.0), error, text::BODY_MEDIUM, ui.s.error, Align::Start);
    }
    if done {
        // The painted one counts from now on, and everything that shows the old one has to read it.
        cx.config.wallpaper.clock.mask = PathBuf::new();
        cx.actions.push(Action::MaskPainted);
    }
    if done || cancelled {
        cx.wallpapers.paint = None;
        ui.redraw();
    }
    c.y - area.y + 24.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn painting_adds_and_takes_away() {
        let pixels = Image { width: 100, height: 50, bgra: vec![0; 100 * 50 * 4] };
        let mask = Mask { width: 100, height: 50, cover: vec![0; 5000] };
        let mut p = Painting::new(Start { picture: "x".into(), pixels, mask, found: true });
        p.brush = 0.1;
        p.stroke(point(0.2, 0.5), point(0.8, 0.5));
        let at = |p: &Painting, x: usize, y: usize| p.start.mask.cover[y * 100 + x];
        assert_eq!((at(&p, 20, 25), at(&p, 50, 25), at(&p, 80, 25), at(&p, 50, 10), at(&p, 95, 25)), (255, 255, 255, 0, 0));
        assert!(!p.start.found);
        p.adds = false;
        p.stroke(point(0.5, 0.5), point(0.5, 0.5));
        assert_eq!((at(&p, 50, 25), at(&p, 30, 25)), (0, 255));
        // Beyond the edge is no error.
        p.stroke(point(-0.5, -0.5), point(1.5, 1.5));
    }

    #[test]
    fn every_picture_has_its_own_mask() {
        assert_eq!(file_of(Path::new(r"C:\No Such\A.jpg")), file_of(Path::new(r"c:\no such\a.JPG")));
        assert_ne!(file_of(Path::new(r"C:\No Such\A.jpg")), file_of(Path::new(r"C:\No Such\B.jpg")));
        assert!(!super::super::note::is_made(Path::new("masks")));
    }
}
