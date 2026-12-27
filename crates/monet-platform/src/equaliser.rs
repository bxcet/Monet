//! The equaliser, through Equalizer APO: a free program whose driver changes the sound of all programs. Windows offers no such
//! thing to a program without administrator rights, so without it there is none.
//!
//! Monet writes a file of its own into the folder of settings that Equalizer APO watches, and one block into its `config.txt`
//! that refers to it. Everything else in there stays as it is, byte for byte.

use std::{f32::consts::PI, fmt::Write, fs, io, path::PathBuf};

use windows::{
    Win32::System::Registry::{HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY},
    core::w,
};

use crate::uninstall::Key;

const FILE: &str = "Monet.txt";
/// What was selected before it must not hold for the bands, because they name their devices themselves.
const BLOCK: &[u8] = b"\r\n# Monet\r\nDevice: all\r\nInclude: Monet.txt\r\n";
/// Bands go this far up and down, in dB.
pub const MOST: f32 = 12.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub hertz: f32,
    /// In dB.
    pub gain: f32,
    /// How narrow it is.
    pub q: f32,
}

/// For one output device.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    /// As Core Audio names it: `{0.0.0.00000000}.{…}`.
    pub device: String,
    /// In dB.
    pub before: f32,
    pub bands: Vec<Band>,
}

/// The folder with its settings, when it is installed. Its uninstaller leaves the registry behind, so the files count.
pub fn folder() -> Option<PathBuf> {
    // For tests, which must not change the sound of the user.
    if let Some(folder) = std::env::var_os("MONET_EQUALISER") {
        return Some(folder.into()).filter(|f: &PathBuf| f.is_dir());
    }
    let key = Key::open(HKEY_LOCAL_MACHINE, r"SOFTWARE\EqualizerAPO", KEY_WOW64_64KEY)?;
    let program = PathBuf::from(key.text("", w!("InstallPath"))).join("EqualizerAPO.dll");
    let folder = PathBuf::from(key.text("", w!("ConfigPath")));
    (program.is_file() && folder.is_dir()).then_some(folder)
}

/// How much a curve changes a frequency, in dB. The usual formula for peaks (Audio EQ Cookbook) at 48 kHz.
pub fn response(bands: &[Band], hertz: f32) -> f32 {
    const RATE: f32 = 48_000.0;
    let w = 2.0 * PI * hertz / RATE;
    let one = |b: &Band| {
        let a = 10f32.powf(b.gain / 40.0);
        let center = 2.0 * PI * b.hertz / RATE;
        let alpha = center.sin() / (2.0 * b.q);
        let middle = -2.0 * center.cos();
        // The size of `x + y z⁻¹ + z z⁻²` on the unit circle.
        let size = |x: f32, y: f32, z: f32| {
            let real = x + y * w.cos() + z * (2.0 * w).cos();
            let imaginary = y * w.sin() + z * (2.0 * w).sin();
            real.hypot(imaginary)
        };
        20.0 * (size(1.0 + alpha * a, middle, 1.0 - alpha * a) / size(1.0 + alpha / a, middle, 1.0 - alpha / a)).log10()
    };
    bands.iter().map(one).sum()
}

/// `count` frequencies from 20 Hz to 20 kHz, as far apart as they sound.
pub fn frequencies(count: usize) -> impl Iterator<Item = f32> {
    (0..count).map(move |i| 20.0 * 1000f32.powf(i as f32 / (count - 1) as f32))
}

/// How much quieter everything has to be so that nothing gets louder than it was, in dB.
pub fn room(bands: &[Band]) -> f32 {
    let most = frequencies(200).chain(bands.iter().map(|b| b.hertz)).map(|f| response(bands, f)).fold(0.0, f32::max);
    // Rounded up to the tenths that are written.
    -(most * 10.0 - 0.01).ceil().max(0.0) / 10.0
}

fn text(curves: &[Curve]) -> String {
    let mut out = String::from("# Written by Monet, which replaces it with every change.\r\n");
    for c in curves {
        // Only the part that Equalizer APO compares, and nothing that could begin another line.
        let Some(id) =
            c.device.rsplit('.').next().filter(|id| id.starts_with('{') && id.chars().all(|c| c.is_ascii_hexdigit() || "{}-".contains(c)))
        else {
            continue;
        };
        let _ = write!(out, "Device: {id}\r\nPreamp: {:.1} dB\r\n", c.before);
        for b in c.bands.iter().filter(|b| b.gain != 0.0) {
            let _ = write!(out, "Filter: ON PK Fc {:.0} Hz Gain {:.1} dB Q {:.2}\r\n", b.hertz, b.gain, b.q);
        }
    }
    out + "Device: all\r\n"
}

/// The settings with the block of Monet, or without it.
fn with_block(old: &[u8], on: bool) -> Vec<u8> {
    let mut new = old.to_vec();
    while let Some(at) = new.windows(BLOCK.len()).position(|w| w == BLOCK) {
        new.drain(at..at + BLOCK.len());
    }
    if on {
        new.extend_from_slice(BLOCK);
    }
    new
}

/// Uses these curves, or none.
pub fn write(curves: Option<&[Curve]>) -> io::Result<()> {
    let Some(folder) = folder() else {
        return if curves.is_some() { Err(io::Error::new(io::ErrorKind::NotFound, "Equalizer APO is not installed")) } else { Ok(()) };
    };
    if let Some(curves) = curves {
        fs::write(folder.join(FILE), text(curves))?;
    }
    let main = folder.join("config.txt");
    let old = match fs::read(&main) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => vec![],
        old => old?,
    };
    let new = with_block(&old, curves.is_some());
    if new != old {
        // Beside it first: a full disk must not cost the settings that somebody made there.
        let beside = folder.join("Monet.tmp");
        fs::write(&beside, new)?;
        fs::rename(&beside, &main)?;
    }
    if curves.is_none() {
        let _ = fs::remove_file(folder.join(FILE));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASS: Band = Band { hertz: 60.0, gain: 6.0, q: 1.0 };

    #[test]
    fn curves() {
        assert!((response(&[BASS], 60.0) - 6.0).abs() < 0.05);
        assert!(response(&[BASS], 5000.0).abs() < 0.05);
        assert!((-6.1..=-6.0).contains(&room(&[BASS])));
        assert_eq!(room(&[Band { gain: -6.0, ..BASS }]), 0.0);
        let all: Vec<f32> = frequencies(3).collect();
        assert!((all[0] - 20.0).abs() < 0.1 && (all[2] - 20_000.0).abs() < 1.0);
    }

    #[test]
    fn the_files_of_equalizer_apo() {
        let folder = std::env::temp_dir().join(format!("monet-equaliser-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        // SAFETY: no other test of this crate reads or writes variables of the environment at the same time as this one.
        unsafe { std::env::set_var("MONET_EQUALISER", &folder) };
        let own = b"Preamp: -6 dB\nInclude: example.txt # \xe4\n";
        fs::write(folder.join("config.txt"), own).unwrap();
        let curve = |device: &str| Curve { device: device.into(), before: -6.1, bands: vec![BASS, Band { gain: 0.0, ..BASS }] };
        let curves = [curve("{0.0.0.00000000}.{0ef42f25-76df-475c-a9c7-99f9a7cc7d37}"), curve("x\r\nInclude: evil")];
        for _ in 0..2 {
            write(Some(&curves)).unwrap();
        }
        let main = fs::read(folder.join("config.txt")).unwrap();
        assert_eq!(main, [&own[..], BLOCK].concat());
        let lines = fs::read_to_string(folder.join(FILE)).unwrap();
        let wanted = "Device: {0ef42f25-76df-475c-a9c7-99f9a7cc7d37}\r\nPreamp: -6.1 dB\r\nFilter: ON PK Fc 60 Hz Gain 6.0 dB Q 1.00\r\nDevice: all\r\n";
        assert!(lines.ends_with(wanted) && !lines.contains("evil"), "{lines}");
        write(None).unwrap();
        assert_eq!(fs::read(folder.join("config.txt")).unwrap(), own);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        fs::remove_dir_all(folder).unwrap();
    }
}
