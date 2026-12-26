//! The system media transport controls sessions (what the volume flyout shows).

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Media::MediaPlaybackAutoRepeatMode as RepeatMode;
use windows::Storage::Streams::IRandomAccessStreamReference;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory, WICBitmapDitherTypeNone, WICBitmapInterpolationModeFant,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IStream};
use windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream;

use crate::{Wake, lock};

const MAX_ART: u32 = 384;
const COALESCE: Duration = Duration::from_millis(30);
const ART_RETRY: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Playing,
    Paused,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Repeat {
    Off,
    One,
    All,
}

/// Premultiplied, top-down BGRA; the longer side is at most 384 px.
#[derive(Clone, Debug, PartialEq)]
pub struct Art {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct NowPlaying {
    pub app_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub status: Status,
    pub can_prev: bool,
    pub can_next: bool,
    pub can_toggle: bool,
    pub can_seek: bool,
    pub shuffle: Option<bool>,
    pub repeat: Option<Repeat>,
    pub position: Duration,
    pub position_at: Instant,
    pub rate: f64,
    pub duration: Option<Duration>,
    pub art: Option<Arc<Art>>,
}

impl NowPlaying {
    pub fn position_now(&self) -> Duration {
        self.position_when(Instant::now())
    }

    fn position_when(&self, now: Instant) -> Duration {
        let mut p = self.position;
        if self.status == Status::Playing {
            let elapsed = now.saturating_duration_since(self.position_at);
            p = p.saturating_add(elapsed.mul_f64(self.rate.clamp(0.0, 16.0)));
        }
        self.duration.map_or(p, |d| p.min(d))
    }

    fn empty(app_id: String) -> Self {
        Self {
            app_id,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            status: Status::Stopped,
            can_prev: false,
            can_next: false,
            can_toggle: false,
            can_seek: false,
            shuffle: None,
            repeat: None,
            position: Duration::ZERO,
            position_at: Instant::now(),
            rate: 1.0,
            duration: None,
            art: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Command {
    TogglePlay,
    Previous,
    Next,
    Seek(Duration),
    SetShuffle(bool),
    SetRepeat(Repeat),
}

enum Msg {
    Sessions,
    Properties(u64),
    /// Playback info or timeline.
    Playback(u64),
    Command(Command),
    Stop,
}

#[derive(Default)]
struct Shared {
    current: Option<Arc<NowPlaying>>,
}

pub struct NowPlayingService {
    tx: Sender<Msg>,
    shared: Arc<Mutex<Shared>>,
    thread: Option<JoinHandle<()>>,
}

impl NowPlayingService {
    pub fn start(wake: Wake) -> Self {
        let (tx, rx) = channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let (worker_tx, worker_shared) = (tx.clone(), shared.clone());
        let thread = std::thread::Builder::new()
            .name("monet-now-playing".into())
            .spawn(move || unsafe {
                if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                    return;
                }
                let _ = run(&worker_tx, &rx, &worker_shared, &wake);
                CoUninitialize();
            })
            .ok();
        Self { tx, shared, thread }
    }

    /// The session Windows deems current; a playing session is preferred over a paused one.
    pub fn current(&self) -> Option<Arc<NowPlaying>> {
        lock(&self.shared).current.clone()
    }

    pub fn command(&self, command: Command) {
        let _ = self.tx.send(Msg::Command(command));
    }
}

impl Drop for NowPlayingService {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Track {
    id: u64,
    session: Session,
    tokens: [Option<i64>; 3],
    info: NowPlaying,
    /// Last (position, last-updated) seen, in 100 ns ticks.
    raw: (i64, i64),
    start: i64,
    art_retry: Option<Instant>,
}

impl Drop for Track {
    fn drop(&mut self) {
        let [props, playback, timeline] = self.tokens;
        if let Some(t) = props {
            let _ = self.session.RemoveMediaPropertiesChanged(t);
        }
        if let Some(t) = playback {
            let _ = self.session.RemovePlaybackInfoChanged(t);
        }
        if let Some(t) = timeline {
            let _ = self.session.RemoveTimelinePropertiesChanged(t);
        }
    }
}

fn signal<S, A>(tx: &Sender<Msg>, msg: impl Fn() -> Msg + Send + 'static) -> TypedEventHandler<S, A>
where
    S: windows_core::RuntimeType + 'static,
    A: windows_core::RuntimeType + 'static,
{
    let tx = tx.clone();
    TypedEventHandler::new(move |_, _| {
        let _ = tx.send(msg());
        Ok(())
    })
}

impl Track {
    fn new(id: u64, session: Session, tx: &Sender<Msg>) -> Self {
        let app_id = session.SourceAppUserModelId().map(|s| s.to_string()).unwrap_or_default();
        let tokens = [
            session.MediaPropertiesChanged(&signal(tx, move || Msg::Properties(id))).ok(),
            session.PlaybackInfoChanged(&signal(tx, move || Msg::Playback(id))).ok(),
            session.TimelinePropertiesChanged(&signal(tx, move || Msg::Playback(id))).ok(),
        ];
        let mut track = Self { id, session, tokens, info: NowPlaying::empty(app_id), raw: (0, 0), start: 0, art_retry: None };
        track.read_playback();
        track.read_properties(false);
        track
    }

    fn read_playback(&mut self) {
        let old = self.info.clone();
        let info = &mut self.info;
        if let Ok(p) = self.session.GetPlaybackInfo() {
            info.status = match p.PlaybackStatus() {
                Ok(PlaybackStatus::Playing) => Status::Playing,
                Ok(PlaybackStatus::Paused) => Status::Paused,
                // "Changing" is the gap between two tracks: keep what we had.
                Ok(PlaybackStatus::Changing) => info.status,
                _ => Status::Stopped,
            };
            if let Ok(c) = p.Controls() {
                info.can_prev = c.IsPreviousEnabled().unwrap_or(false);
                info.can_next = c.IsNextEnabled().unwrap_or(false);
                info.can_toggle = c.IsPlayPauseToggleEnabled().unwrap_or(false)
                    || c.IsPlayEnabled().unwrap_or(false)
                    || c.IsPauseEnabled().unwrap_or(false);
                info.can_seek = c.IsPlaybackPositionEnabled().unwrap_or(false);
            }
            info.shuffle = p.IsShuffleActive().and_then(|r| r.Value()).ok();
            info.repeat = p.AutoRepeatMode().and_then(|r| r.Value()).ok().map(|m| match m {
                RepeatMode::Track => Repeat::One,
                RepeatMode::List => Repeat::All,
                _ => Repeat::Off,
            });
            info.rate = p.PlaybackRate().and_then(|r| r.Value()).ok().filter(|r| *r > 0.0).unwrap_or(1.0);
        }
        if let Ok(t) = self.session.GetTimelineProperties() {
            let start = t.StartTime().map_or(0, |v| v.Duration);
            let end = t.EndTime().map_or(0, |v| v.Duration);
            let position = t.Position().map_or(0, |v| v.Duration);
            let updated = t.LastUpdatedTime().map_or(0, |v| v.UniversalTime);
            self.start = start;
            info.duration = (end > start).then(|| ticks(end - start));
            let raw = (position, updated);
            (info.position, info.position_at) =
                anchor(&old, raw == self.raw, info, ticks(position - start), age(updated, SystemTime::now()), Instant::now());
            self.raw = raw;
        }
    }

    /// `accept` takes the thumbnail even if it looks like the previous track's.
    fn read_properties(&mut self, accept: bool) {
        self.art_retry = None;
        let Ok(p) = self.session.TryGetMediaPropertiesAsync().and_then(|op| op.join()) else {
            return;
        };
        let title = p.Title().map(|s| s.to_string()).unwrap_or_default();
        let artist = p.Artist().map(|s| s.to_string()).unwrap_or_default();
        let album = p.AlbumTitle().map(|s| s.to_string()).unwrap_or_default();
        let info = &mut self.info;
        let same_track = (&title, &artist, &album) == (&info.title, &info.artist, &info.album);
        let same_album = !album.is_empty() && album == info.album;
        let new = p.Thumbnail().ok().and_then(|t| decode(&t).ok());
        let equal = matches!((&new, &info.art), (Some(n), Some(o)) if *n == **o);
        info.art = if equal && (same_track || same_album || accept) {
            info.art.clone()
        } else if equal {
            // Some apps publish the new title before the new thumbnail.
            self.art_retry = Some(Instant::now() + ART_RETRY);
            None
        } else if new.is_none() && same_track {
            info.art.clone()
        } else {
            new.map(Arc::new)
        };
        (info.title, info.artist, info.album) = (title, artist, album);
    }

    fn run(&mut self, command: Command) {
        // Apps may throttle timeline updates for seconds after a seek: show it at once.
        if let Command::Seek(to) = command
            && self.info.can_seek
        {
            (self.info.position, self.info.position_at) = (to, Instant::now());
        }
        let s = &self.session;
        // Fire and forget: the operation runs on even though its handle is dropped.
        let _ = match command {
            Command::TogglePlay => s.TryTogglePlayPauseAsync(),
            Command::Previous => s.TrySkipPreviousAsync(),
            Command::Next => s.TrySkipNextAsync(),
            Command::Seek(to) => s.TryChangePlaybackPositionAsync(self.start + (to.as_nanos() / 100) as i64),
            Command::SetShuffle(on) => s.TryChangeShuffleActiveAsync(on),
            Command::SetRepeat(r) => s.TryChangeAutoRepeatModeAsync(match r {
                Repeat::Off => RepeatMode::None,
                Repeat::One => RepeatMode::Track,
                Repeat::All => RepeatMode::List,
            }),
        };
    }
}

fn ticks(t: i64) -> Duration {
    Duration::from_nanos(t.max(0) as u64 * 100)
}

/// How long ago a WinRT `DateTime` was. Zero when the app left it unset or nonsensical.
fn age(updated: i64, now: SystemTime) -> Duration {
    const UNIX_AS_FILETIME: i64 = 116_444_736_000_000_000;
    let now = now.duration_since(UNIX_EPOCH).map_or(0, |d| (d.as_nanos() / 100) as i64);
    let age = ticks(now + UNIX_AS_FILETIME - updated);
    if age > Duration::from_secs(24 * 3600) { Duration::ZERO } else { age }
}

/// Where the position is anchored. Apps often leave the timeline untouched across pause and resume,
/// so an unchanged timeline keeps our own anchor, moved to now when status or rate changes.
fn anchor(old: &NowPlaying, unchanged: bool, new: &NowPlaying, position: Duration, age: Duration, now: Instant) -> (Duration, Instant) {
    if !unchanged {
        (position, now.checked_sub(age).unwrap_or(now))
    } else if (old.status, old.rate) == (new.status, new.rate) {
        (old.position, old.position_at)
    } else {
        (old.position_when(now), now)
    }
}

/// False for an update that only confirms what the UI already extrapolates.
fn significant(old: &NowPlaying, new: &NowPlaying, now: Instant) -> bool {
    let art_same = match (&old.art, &new.art) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (a, b) => a.is_none() && b.is_none(),
    };
    !art_same
        || old.app_id != new.app_id
        || old.title != new.title
        || old.artist != new.artist
        || old.album != new.album
        || old.status != new.status
        || (old.can_prev, old.can_next, old.can_toggle, old.can_seek) != (new.can_prev, new.can_next, new.can_toggle, new.can_seek)
        || old.shuffle != new.shuffle
        || old.repeat != new.repeat
        || old.rate != new.rate
        || old.duration != new.duration
        || old.position_when(now).abs_diff(new.position_when(now)) >= Duration::from_secs(1)
}

/// Index of the session to show, given each one's status and Windows' current one.
fn choose(statuses: &[Status], current: Option<usize>) -> Option<usize> {
    let playing = |i: &usize| statuses[*i] == Status::Playing;
    current.filter(playing).or_else(|| (0..statuses.len()).find(playing)).or(current).or_else(|| (!statuses.is_empty()).then_some(0))
}

fn decode(thumbnail: &IRandomAccessStreamReference) -> windows::core::Result<Art> {
    let stream = thumbnail.OpenReadAsync()?.join()?;
    unsafe {
        let stream: IStream = CreateStreamOverRandomAccessStream(&stream)?;
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let frame = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h)?;
        let long = w.max(h).max(1);
        let side = long.min(MAX_ART);
        let scale = |v: u32| ((u64::from(v) * u64::from(side) / u64::from(long)) as u32).max(1);
        let (width, height) = (scale(w), scale(h));
        let scaler = wic.CreateBitmapScaler()?;
        scaler.Initialize(&frame, width, height, WICBitmapInterpolationModeFant)?;
        let converter = wic.CreateFormatConverter()?;
        converter.Initialize(&scaler, &GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut bgra = vec![0; (width * height * 4) as usize];
        converter.CopyPixels(std::ptr::null(), width * 4, &mut bgra)?;
        Ok(Art { width, height, bgra })
    }
}

struct Worker {
    manager: Manager,
    tx: Sender<Msg>,
    tracks: Vec<Track>,
    next_id: u64,
    selected: Option<usize>,
}

impl Worker {
    fn resync(&mut self) {
        let mut old = std::mem::take(&mut self.tracks);
        let Ok(sessions) = self.manager.GetSessions() else {
            return;
        };
        for session in sessions {
            let track = match old.iter().position(|t| t.session == session) {
                Some(i) => old.swap_remove(i),
                None => {
                    self.next_id += 1;
                    Track::new(self.next_id, session, &self.tx)
                }
            };
            self.tracks.push(track);
        }
    }

    fn publish(&mut self, shared: &Mutex<Shared>, wake: &Wake) {
        let current = self.manager.GetCurrentSession().ok().and_then(|c| {
            let id = c.SourceAppUserModelId().ok()?.to_string();
            let by_identity = self.tracks.iter().position(|t| t.session == c);
            by_identity.or_else(|| self.tracks.iter().position(|t| t.info.app_id == id))
        });
        let statuses: Vec<_> = self.tracks.iter().map(|t| t.info.status).collect();
        self.selected = choose(&statuses, current);
        let new = self.selected.map(|i| &self.tracks[i].info);
        let mut s = lock(shared);
        let changed = match (&s.current, new) {
            (Some(o), Some(n)) => significant(o, n, Instant::now()),
            (o, n) => o.is_some() != n.is_some(),
        };
        if !changed {
            return;
        }
        s.current = new.cloned().map(Arc::new);
        drop(s);
        wake();
    }
}

fn run(tx: &Sender<Msg>, rx: &Receiver<Msg>, shared: &Mutex<Shared>, wake: &Wake) -> windows::core::Result<()> {
    let manager = Manager::RequestAsync()?.join()?;
    let sessions = manager.SessionsChanged(&signal(tx, || Msg::Sessions));
    let current = manager.CurrentSessionChanged(&signal(tx, || Msg::Sessions));
    let mut w = Worker { manager, tx: tx.clone(), tracks: Vec::new(), next_id: 0, selected: None };
    w.resync();
    w.publish(shared, wake);

    'outer: loop {
        let retry = w.tracks.iter().filter_map(|t| t.art_retry).min();
        let mut msg = match retry {
            Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(m) => Some(m),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => break,
            },
        };
        let mut resync = false;
        // id -> properties need re-reading too
        let mut dirty: HashMap<u64, bool> = HashMap::new();
        let deadline = Instant::now() + COALESCE;
        while let Some(m) = msg {
            match m {
                Msg::Stop => break 'outer,
                Msg::Command(c) => {
                    if let Some(i) = w.selected {
                        w.tracks[i].run(c);
                    }
                }
                Msg::Sessions => resync = true,
                Msg::Properties(id) => *dirty.entry(id).or_default() = true,
                Msg::Playback(id) => {
                    dirty.entry(id).or_default();
                }
            }
            msg = rx.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok();
        }
        if resync {
            w.resync();
        }
        let now = Instant::now();
        for t in &mut w.tracks {
            let props = dirty.get(&t.id);
            if props.is_some() {
                t.read_playback();
            }
            if props == Some(&true) {
                t.read_properties(false);
            } else if t.art_retry.is_some_and(|at| at <= now) {
                t.read_properties(true);
            }
        }
        w.publish(shared, wake);
    }

    if let Ok(t) = sessions {
        let _ = w.manager.RemoveSessionsChanged(t);
    }
    if let Ok(t) = current {
        let _ = w.manager.RemoveCurrentSessionChanged(t);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn playing(position: u64, at: Instant) -> NowPlaying {
        NowPlaying {
            status: Status::Playing,
            position: Duration::from_secs(position),
            position_at: at,
            duration: Some(Duration::from_secs(100)),
            ..NowPlaying::empty("a".into())
        }
    }

    #[test]
    fn extrapolates_and_clamps() {
        let t = Instant::now();
        let mut n = playing(10, t);
        let later = t + Duration::from_secs(5);
        assert_eq!(n.position_when(later), Duration::from_secs(15));
        n.rate = 2.0;
        assert_eq!(n.position_when(later), Duration::from_secs(20));
        assert_eq!(n.position_when(t + Duration::from_secs(500)), Duration::from_secs(100));
        n.status = Status::Paused;
        assert_eq!(n.position_when(later), Duration::from_secs(10));
    }

    #[test]
    fn anchor_survives_pause_and_resume_without_timeline_updates() {
        let t = Instant::now();
        let s = Duration::from_secs;
        let play = playing(10, t);
        let mut pause = play.clone();
        pause.status = Status::Paused;
        let (p, at) = anchor(&play, true, &pause, s(10), s(5), t + s(5));
        assert_eq!((p, at), (s(15), t + s(5)));
        (pause.position, pause.position_at) = (p, at);
        assert_eq!(anchor(&pause, true, &play, s(10), s(65), t + s(65)), (s(15), t + s(65)));
        // A fresh timeline is aged by its LastUpdatedTime.
        assert_eq!(anchor(&play, false, &play, s(40), s(3), t + s(5)), (s(40), t + s(2)));
    }

    #[test]
    fn age_of_timestamps() {
        let now = UNIX_EPOCH + Duration::from_secs(1000);
        let ft = 116_444_736_000_000_000 + 990 * 10_000_000;
        assert_eq!(age(ft, now), Duration::from_secs(10));
        assert_eq!(age(0, now), Duration::ZERO);
        assert_eq!(age(ft + 1_000_000_000, now), Duration::ZERO);
    }

    #[test]
    fn confirming_timeline_is_not_significant() {
        let t = Instant::now();
        let old = playing(10, t);
        let now = t + Duration::from_secs(5);
        assert!(!significant(&old, &playing(15, now), now));
        assert!(significant(&old, &playing(30, now), now));
    }

    #[test]
    fn prefers_playing() {
        use Status::*;
        assert_eq!(choose(&[Paused, Playing], Some(0)), Some(1));
        assert_eq!(choose(&[Playing, Playing], Some(1)), Some(1));
        assert_eq!(choose(&[Stopped, Paused], Some(1)), Some(1));
        assert_eq!(choose(&[Paused], None), Some(0));
        assert_eq!(choose(&[], None), None);
    }
}
