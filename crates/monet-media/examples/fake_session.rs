//! `fake_session [seconds]`: a silent media session with a title and artwork, for working on the
//! player without a music app.

use std::time::Duration;

use windows::{
    Media::{
        Core::MediaSource,
        MediaPlaybackType,
        Playback::{MediaPlaybackItem, MediaPlayer},
    },
    Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
    Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
    core::{Result, h},
};

fn stream(bytes: &[u8]) -> Result<InMemoryRandomAccessStream> {
    let s = InMemoryRandomAccessStream::new()?;
    let w = DataWriter::CreateDataWriter(&s)?;
    w.WriteBytes(bytes)?;
    w.StoreAsync()?.join()?;
    w.DetachStream()?;
    s.Seek(0)?;
    Ok(s)
}

fn silence(seconds: u32) -> Vec<u8> {
    let data = 16_000 * seconds;
    let mut v = b"RIFF".to_vec();
    v.extend((36 + data).to_le_bytes());
    v.extend(b"WAVEfmt ");
    for n in [16u32, 0x0001_0001, 8000, 16_000, 0x0010_0002] {
        v.extend(n.to_le_bytes());
    }
    v.extend(b"data");
    v.extend(data.to_le_bytes());
    v.resize(v.len() + data as usize, 0);
    v
}

/// A sunset over water.
fn cover() -> Vec<u8> {
    let size = 512u32;
    let mut v = b"BM".to_vec();
    for n in [54 + size * size * 3, 0, 54, 40, size, size, 0x0018_0001, 0, size * size * 3, 0, 0, 0, 0] {
        v.extend(n.to_le_bytes());
    }
    for y in 0..size {
        for x in 0..size {
            let (t, dx, dy) = (y as f32 / size as f32, x as f32 - 256.0, y as f32 - 290.0);
            let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
            let mut c = [mix(120.0, 90.0, t), mix(70.0, 40.0, t), mix(250.0, 60.0, t)];
            if dx.hypot(dy) < 110.0 {
                c = [120.0, 200.0, 255.0];
            }
            if t < 0.4 {
                let wave = ((x as f32 / 23.0).sin() + (y as f32 / 5.0).sin()) * 14.0;
                c = [130.0 + wave, 60.0 + wave, 90.0 + wave];
            }
            v.extend(c.map(|c| c.clamp(0.0, 255.0) as u8));
        }
    }
    v
}

fn main() -> Result<()> {
    // SAFETY: once, before any other call.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let seconds = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(60);
    let source = MediaSource::CreateFromStream(&stream(&silence(214))?, h!("audio/wav"))?;
    let item = MediaPlaybackItem::Create(&source)?;
    let props = item.GetDisplayProperties()?;
    props.SetType(MediaPlaybackType::Music)?;
    props.MusicProperties()?.SetTitle(h!("Evening on the Seine"))?;
    props.MusicProperties()?.SetArtist(h!("Claude & the Lilies"))?;
    props.MusicProperties()?.SetAlbumTitle(h!("Impressions"))?;
    props.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&stream(&cover())?)?)?;
    item.ApplyDisplayProperties(&props)?;
    let player = MediaPlayer::new()?;
    player.SetVolume(0.0)?;
    player.SetSource(&item)?;
    player.Play()?;
    std::thread::sleep(Duration::from_secs(seconds));
    Ok(())
}
