//! `media_dump [seconds] [--test]`: prints the state on every wake.
//!
//! `--test` publishes a silent media session (volume 0), drives it through the service, nudges the
//! master volume by 0.01 and restores it exactly. It never unmutes and never changes the default
//! device.

use std::sync::Arc;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use monet_media::Wake;
use monet_media::audio::{AudioService, AudioState};
use monet_media::now_playing::{Command, NowPlayingService, Repeat};
use windows::Media::Core::MediaSource;
use windows::Media::MediaPlaybackType;
use windows::Media::Playback::{MediaPlaybackItem, MediaPlayer};
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx};
use windows::core::{HSTRING, Result};

fn stream(bytes: &[u8]) -> Result<InMemoryRandomAccessStream> {
    let s = InMemoryRandomAccessStream::new()?;
    let w = DataWriter::CreateDataWriter(&s)?;
    w.WriteBytes(bytes)?;
    w.StoreAsync()?.join()?;
    w.DetachStream()?;
    s.Seek(0)?;
    Ok(s)
}

/// 30 s of 8 kHz mono silence.
fn silent_wav() -> Vec<u8> {
    let data = 8000 * 2 * 30u32;
    let mut v = b"RIFF".to_vec();
    v.extend((36 + data).to_le_bytes());
    v.extend(b"WAVEfmt ");
    for n in [16u32, 0x0001_0001, 8000, 16000, 0x0010_0002] {
        v.extend(n.to_le_bytes());
    }
    v.extend(b"data");
    v.extend(data.to_le_bytes());
    v.resize(v.len() + data as usize, 0);
    v
}

/// A solid-colour 640x320 BMP.
fn bmp(bgr: [u8; 3]) -> Vec<u8> {
    let (w, h) = (640u32, 320u32);
    let size = w * h * 3;
    let mut v = b"BM".to_vec();
    for n in [54 + size, 0, 54, 40, w, h, 0x0018_0001, 0, size, 0, 0, 0, 0] {
        v.extend(n.to_le_bytes());
    }
    for _ in 0..w * h {
        v.extend(bgr);
    }
    v
}

fn item(title: &str, colour: [u8; 3]) -> Result<MediaPlaybackItem> {
    let source = MediaSource::CreateFromStream(&stream(&silent_wav())?, &HSTRING::from("audio/wav"))?;
    let item = MediaPlaybackItem::Create(&source)?;
    let p = item.GetDisplayProperties()?;
    p.SetType(MediaPlaybackType::Music)?;
    let music = p.MusicProperties()?;
    music.SetTitle(&title.into())?;
    music.SetArtist(&"Monet test".into())?;
    p.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&stream(&bmp(colour))?)?)?;
    item.ApplyDisplayProperties(&p)?;
    Ok(item)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let seconds = args.iter().find_map(|a| a.parse().ok()).unwrap_or(10);
    let test = args.iter().any(|a| a == "--test");
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };

    let began = Instant::now();
    let (tx, rx) = channel();
    let wake = |source: &'static str| -> Wake {
        let tx = tx.clone();
        Arc::new(move || {
            let _ = tx.send((source, Instant::now()));
        })
    };
    let audio = AudioService::start(wake("audio"));
    let media = NowPlayingService::start(wake("media"));

    // Prints every wake for `for_`, with the latency since `mark`.
    let pump = |label: &str, for_: Duration| {
        let mark = Instant::now();
        println!("\n== {:6.2}s {label}", began.elapsed().as_secs_f64());
        let mut wakes = 0;
        while let Ok((source, at)) = rx.recv_timeout(for_.saturating_sub(mark.elapsed())) {
            wakes += 1;
            print!("  +{:.1} ms {source}: ", at.saturating_duration_since(mark).as_secs_f64() * 1e3);
            if source == "audio" {
                print_audio(&audio.state());
            } else {
                print_media(&media);
            }
        }
        println!("  ({wakes} wakes)");
    };
    pump("start", Duration::from_secs(if test { 2 } else { seconds }));
    if !test {
        return Ok(());
    }

    let player = MediaPlayer::new()?;
    player.SetVolume(0.0)?;
    player.SetIsLoopingEnabled(true)?;
    player.SetSource(&item("Silence One", [200, 60, 30])?)?;
    player.Play()?;
    pump("test session starts playing", Duration::from_secs(3));
    pump("steady playback: expect no wakes", Duration::from_secs(3));

    for (label, command) in [
        ("toggle (pause)", Command::TogglePlay),
        ("toggle (resume)", Command::TogglePlay),
        ("seek 10 s", Command::Seek(Duration::from_secs(10))),
        ("shuffle on", Command::SetShuffle(true)),
        ("repeat all", Command::SetRepeat(Repeat::All)),
    ] {
        media.command(command);
        pump(label, Duration::from_millis(1500));
    }
    println!(
        "  player position {:?}, service {:?}",
        Duration::from_nanos(player.PlaybackSession()?.Position()?.Duration as u64 * 100),
        media.current().map(|n| n.position_now())
    );
    player.SetSource(&item("Silence Two", [30, 160, 60])?)?;
    player.Play()?;
    pump("next track", Duration::from_secs(3));

    // Our own audio session: safe to change freely.
    let me = std::process::id();
    if let Some(app) = audio.state().apps.iter().find(|a| a.pid == me).cloned() {
        audio.set_app_volume(&app.id, app.volume - 0.5);
        pump("own app volume -0.5", Duration::from_millis(700));
        audio.set_app_muted(&app.id, true);
        pump("own app mute", Duration::from_millis(700));
        audio.set_app_muted(&app.id, app.muted);
        audio.set_app_volume(&app.id, app.volume);
        pump("own app restored", Duration::from_millis(700));
    } else {
        println!("own audio session not listed");
    }

    let endpoint: IAudioEndpointVolume = unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        e.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)?
    };
    let (db, level, muted) =
        unsafe { (endpoint.GetMasterVolumeLevel()?, endpoint.GetMasterVolumeLevelScalar()?, endpoint.GetMute()?.as_bool()) };
    // Downwards, so that nothing gets louder.
    let nudged = if level >= 0.01 { level - 0.01 } else { level + 0.01 };
    // A slider drag: many calls, one final value.
    for i in 1..=100 {
        audio.set_volume(level + (nudged - level) * i as f32 / 100.0);
    }
    pump("master volume nudge (100 calls)", Duration::from_millis(700));
    let seen = audio.state().volume;
    unsafe { endpoint.SetMasterVolumeLevel(db, std::ptr::null())? };
    pump("master volume restored", Duration::from_millis(700));
    let after = unsafe { (endpoint.GetMasterVolumeLevel()?, endpoint.GetMute()?.as_bool()) };
    println!("master: before {level} muted {muted}; asked {nudged}, saw {seen}; restored exactly: {}", after == (db, muted));

    player.Close()?;
    drop(player);
    pump("test session closed", Duration::from_secs(2));
    let stop = Instant::now();
    drop(media);
    drop(audio);
    println!("services dropped in {:?}", stop.elapsed());
    Ok(())
}

fn print_audio(s: &AudioState) {
    println!(
        "volume {:.4} muted {} device {:?} outputs {:?}",
        s.volume,
        s.muted,
        s.device.as_ref().map(|d| &d.name),
        s.outputs.iter().map(|d| (&d.name, d.is_default)).collect::<Vec<_>>()
    );
    for a in &s.apps {
        println!("      {} {:?} vol {:.2} muted {} system {}", a.id, a.name, a.volume, a.muted, a.is_system_sounds);
    }
}

fn print_media(media: &NowPlayingService) {
    match media.current() {
        None => println!("no session"),
        Some(n) => println!(
            "{:?} - {:?} [{:?}] {:?} pos {:.2?}/{:?} rate {} prev {} next {} toggle {} seek {} shuffle {:?} repeat {:?} art {:?} app {:?}",
            n.title,
            n.artist,
            n.album,
            n.status,
            n.position_now(),
            n.duration,
            n.rate,
            n.can_prev,
            n.can_next,
            n.can_toggle,
            n.can_seek,
            n.shuffle,
            n.repeat,
            n.art.as_ref().map(|a| (a.width, a.height, &a.bgra[..4])),
            n.app_id
        ),
    }
}
