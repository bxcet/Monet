//! The wallpaper: what to show when, and handing it to Windows.
//!
//! Everything still is a file that Windows draws, so that nothing of Monet runs for it. What moves and the clock are drawn
//! by a process of its own, see `live.rs`.

pub mod clock;
pub mod depth;
pub mod live;
pub mod page;
pub mod scene;

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use monet_material::{Scheme, SchemeSpec};
use monet_platform::{
    Image,
    desktop::{self, Fit, Look, Monitor, Saved},
    image,
};
use monet_ui::Gfx;
use serde::{Deserialize, Serialize};

use crate::config::{DEFAULT_SEED, Source, Wallpaper, hex, write_atomic};

/// What Windows showed before Monet changed it.
const BEFORE: &str = "wallpaper-before.toml";
/// Folder for the pictures that Monet makes.
const FOLDER: &str = "wallpaper";

/// What one display shows now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub id: String,
    /// Left, top, right and bottom in pixels.
    pub area: [i32; 4],
    /// Never a folder, but the picture out of it whose turn it is.
    pub source: Source,
}

impl Stage {
    fn size(&self) -> (u32, u32) {
        let [left, top, right, bottom] = self.area;
        ((right - left).max(1) as u32, (bottom - top).max(1) as u32)
    }
}

/// The moment for which the wallpaper is wanted.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// Seconds since 1970.
    pub unix: i64,
    /// Minutes after midnight on the clock of this computer.
    pub minute: i32,
    /// When the sun rises and sets, in the same minutes.
    pub sun: (i32, i32),
}

/// Reads the time of a slot, in minutes after midnight.
pub fn slot_time(at: &str, sun: (i32, i32)) -> Option<i32> {
    match at.trim() {
        "sunrise" => Some(sun.0),
        "sunset" => Some(sun.1),
        time => {
            let (hour, minute) = time.split_once(':')?;
            let (hour, minute): (i32, i32) = (hour.parse().ok()?, minute.parse().ok()?);
            ((0..24).contains(&hour) && (0..60).contains(&minute)).then_some(hour * 60 + minute)
        }
    }
}

/// The source for a moment, and in how many seconds the next one begins.
fn scheduled<'a>(w: &'a Wallpaper, now: &Moment) -> (&'a Source, u64) {
    let mut slots: Vec<(i32, &Source)> =
        w.schedule.iter().filter_map(|s| Some((slot_time(&s.at, now.sun)?.rem_euclid(1440), &s.source))).collect();
    slots.sort_by_key(|s| s.0);
    let Some(last) = slots.last() else { return (&w.source, u64::MAX) };
    // Before the first one of the day, the last one of yesterday goes on.
    let current = slots.iter().rev().find(|s| s.0 <= now.minute).unwrap_or(last);
    let next = slots.iter().map(|s| (s.0 - now.minute - 1).rem_euclid(1440) + 1).min().unwrap_or(1440);
    (current.1, next as u64 * 60 - now.unix.rem_euclid(60) as u64)
}

/// The number of the picture whose turn it is, and in how many seconds the next one follows.
fn turn(count: usize, minutes: u32, shuffle: bool, skip: u32, unix: i64) -> (usize, u64) {
    let long = i64::from(minutes.max(1)) * 60;
    let tick = (unix.div_euclid(long) + i64::from(skip)).max(0) as u64;
    let left = (long - unix.rem_euclid(long)) as u64;
    let (round, index) = (tick / count as u64, (tick % count as u64) as usize);
    if !shuffle {
        return (index, left);
    }
    // Every picture once in each round, in an order that is the same whenever it is asked for.
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by_cached_key(|i| hash(&(round, i)));
    (order[index], left)
}

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// Windows shows these itself. The others are turned into PNG first.
const NATIVE: [&str; 7] = ["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff"];
const PICTURES: [&str; 10] = ["jpg", "jpeg", "png", "bmp", "gif", "tif", "tiff", "webp", "heic", "avif"];

fn pictures_in(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
    let mut all: Vec<PathBuf> = entries.filter(|p| PICTURES.contains(&&*extension(p))).collect();
    all.sort();
    all
}

/// What the displays show at a moment, and when to look again. Reads folders, so not for the thread of the interface.
pub fn plan(w: &Wallpaper, monitors: &[Monitor], now: &Moment) -> (Vec<Stage>, Duration) {
    let (usual, mut wait) = scheduled(w, now);
    let stages = monitors
        .iter()
        .map(|m| {
            let mut source = w.displays.get(&m.id).unwrap_or(usual).clone();
            if let Source::Folder { path, minutes, shuffle, skip } = &source {
                let all = pictures_in(path);
                // An empty folder is looked at again, because files may still be on their way.
                let (index, left) = if all.is_empty() { (0, 60) } else { turn(all.len(), *minutes, *shuffle, *skip, now.unix) };
                wait = wait.min(left);
                source = Source::Picture { path: all.into_iter().nth(index).unwrap_or_default() };
            }
            Stage { id: m.id.clone(), area: [m.area.left, m.area.top, m.area.right, m.area.bottom], source }
        })
        .collect();
    // The clock may be changed or the computer sleep meanwhile. A look costs nothing when nothing is new.
    (stages, Duration::from_secs(wait.clamp(1, 6 * 3600)))
}

fn color(text: &str) -> u32 {
    hex(text).unwrap_or(DEFAULT_SEED)
}

/// The colour that a generated wallpaper gives to the theme. Pictures have to be looked at instead.
pub fn seed(source: &Source) -> Option<u32> {
    match source {
        Source::Color { color: c } | Source::Gradient { from: c, .. } | Source::Scene { color: c, .. } => Some(color(c)),
        Source::Picture { .. } | Source::Folder { .. } => None,
    }
}

/// The colour for the theme that the wallpaper of Windows gives. What Monet made says it in its name. Finding it in the
/// picture could end in another one. Reads the picture, so not for the thread of the interface.
pub fn current_seed(w: &Wallpaper) -> Option<u32> {
    let Some(path) = image::wallpaper_path() else { return seed(&w.source).filter(|_| w.enabled) };
    let named = path.file_stem().and_then(|n| n.to_str()?.split_once('-')).and_then(|(_, color)| hex(color));
    named.filter(|_| path.starts_with(folder())).or_else(|| image::load_file(&path, 112).map(|i| crate::app::seed_of(&i.bgra)))
}

/// The file that Windows is given for a display.
pub enum Still {
    File(PathBuf),
    /// Pixels to be written to a file with this name.
    Pixels(String, Image),
    /// The background colour alone.
    Plain(u32),
}

/// Draws what is generated. `base` has the appearance of the shell.
pub fn stills(gfx: &Gfx, stages: &[Stage], base: SchemeSpec) -> windows::core::Result<Vec<(String, Still)>> {
    let plain = |s: &Stage| if let Source::Color { color: c } = &s.source { Some(color(c)) } else { None };
    // One colour everywhere needs no picture at all.
    if let Some(c) = stages.first().and_then(plain)
        && stages.iter().all(|s| plain(s) == Some(c))
    {
        return Ok(stages.iter().map(|s| (s.id.clone(), Still::Plain(c))).collect());
    }
    let mut out = vec![];
    for s in stages {
        let still = match &s.source {
            Source::Picture { path } | Source::Folder { path, .. } => Still::File(path.clone()),
            made => {
                let (width, height) = s.size();
                let spec = SchemeSpec { seed: seed(made).unwrap_or(base.seed), ..base };
                let scheme = Scheme::new(spec);
                let bgra = gfx.render(width, height, &scheme, |ui| draw_made(ui, ui.bounds, &scheme, made))?;
                let name = hash(&(format!("{made:?} {spec:?}"), width, height));
                // The colour is in the name, for everybody who takes the theme from the wallpaper.
                Still::Pixels(format!("{name:016x}-{:06x}.png", spec.seed), Image { width, height, bgra })
            }
        };
        out.push((s.id.clone(), still));
    }
    Ok(out)
}

/// Draws a source that is not a file.
pub fn draw_made(ui: &mut monet_ui::Ui, r: monet_ui::Rect, scheme: &Scheme, source: &Source) {
    match source {
        Source::Color { color: c } => scene::gradient(ui, r, color(c), color(c), 0.0),
        Source::Gradient { from, to, turns } => scene::gradient(ui, r, color(from), color(to), *turns),
        Source::Scene { style, number, .. } => scene::draw(ui, r, scheme, *style, *number, 0.0, None),
        Source::Picture { .. } | Source::Folder { .. } => {}
    }
}

fn folder() -> PathBuf {
    monet_recovery::state_dir().join(FOLDER)
}

/// Hands the pictures to Windows. Remembers first what was there before. Returns the file of each display.
pub fn show(stills: Vec<(String, Still)>, fit: Fit) -> Result<Vec<(String, Look)>, String> {
    remember().map_err(|e| format!("the old wallpaper could not be noted: {e}"))?;
    fs::create_dir_all(folder()).map_err(|e| e.to_string())?;
    let (mut made, mut background) = (false, None);
    let mut looks = vec![];
    for (id, still) in stills {
        let look = match still {
            Still::Plain(c) => {
                background = Some(c.swap_bytes() >> 8);
                Look::Plain
            }
            Still::File(path) if NATIVE.contains(&&*extension(&path)) => Look::Picture(path),
            Still::File(path) => Look::Picture(converted(&path, || image::load_file(&path, 7680))?),
            Still::Pixels(name, pixels) => {
                made = true;
                let path = folder().join(name);
                if !path.is_file() {
                    let png = image::encode_png(&pixels).ok_or("the picture could not be made")?;
                    fs::write(&path, png).map_err(|e| e.to_string())?;
                }
                Look::Picture(path)
            }
        };
        if let Look::Picture(path) = &look
            && !path.is_file()
        {
            return Err(format!("{} is not there", path.display()));
        }
        looks.push((id, look));
    }
    // A generated picture has the size of its display and must not be spread over all of them.
    let fit = if made && matches!(fit, Fit::Span | Fit::Tile) { Fit::Fill } else { fit };
    let background = background.or_else(|| desktop::save().ok().map(|s| s.color)).unwrap_or(0);
    desktop::show(&looks, fit, background).map_err(|e| e.message().trim().to_owned())?;
    // The old ones are of no use any more.
    for file in fs::read_dir(folder()).into_iter().flatten().flatten().map(|e| e.path()) {
        if !looks.iter().any(|(_, l)| *l == Look::Picture(file.clone())) && extension(&file) == "png" {
            let _ = fs::remove_file(file);
        }
    }
    Ok(looks)
}

/// A picture that Windows cannot show itself, as a file that it can.
fn converted(path: &Path, load: impl FnOnce() -> Option<Image>) -> Result<PathBuf, String> {
    let changed = fs::metadata(path).and_then(|m| m.modified()).ok();
    let to = folder().join(format!("{:016x}.png", hash(&(path, changed))));
    if !to.is_file() {
        let png = load().and_then(|i| image::encode_png(&i)).ok_or_else(|| format!("{} cannot be read", path.display()))?;
        fs::write(&to, png).map_err(|e| e.to_string())?;
    }
    Ok(to)
}

/// Notes the wallpaper of the user, once.
fn remember() -> Result<(), String> {
    if monet_recovery::state_dir().join(BEFORE).exists() {
        return Ok(());
    }
    let saved = desktop::save().map_err(|e| e.message())?;
    write_atomic(BEFORE, &toml::to_string(&saved).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

/// Brings the wallpaper back that was there before. Returns whether there was something to bring back.
pub fn give_back() -> bool {
    let file = monet_recovery::state_dir().join(BEFORE);
    let saved = fs::read_to_string(&file).ok().and_then(|t| toml::from_str::<Saved>(&t).ok());
    let Some(saved) = saved else { return false };
    if let Err(error) = desktop::restore(&saved) {
        monet_recovery::log(&format!("the old wallpaper could not be brought back: {error}"));
        return false;
    }
    forget();
    true
}

/// The user chose another wallpaper elsewhere, which now is the one to keep.
pub fn forget() {
    let _ = fs::remove_file(monet_recovery::state_dir().join(BEFORE));
    let _ = fs::remove_dir_all(folder());
}

/// Whether the wallpaper of the user waits to be brought back.
pub fn has_before() -> bool {
    monet_recovery::state_dir().join(BEFORE).exists()
}

/// What the shell knows about the wallpaper.
#[derive(Default)]
pub struct Wallpapers {
    /// The main one first.
    pub monitors: Vec<Monitor>,
    /// When to look whether another picture has its turn.
    pub next: Option<Instant>,
    /// Work is on its way. What changes meanwhile is looked at afterwards.
    pub busy: bool,
    pub again: bool,
    /// What Windows shows, and what it was made from.
    pub shown: Option<Shown>,
    pub error: Option<String>,
    /// Sunrise and sunset today, in minutes after midnight.
    pub sun: (i32, i32),
    /// Which source the settings page changes.
    pub edit: page::Edit,
    /// What the settings page shows, and what it asked for last.
    pub preview: Option<live::Layers>,
    pub asked: Option<page::Key>,
}

impl Wallpapers {
    /// The file that the main display shows.
    fn first_still(&self) -> Option<PathBuf> {
        match self.shown.as_ref()?.looks.first()? {
            (_, Look::Picture(path)) => Some(path.clone()),
            (_, Look::Plain) => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub stages: Vec<Stage>,
    pub fit: Fit,
    pub base: SchemeSpec,
    pub looks: Vec<(String, Look)>,
}

impl Shown {
    /// Whether these stages would look the same. Pictures do not depend on the theme.
    pub fn is(&self, stages: &[Stage], fit: Fit, base: SchemeSpec) -> bool {
        let made = stages.iter().any(|s| matches!(s.source, Source::Scene { .. }));
        self.stages == stages && self.fit == fit && (!made || self.base == base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, Mode, Style};
    use monet_material::Scheme;
    use monet_ui::rect;

    const NOON: Moment = Moment { unix: 1_798_329_600, minute: 720, sun: (500, 990) };

    #[test]
    fn slots_follow_the_clock_and_the_sun() {
        let source = |n| Source::Scene { style: Style::Waves, color: String::new(), number: n };
        let slot = |at: &str, n| crate::config::Slot { at: at.into(), source: source(n) };
        let w =
            Wallpaper { schedule: vec![slot("sunset", 3), slot("sunrise", 1), slot("11:30", 2), slot("25:00", 9)], ..Default::default() };
        let at = |minute| {
            let (found, wait) = scheduled(&w, &Moment { minute, ..NOON });
            (if let Source::Scene { number, .. } = found { *number } else { 0 }, wait / 60)
        };
        assert_eq!((at(720), at(690), at(689), at(500)), ((2, 270), (2, 300), (1, 1), (1, 190)));
        assert_eq!((at(0), at(990), at(1439)), ((3, 500), (3, 950), (3, 501)), "the last one goes on over midnight");
        let one = Wallpaper { schedule: vec![slot("08:00", 5)], ..Default::default() };
        assert_eq!(scheduled(&one, &NOON).1, 1200 * 60);
        assert_eq!(scheduled(&Wallpaper::default(), &NOON), (&Source::default(), u64::MAX));
        assert_eq!((slot_time("7:05", (0, 0)), slot_time("24:00", (0, 0)), slot_time("x", (0, 0))), (Some(425), None, None));
    }

    #[test]
    fn pictures_take_turns() {
        let at = |tick: i64, shuffle| turn(5, 10, shuffle, 0, tick * 600 + 60).0;
        assert_eq!((0..6).map(|t| at(t, false)).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 0]);
        for round in 0..3 {
            let mut seen: Vec<_> = (0..5).map(|t| at(round * 5 + t, true)).collect();
            seen.sort_unstable();
            assert_eq!(seen, [0, 1, 2, 3, 4], "each once in a round");
        }
        assert_ne!((0..5).map(|t| at(t, true)).collect::<Vec<_>>(), (5..10).map(|t| at(t, true)).collect::<Vec<_>>());
        assert_eq!((turn(5, 10, false, 1, 60), turn(1, 1, true, 7, 59)), ((1, 540), (0, 1)));
    }

    #[test]
    fn a_plan_for_two_displays() {
        let base = std::env::temp_dir().join(format!("monet wallpapers {}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        ["b.JPG", "a.png", "notes.txt"].iter().for_each(|f| fs::write(base.join(f), "").unwrap());
        let area = |left| windows::Win32::Foundation::RECT { left, top: 0, right: left + 100, bottom: 50 };
        let monitors = [Monitor { id: "one".into(), area: area(0) }, Monitor { id: "two".into(), area: area(-100) }];
        let mut w = Wallpaper { source: Source::Folder { path: base.clone(), minutes: 60, shuffle: false, skip: 0 }, ..Default::default() };
        w.displays.insert("two".into(), Source::Color { color: "#102030".into() });
        let (stages, wait) = plan(&w, &monitors, &NOON);
        let even = NOON.unix / 3600 % 2 == 0;
        assert_eq!(stages[0].source, Source::Picture { path: base.join(if even { "a.png" } else { "b.JPG" }) });
        assert_eq!((stages[0].size(), stages[1].area, wait), ((100, 50), [-100, 0, 0, 50], Duration::from_secs(3600)));
        assert_eq!((seed(&stages[0].source), seed(&stages[1].source)), (None, Some(0x102030)));
        // The file for the other process keeps everything.
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct File {
            stages: Vec<Stage>,
        }
        let file = File { stages };
        assert_eq!(toml::from_str::<File>(&toml::to_string(&file).unwrap()).unwrap(), file);
        fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn the_colour_is_in_the_name() {
        let gfx = Gfx::new(true).unwrap();
        let source = Source::Scene { style: Style::Aurora, color: "#0b84a5".into(), number: 1 };
        let stage = Stage { id: String::new(), area: [0, 0, 32, 18], source };
        let base = SchemeSpec { seed: 0, ..crate::app::spec(&Config::default(), None) };
        let made = stills(&gfx, &[stage], base).unwrap();
        let Still::Pixels(name, picture) = &made[0].1 else { panic!() };
        assert!(name.ends_with("-0b84a5.png") && (picture.width, picture.height) == (32, 18), "{name}");
    }

    /// Draws every style in both themes into one picture: `MONET_SHEET=<file.bmp> cargo test -p monet-shell sheet -- --ignored`.
    #[test]
    #[ignore = "writes a picture to look at"]
    fn sheet_of_all_styles() {
        let gfx = Gfx::new(false).unwrap();
        let mut config = Config::default();
        config.appearance.mode = Mode::Dark;
        let dark = Scheme::new(crate::app::spec(&config, Some(0x4c6fd8)));
        config.appearance.mode = Mode::Light;
        let light = Scheme::new(crate::app::spec(&config, Some(0xc2407e)));
        let (w, h) = (384.0, 216.0);
        let pixels = gfx.render(5 * 384, 4 * 216, &dark, |ui| {
            for (i, (style, _)) in Style::ALL.into_iter().enumerate() {
                for j in 0..4u32 {
                    let r = rect(i as f32 * w, j as f32 * h, w, h);
                    ui.with_clip(r, |ui| scene::draw(ui, r, if j < 2 { &dark } else { &light }, style, j + 1, 0.0, None));
                }
            }
        });
        let pixels = pixels.unwrap();
        let mut file = Vec::from(*b"BM");
        [54 + pixels.len() as u32, 0, 54, 40, 5 * 384].iter().for_each(|v: &u32| file.extend(v.to_le_bytes()));
        file.extend((-(4 * 216i32)).to_le_bytes());
        file.extend([1, 0, 32, 0]);
        file.extend([0u8; 24]);
        file.extend(pixels);
        std::fs::write(std::env::var("MONET_SHEET").unwrap(), file).unwrap();
    }
}
