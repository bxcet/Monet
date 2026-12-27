//! Monet Music. `monet --music` runs it as a process of its own. It shows the playlists of Spotify and of YouTube Music in one
//! window, plays them by the ways that the two services allow, and copies playlists from one to the other.
//!
//! Nothing plays in this window itself. Spotify plays in its own program or on another device, which its Web API controls, and
//! YouTube Music on its own page: YouTube allows other programs only its video player, and there are no videos here. What plays is
//! shown and controlled through Windows.

mod view;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use monet_material::Scheme;
use monet_media::{
    audio::AudioService,
    now_playing::{Command, NowPlaying, NowPlayingService, Repeat, Status},
};
use monet_music::{
    Error, LIKED, Playlist, Service, Track,
    auth::{self, Account},
    spotify::{self, Device},
    sync::{self, Known, Plan},
    youtube,
};
use monet_platform::{Image, Wake, apps, image};
use monet_ui::{Gfx, Point, Ui, clipboard};
use serde::{Deserialize, Serialize};
use windows::{Win32::Graphics::Direct2D::ID2D1Bitmap1, core::w};

use crate::{
    apart::{self, Menu, Notice, View, Win},
    app::{seed_of, spec},
    config::Config,
    lyrics::{self, Lyrics},
    programs,
};

const FILE: &str = "music.toml";
const KNOWN: &str = "music-known.json";
/// Lists that are no playlists.
const RECENT: &str = "recent";
const TOP: &str = "top";
/// How long after the last time a pair of playlists is brought together again.
const AGAIN: u64 = 12 * 3600;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Page {
    Playing,
    Search,
    #[default]
    Library,
    Albums,
    Recent,
    Top,
    Queue,
    Sync,
    Settings,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Sort {
    #[default]
    Own,
    Title,
    Artist,
    Album,
    Length,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Way {
    #[default]
    ToYouTube,
    ToSpotify,
    Both,
}

/// Two playlists that belong together.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Pair {
    spotify: String,
    spotify_name: String,
    youtube: String,
    youtube_name: String,
    way: Way,
    /// Also when the program starts, without asking.
    auto: bool,
    /// Seconds since 1970.
    last: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Prefs {
    page: Page,
    /// `None` shows both.
    only: Option<Service>,
    sort: Sort,
    compact: bool,
    covers: bool,
    /// Colours of the page with the cover come from the cover.
    cover_colors: bool,
    wave: bool,
    lyrics_shown: bool,
    /// Asks LRCLIB. Off until the user says so.
    lyrics_online: bool,
    lyrics: lyrics::Looks,
    /// The device of Spotify that was chosen last.
    device: String,
    /// Opens songs of Spotify in its program instead of playing them through its Web API.
    open_there: bool,
    pairs: Vec<Pair>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            page: Page::Library,
            only: None,
            sort: Sort::Own,
            compact: false,
            covers: true,
            cover_colors: true,
            wave: true,
            lyrics_shown: true,
            lyrics_online: false,
            lyrics: lyrics::Looks { size: 2, ..Default::default() },
            device: String::new(),
            open_there: false,
            pairs: vec![],
        }
    }
}

/// Something that comes from the network.
#[derive(Clone, Default)]
enum Load<T> {
    #[default]
    Not,
    Waiting,
    Ready(Arc<T>),
    Failed(String),
}

impl<T> Load<T> {
    fn ready(&self) -> Option<Arc<T>> {
        if let Self::Ready(it) = self { Some(it.clone()) } else { None }
    }

    fn of(result: monet_music::Result<T>) -> Self {
        match result {
            Ok(it) => Self::Ready(Arc::new(it)),
            Err(why) => Self::Failed(why.to_string()),
        }
    }
}

enum News {
    SignedIn(Service, monet_music::Result<Account>),
    Lists(Service, monet_music::Result<Vec<Playlist>>),
    Albums(monet_music::Result<Vec<Playlist>>),
    Songs(String, monet_music::Result<Vec<Track>>),
    Found(Service, String, monet_music::Result<Vec<Track>>),
    FoundAlbums(String, monet_music::Result<Vec<Playlist>>),
    Queue(monet_music::Result<Vec<Track>>),
    Devices(monet_music::Result<Vec<Device>>, Point),
    /// Words for the user, and the list that has changed.
    Done(monet_music::Result<String>, Option<(Service, String)>),
    Progress(usize, usize),
    Planned(usize, Known, monet_music::Result<Vec<(Service, Plan)>>),
    Synced(usize, Known, monet_music::Result<String>),
    /// A new playlist for a pair.
    Paired(monet_music::Result<Pair>),
    Lyrics(String, Result<Option<Lyrics>, String>),
    Sleep(u32),
}

/// Runs work that waits, and brings back what comes of it.
#[derive(Clone)]
struct Post {
    tx: Sender<News>,
    wake: Wake,
}

impl Post {
    fn send(&self, news: News) {
        let _ = self.tx.send(news);
        (self.wake)();
    }

    fn run(&self, work: impl FnOnce(&Self) + Send + 'static) {
        let post = self.clone();
        std::thread::spawn(move || work(&post));
    }
}

type Loaded = Arc<Mutex<Vec<(String, Option<Image>)>>>;

/// Covers, cut to a square.
struct Covers {
    ask: Sender<String>,
    done: Loaded,
    /// `None` while it loads or when there is none.
    all: HashMap<String, Option<(ID2D1Bitmap1, u32)>>,
}

impl Covers {
    fn new(wake: &Wake) -> Self {
        let (ask, asked) = channel::<String>();
        let asked = Arc::new(Mutex::new(asked));
        let done = Loaded::default();
        for _ in 0..4 {
            let (asked, done, wake) = (asked.clone(), done.clone(), wake.clone());
            std::thread::spawn(move || {
                loop {
                    let next = asked.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok(address) = next else { return };
                    let picture = monet_music::picture(&address).and_then(|b| image::load_memory(&b, 480)).map(square);
                    done.lock().unwrap_or_else(PoisonError::into_inner).push((address, picture));
                    wake();
                }
            });
        }
        Self { ask, done, all: HashMap::new() }
    }

    /// Asks for it the first time.
    fn get(&mut self, address: &str) -> Option<(ID2D1Bitmap1, u32)> {
        if let Some(known) = self.all.get(address) {
            return known.clone();
        }
        // Enough for every list on the screen many times over.
        if self.all.len() > 600 {
            self.all.clear();
        }
        self.all.insert(address.to_owned(), None);
        let _ = self.ask.send(address.to_owned());
        None
    }

    fn receive(&mut self, gfx: &Gfx) {
        for (address, picture) in std::mem::take(&mut *self.done.lock().unwrap_or_else(PoisonError::into_inner)) {
            let made = picture.and_then(|p| Some((gfx.bitmap(p.width, p.height, &p.bgra)?, seed_of(&p.bgra))));
            self.all.insert(address, made);
        }
    }
}

/// The middle of a picture. Those of videos are wide, often with the square cover in the middle.
fn square(p: Image) -> Image {
    let side = p.width.min(p.height);
    let (x, y) = (((p.width - side) / 2) as usize, ((p.height - side) / 2) as usize);
    let (side, width) = (side as usize, p.width as usize);
    let rows = (y..y + side).flat_map(|row| &p.bgra[(row * width + x) * 4..(row * width + x + side) * 4]);
    let bgra = rows.copied().collect();
    Image { width: side as u32, height: side as u32, bgra }
}

/// What is playing, wherever that is.
#[derive(Clone)]
struct Now {
    title: String,
    artist: String,
    album: String,
    playing: bool,
    position: Duration,
    length: Option<Duration>,
    can_seek: bool,
    can_prev: bool,
    can_next: bool,
    shuffle: Option<bool>,
    repeat: Option<Repeat>,
    cover: Option<(ID2D1Bitmap1, u32)>,
}

/// Waits for a name.
enum Naming {
    New(Service, Option<Track>),
    Rename(Playlist),
}

/// Waits for the choice of a playlist.
enum Pick {
    Add(Service, Track),
    Copy(Playlist),
}

#[derive(Clone)]
enum Act {
    Play(Service, Option<String>, Arc<Vec<Track>>, usize),
    Later(Track),
    Add(Service, Track),
    Remove(Playlist, Track),
    Like(Service, Track, bool),
    Find(String),
    There(Service, String, bool),
    Copy(String),
    Rename(Playlist),
    CopyList(Playlist),
    Sort(Sort),
    Device(String),
    Sleep(u64),
    SaveCurrent,
}

struct Music {
    prefs: Prefs,
    config: Config,
    post: Post,
    rx: Receiver<News>,
    accounts: HashMap<Service, Arc<Account>>,
    /// Client ID and secret, as they are in the fields.
    fields: HashMap<Service, (String, String)>,
    signing: Option<(Service, Arc<AtomicBool>)>,
    lists: HashMap<Service, Load<Vec<Playlist>>>,
    albums: Load<Vec<Playlist>>,
    songs: HashMap<String, Load<Vec<Track>>>,
    found: HashMap<Service, Load<Vec<Track>>>,
    found_albums: Load<Vec<Playlist>>,
    asked: String,
    spotify_queue: Load<Vec<Track>>,
    opened: Option<Playlist>,
    search: String,
    media: NowPlayingService,
    audio: AudioService,
    track: Option<Arc<NowPlaying>>,
    cover: Option<(ID2D1Bitmap1, u32)>,
    covers: Covers,
    lyrics: (String, Load<Option<Lyrics>>),
    known: Known,
    review: Option<(usize, Vec<(Service, Plan)>)>,
    /// How far the comparison is, and the switch that stops it.
    busy: Option<(usize, usize, Arc<AtomicBool>)>,
    menu: Option<Menu<Act>>,
    naming: Option<(Naming, String)>,
    pick: Option<(Pick, String)>,
    notice: Notice,
    sleep: Option<(u32, Instant)>,
    sleeps: u32,
    front: bool,
}

pub fn run() {
    apart::run(&programs::MUSIC, w!("MonetMusic"), (1160.0, 760.0), 0, |wake, _| {
        let read = |name: &str| std::fs::read_to_string(monet_recovery::state_dir().join(name)).ok();
        let prefs: Prefs = read(FILE).and_then(|t| toml::from_str(&t).ok()).unwrap_or_default();
        let (tx, rx) = channel();
        let mut music = Music {
            config: Config::load(),
            post: Post { tx, wake: wake.clone() },
            rx,
            accounts: HashMap::new(),
            fields: Service::ALL.iter().map(|s| (*s, auth::load(*s).map(|k| (k.client, k.secret)).unwrap_or_default())).collect(),
            signing: None,
            lists: HashMap::new(),
            albums: Load::Not,
            songs: HashMap::new(),
            found: HashMap::new(),
            found_albums: Load::Not,
            asked: String::new(),
            spotify_queue: Load::Not,
            opened: None,
            search: String::new(),
            media: NowPlayingService::start(wake.clone()),
            audio: AudioService::start(wake.clone()),
            track: None,
            cover: None,
            covers: Covers::new(&wake),
            lyrics: Default::default(),
            known: read(KNOWN).and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default(),
            review: None,
            busy: None,
            menu: None,
            naming: None,
            pick: None,
            notice: Notice::default(),
            sleep: None,
            sleeps: 0,
            front: true,
            prefs,
        };
        for service in Service::ALL {
            if let Some(account) = Account::load(service) {
                music.accounts.insert(service, Arc::new(account));
                music.load_lists(service);
            }
        }
        if music.accounts.is_empty() {
            music.prefs.page = Page::Settings;
        }
        music.load_page();
        music.sync_old();
        music
    });
}

impl View for Music {
    fn draw(&mut self, ui: &mut Ui, win: &mut Win) {
        view::draw(ui, self, win);
    }

    fn news(&mut self, gfx: &Gfx, lost: bool) {
        if lost {
            self.covers.all.clear();
            (self.cover, self.track) = (None, None);
        }
        self.covers.receive(gfx);
        while let Ok(news) = self.rx.try_recv() {
            self.receive(news);
        }
        let track = self.media.current();
        let art = |t: &Option<Arc<NowPlaying>>| t.as_ref().and_then(|t| t.art.clone());
        let (old, new) = (art(&self.track), art(&track));
        if old.as_ref().map(Arc::as_ptr) != new.as_ref().map(Arc::as_ptr) {
            self.cover = new.and_then(|a| Some((gfx.bitmap(a.width, a.height, &a.bgra)?, seed_of(&a.bgra))));
        }
        self.track = track;
        self.find_lyrics();
    }

    fn shown(&mut self, _visible: bool, front: bool) {
        self.front = front;
        if front {
            // The folder with lyrics and the colours are set in the settings of the shell.
            self.config = Config::load();
        }
    }

    fn end(&mut self) {
        self.save();
    }
}

impl Music {
    fn save(&self) {
        let text = toml::to_string(&self.prefs).unwrap_or_default();
        if let Err(error) = crate::config::write_atomic(FILE, &text) {
            monet_recovery::log(&format!("{FILE}: {error}"));
        }
    }

    fn save_known(&mut self, known: Known) {
        self.known = known;
        let text = serde_json::to_string(&self.known).unwrap_or_default();
        if let Err(error) = crate::config::write_atomic(KNOWN, &text) {
            monet_recovery::log(&format!("{KNOWN}: {error}"));
        }
    }

    fn account(&self, service: Service) -> Option<Arc<Account>> {
        self.accounts.get(&service).cloned()
    }

    /// Does something with an account in the background.
    fn with(&mut self, service: Service, work: impl FnOnce(&Account, &Post) + Send + 'static) {
        match self.account(service) {
            Some(account) => self.post.run(move |post| work(&account, post)),
            None => self.notice.say(format!("Sign in to {} in the settings first.", service.name())),
        }
    }

    // ---- loading ---------------------------------------------------------------------------------

    fn load_lists(&mut self, service: Service) {
        self.lists.insert(service, Load::Waiting);
        self.with(service, move |account, post| {
            let all = if service == Service::Spotify { spotify::playlists(account) } else { youtube::playlists(account) };
            post.send(News::Lists(service, all));
        });
    }

    fn key(service: Service, list: &str) -> String {
        format!("{service:?}:{list}")
    }

    fn load_songs(&mut self, service: Service, list: &str) {
        let key = Self::key(service, list);
        self.songs.insert(key.clone(), Load::Waiting);
        let list = list.to_owned();
        self.with(service, move |account, post| {
            let songs = match (service, &*list) {
                (Service::Spotify, RECENT) => spotify::recent(account),
                (Service::Spotify, TOP) => spotify::top(account),
                (Service::Spotify, _) => spotify::tracks(account, &list),
                (Service::YouTube, _) => youtube::tracks(account, &list),
            };
            post.send(News::Songs(key, songs));
        });
    }

    /// What a page shows is asked for when it is opened.
    fn load_page(&mut self) {
        if !self.accounts.contains_key(&Service::Spotify) {
            return;
        }
        match self.prefs.page {
            Page::Albums if matches!(self.albums, Load::Not | Load::Failed(_)) => {
                self.albums = Load::Waiting;
                self.with(Service::Spotify, |account, post| post.send(News::Albums(spotify::albums(account))));
            }
            Page::Recent => self.load_songs(Service::Spotify, RECENT),
            Page::Top if !self.songs.contains_key(&Self::key(Service::Spotify, TOP)) => self.load_songs(Service::Spotify, TOP),
            Page::Queue => {
                self.with(Service::Spotify, |account, post| post.send(News::Queue(spotify::queue(account))));
            }
            _ => {}
        }
    }

    fn go(&mut self, page: Page) {
        (self.prefs.page, self.opened) = (page, None);
        self.search.clear();
        self.load_page();
    }

    fn open_list(&mut self, list: Playlist) {
        if !matches!(self.songs.get(&Self::key(list.service, &list.id)), Some(Load::Ready(_) | Load::Waiting)) {
            self.load_songs(list.service, &list.id);
        }
        self.search.clear();
        self.opened = Some(list);
    }

    fn refresh(&mut self) {
        match self.opened.clone() {
            Some(list) => self.load_songs(list.service, &list.id),
            None if self.prefs.page == Page::Library => {
                self.accounts.keys().copied().collect::<Vec<_>>().into_iter().for_each(|s| self.load_lists(s));
            }
            None => {
                self.albums = Load::Not;
                self.songs.remove(&Self::key(Service::Spotify, TOP));
                self.load_page();
            }
        }
    }

    fn find(&mut self) {
        let words = self.search.trim().to_owned();
        if words.is_empty() || words == self.asked {
            return;
        }
        self.asked = words.clone();
        (self.found, self.found_albums) = Default::default();
        for service in Service::ALL {
            if !self.accounts.contains_key(&service) || self.prefs.only.is_some_and(|o| o != service) {
                continue;
            }
            self.found.insert(service, Load::Waiting);
            let words = words.clone();
            self.with(service, move |account, post| {
                let songs = match service {
                    Service::Spotify => spotify::search(account, &words, 3),
                    Service::YouTube => youtube::search(account, &words, 30),
                };
                post.send(News::Found(service, words.clone(), songs));
                if service == Service::Spotify {
                    let albums = spotify::search_albums(account, &words);
                    post.send(News::FoundAlbums(words, albums));
                }
            });
        }
    }

    fn receive(&mut self, news: News) {
        // Without a valid sign-in, everything else would fail too.
        let ended = |r: &Error| *r == Error::SignedOut;
        match news {
            News::SignedIn(service, result) => {
                self.signing = None;
                match result {
                    Ok(account) => {
                        self.accounts.insert(service, Arc::new(account));
                        self.notice.say(format!("Signed in to {}.", service.name()));
                        self.load_lists(service);
                    }
                    Err(why) => self.notice.say(why.to_string()),
                }
            }
            News::Lists(service, result) => {
                if result.as_ref().is_err_and(ended) {
                    self.accounts.remove(&service);
                }
                self.lists.insert(service, Load::of(result));
            }
            News::Albums(result) => self.albums = Load::of(result),
            News::Songs(key, result) => {
                self.songs.insert(key, Load::of(result));
            }
            News::Found(service, words, result) if words == self.asked => {
                self.found.insert(service, Load::of(result));
            }
            News::FoundAlbums(words, result) if words == self.asked => self.found_albums = Load::of(result),
            News::Found(..) | News::FoundAlbums(..) => {}
            News::Queue(result) => self.spotify_queue = Load::of(result),
            News::Devices(Ok(devices), at) if !devices.is_empty() => {
                let row = |d: &Device| {
                    let icon = match &*d.kind {
                        "Computer" => monet_ui::Icon::COMPUTER,
                        "Smartphone" | "Tablet" => monet_ui::Icon::SMARTPHONE,
                        "TV" => monet_ui::Icon::CONNECTED_TV,
                        _ => monet_ui::Icon::SPEAKER,
                    };
                    let name = if d.active { format!("{} (plays now)", d.name) } else { d.name.clone() };
                    apart::item(icon, name, Act::Device(d.id.clone()))
                };
                self.menu = Some(Menu { at, groups: vec![devices.iter().map(row).collect()] });
            }
            News::Devices(Ok(_), _) => self.notice.say("Spotify runs nowhere. Start it on this computer or on another device."),
            News::Devices(Err(why), _) => self.notice.say(why.to_string()),
            News::Done(result, changed) => {
                match result {
                    Ok(words) if words.is_empty() => {}
                    Ok(words) => self.notice.say(words),
                    Err(why) => self.notice.say(why.to_string()),
                }
                if let Some((service, list)) = changed {
                    if self.opened.as_ref().is_some_and(|o| o.service == service && o.id == list) {
                        self.load_songs(service, &list);
                    } else {
                        self.songs.remove(&Self::key(service, &list));
                    }
                    self.load_lists(service);
                }
            }
            News::Progress(done, all) => {
                if let Some(busy) = &mut self.busy {
                    (busy.0, busy.1) = (done, all);
                }
            }
            News::Planned(pair, known, result) => {
                self.busy = None;
                self.save_known(known);
                match result {
                    Ok(plans) => self.review = Some((pair, plans)),
                    Err(why) => self.notice.say(why.to_string()),
                }
            }
            News::Synced(pair, known, result) => {
                self.busy = None;
                self.save_known(known);
                match result {
                    Ok(words) => {
                        if let Some(pair) = self.prefs.pairs.get_mut(pair) {
                            pair.last = seconds();
                        }
                        self.save();
                        self.notice.say(words);
                        self.songs.clear();
                        // One after the other.
                        self.sync_old();
                    }
                    Err(why) => self.notice.say(why.to_string()),
                }
            }
            News::Paired(result) => match result {
                Ok(pair) => self.add_pair(pair),
                Err(why) => self.notice.say(why.to_string()),
            },
            News::Lyrics(key, result) if key == self.lyrics.0 => {
                self.lyrics.1 = match result {
                    Ok(found) => Load::Ready(Arc::new(found)),
                    Err(why) => Load::Failed(why),
                };
            }
            News::Lyrics(..) => {}
            News::Sleep(number) => {
                if self.sleep.is_some_and(|s| s.0 == number) {
                    self.sleep = None;
                    if self.now().is_some_and(|n| n.playing) {
                        self.toggle();
                    }
                }
            }
        }
    }

    // ---- playing ---------------------------------------------------------------------------------

    /// What plays, if it is music.
    fn now(&self) -> Option<Now> {
        let t = self.track.as_ref()?;
        if !is_music(&t.app_id, &t.album) && self.known_song(&t.title).is_none() {
            return None;
        }
        Some(Now {
            title: t.title.clone(),
            artist: t.artist.clone(),
            album: t.album.clone(),
            playing: t.status == Status::Playing,
            position: t.position_now(),
            length: t.duration.filter(|d| !d.is_zero()),
            can_seek: t.can_seek,
            can_prev: t.can_prev,
            can_next: t.can_next,
            shuffle: t.shuffle,
            repeat: t.repeat,
            cover: self.cover.clone(),
        })
    }

    /// The song of YouTube with this title, if it is in a list that was opened.
    fn known_song(&self, title: &str) -> Option<Track> {
        let lists = self.songs.iter().filter(|(key, _)| key.starts_with("YouTube:")).filter_map(|(_, l)| l.ready());
        let found = self.found.get(&Service::YouTube).and_then(Load::ready);
        lists.chain(found).find_map(|l| l.iter().find(|t| !title.is_empty() && t.title == title).cloned())
    }

    fn is_spotify(&self) -> bool {
        self.track.as_ref().is_some_and(|t| t.app_id.to_lowercase().contains("spotify"))
    }

    fn command(&mut self, command: Command) {
        self.media.command(command);
    }

    fn toggle(&mut self) {
        self.command(Command::TogglePlay);
    }

    fn play(&mut self, service: Service, list: Option<String>, songs: &Arc<Vec<Track>>, first: usize) {
        let Some(song) = songs.get(first) else { return };
        if self.prefs.open_there {
            return self.show_there(service, &song.id.clone(), false);
        }
        match service {
            Service::YouTube => {
                // Every song opens a page of its own, and two songs at once are never wanted.
                if self.now().is_some_and(|n| n.playing) {
                    self.toggle();
                }
                self.open(&youtube::address(&song.id, list.as_deref()));
            }
            Service::Spotify => {
                let ids: Vec<String> = songs.iter().map(|t| t.id.clone()).collect();
                let wanted = self.prefs.device.clone();
                self.with(service, move |account, post| {
                    let result = play_spotify(account, list.as_deref(), &ids, first, &wanted);
                    let result = match result {
                        // Without Premium, the program of Spotify can still show the song.
                        Err(Error::Refused(why)) => {
                            let _ = apps::open(&spotify::address(&ids[first], false, false));
                            Ok(format!("{why} The song opens in Spotify instead."))
                        }
                        other => other.map(|()| String::new()),
                    };
                    post.send(News::Done(result, None));
                });
            }
        }
    }

    fn show_there(&mut self, service: Service, id: &str, is_list: bool) {
        let address = match service {
            Service::Spotify => spotify::address(id, is_list, false),
            Service::YouTube if is_list => format!("https://music.youtube.com/playlist?list={}", if id == LIKED { "LM" } else { id }),
            Service::YouTube => youtube::address(id, None),
        };
        self.open(&address);
    }

    fn open(&mut self, address: &str) {
        if apps::open(address).is_err() {
            self.notice.say("Windows found no program for it.");
        }
    }

    /// The program that plays, in the mixer of Windows, and its volume.
    fn mixer(&self) -> Option<(String, f32)> {
        let app = self.track.as_ref()?.app_id.to_lowercase();
        let state = self.audio.state();
        let of = |exe: &std::path::Path| exe.file_stem().is_some_and(|s| app.contains(&s.to_string_lossy().to_lowercase()));
        state.apps.iter().find(|a| a.exe.as_deref().is_some_and(of)).map(|a| (a.id.clone(), a.volume))
    }

    fn set_volume(&mut self, level: f32) {
        if let Some((id, _)) = self.mixer() {
            self.audio.set_app_volume(&id, level);
        }
    }

    fn find_lyrics(&mut self) {
        let Some(now) = self.now().filter(|n| !n.title.is_empty()) else {
            self.lyrics = Default::default();
            return;
        };
        let (folder, online) = (self.config.lyrics.folder.clone(), self.prefs.lyrics_online);
        let key = format!("{online}\n{}\n{}", now.artist, now.title);
        if key == self.lyrics.0 {
            return;
        }
        self.lyrics = (key.clone(), Load::Waiting);
        self.post.run(move |post| {
            let found = lyrics::look(&folder, online, (&now.title, &now.artist, &now.album), now.length);
            post.send(News::Lyrics(key, found));
        });
    }

    /// Colours of the cover.
    fn scheme(&self, cover: Option<u32>) -> Option<Scheme> {
        cover.filter(|_| self.prefs.cover_colors).map(|seed| Scheme::new(spec(&self.config, Some(seed))))
    }

    // ---- changing --------------------------------------------------------------------------------

    fn sign_in(&mut self, service: Service) {
        let (client, secret) = self.fields.get(&service).cloned().unwrap_or_default();
        let (client, secret) = (client.trim().to_owned(), secret.trim().to_owned());
        if client.is_empty() {
            return self.notice.say("Enter the client ID first.");
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.signing = Some((service, stop.clone()));
        self.post.run(move |post| {
            let open = |address: &str| {
                let _ = apps::open(address);
            };
            let result = auth::sign_in(service, &client, &secret, open, || stop.load(Ordering::Relaxed));
            post.send(News::SignedIn(service, result));
        });
    }

    fn sign_out(&mut self, service: Service) {
        self.accounts.remove(&service);
        self.lists.remove(&service);
        self.songs.clear();
        self.opened = None;
        if service == Service::Spotify {
            (self.albums, self.spotify_queue) = Default::default();
        }
        self.post.run(move |_| auth::sign_out(service));
    }

    fn act(&mut self, act: Act) {
        match act {
            Act::Play(service, list, songs, i) => self.play(service, list, &songs, i),
            Act::Later(song) => self.with(Service::Spotify, move |account, post| {
                let result = spotify::enqueue(account, &song.id).map(|()| format!("{} plays after this song.", song.title));
                post.send(News::Done(result, None));
            }),
            Act::Add(service, song) => self.pick = Some((Pick::Add(service, song), String::new())),
            Act::Remove(list, song) => {
                let service = list.service;
                self.with(service, move |account, post| {
                    let result = match service {
                        Service::Spotify => spotify::remove(account, &list.id, &song.id),
                        Service::YouTube => youtube::remove(account, &list.id, &song),
                    };
                    post.send(News::Done(result.map(|()| format!("Removed from {}.", list.name)), Some((service, list.id))));
                });
            }
            Act::Like(service, song, on) => self.with(service, move |account, post| {
                let result = match service {
                    Service::Spotify => spotify::like(account, std::slice::from_ref(&song.id), on),
                    Service::YouTube => youtube::like(account, &song.id, on),
                };
                let words = if on { "Added to what you like." } else { "Removed from what you like." };
                post.send(News::Done(result.map(|()| words.into()), Some((service, LIKED.into()))));
            }),
            Act::Find(words) => {
                self.go(Page::Search);
                self.search = words;
                self.find();
            }
            Act::There(service, id, is_list) => self.show_there(service, &id, is_list),
            Act::Copy(text) => {
                clipboard::set_text(&text);
            }
            Act::Rename(list) => {
                let name = list.name.clone();
                self.naming = Some((Naming::Rename(list), name));
            }
            Act::CopyList(list) => self.pick = Some((Pick::Copy(list), String::new())),
            Act::Sort(sort) => self.prefs.sort = sort,
            Act::Device(id) => {
                self.prefs.device = id.clone();
                self.with(Service::Spotify, move |account, post| {
                    post.send(News::Done(spotify::transfer(account, &id).map(|()| String::new()), None));
                });
            }
            Act::Sleep(minutes) => {
                self.sleeps += 1;
                let (number, time) = (self.sleeps, Duration::from_secs(minutes * 60));
                self.sleep = (minutes > 0).then(|| (number, Instant::now() + time));
                if minutes > 0 {
                    self.post.run(move |post| {
                        std::thread::sleep(time);
                        post.send(News::Sleep(number));
                    });
                }
            }
            Act::SaveCurrent => match self.now().filter(|_| !self.is_spotify()).and_then(|n| self.known_song(&n.title)) {
                Some(song) => self.act(Act::Like(Service::YouTube, song, true)),
                None => self.with(Service::Spotify, |account, post| {
                    let result = spotify::current(account).and_then(|song| {
                        let song = song.ok_or(Error::Refused("Spotify plays no song now.".into()))?;
                        spotify::like(account, &[song.id], true)?;
                        Ok(format!("{} is in your liked songs.", song.title))
                    });
                    post.send(News::Done(result, Some((Service::Spotify, LIKED.into()))));
                }),
            },
        }
    }

    fn named(&mut self, naming: Naming, name: String) {
        match naming {
            Naming::Rename(list) => {
                let service = list.service;
                self.with(service, move |account, post| {
                    let result = match service {
                        Service::Spotify => spotify::rename(account, &list.id, &name),
                        Service::YouTube => youtube::rename(account, &list.id, &name),
                    };
                    post.send(News::Done(result.map(|()| "Renamed.".into()), Some((service, list.id))));
                });
            }
            Naming::New(service, song) => self.with(service, move |account, post| {
                let result = create(account, &name).and_then(|list| {
                    song.map_or(Ok(()), |song| add(account, &list, &song.id))?;
                    Ok(format!("{name} was made."))
                });
                post.send(News::Done(result, Some((service, String::new()))));
            }),
        }
    }

    /// Adds a song to a playlist, also of the other service, where the same song is looked for.
    fn add_to(&mut self, from: Service, song: Track, list: Playlist) {
        let mut known = self.known.clone();
        self.with(list.service, move |account, post| {
            let result = if from == list.service {
                add(account, &list.id, &song.id)
            } else {
                let plan = sync::plan(std::slice::from_ref(&song), &[], account, &mut known, |_, _| true);
                match (plan.stopped, plan.steps.into_iter().next()) {
                    (Some(why), _) => Err(why),
                    (None, Some(sync::Step { to: Some((found, _)), on: true, .. })) => add(account, &list.id, &found.id),
                    _ => Err(Error::Refused(format!("{} was not found on {}.", song.title, list.service.name()))),
                }
            };
            let words = format!("{} is in {} now.", song.title, list.name);
            post.send(News::Done(result.map(|()| words), Some((list.service, list.id))));
        });
    }

    // ---- bringing playlists together -------------------------------------------------------------

    /// Makes a pair of a playlist and another one at the other service, which may still have to be made.
    fn pair(&mut self, list: Playlist, with: Option<Playlist>) {
        let other = if list.service == Service::Spotify { Service::YouTube } else { Service::Spotify };
        self.with(other, move |account, post| {
            let made = match with {
                Some(p) => Ok((p.id, p.name)),
                None => create(account, &list.name).map(|id| (id, list.name.clone())),
            };
            post.send(News::Paired(made.map(|(id, name)| match other {
                Service::YouTube => Pair {
                    spotify: list.id,
                    spotify_name: list.name,
                    youtube: id,
                    youtube_name: name,
                    way: Way::ToYouTube,
                    ..Default::default()
                },
                Service::Spotify => Pair {
                    spotify: id,
                    spotify_name: name,
                    youtube: list.id,
                    youtube_name: list.name,
                    way: Way::ToSpotify,
                    ..Default::default()
                },
            })));
        });
    }

    fn add_pair(&mut self, pair: Pair) {
        let same = |p: &Pair| p.spotify == pair.spotify && p.youtube == pair.youtube;
        let i = self.prefs.pairs.iter().position(same).unwrap_or_else(|| {
            self.prefs.pairs.push(pair.clone());
            self.prefs.pairs.len() - 1
        });
        self.save();
        self.go(Page::Sync);
        self.compare(i, false);
    }

    /// Both accounts, or a message that one is missing.
    fn both(&mut self) -> Option<(Arc<Account>, Arc<Account>)> {
        let both = self.account(Service::Spotify).zip(self.account(Service::YouTube));
        if both.is_none() {
            self.notice.say("This needs both accounts. Sign in to them in the settings.");
        }
        both
    }

    /// Finds out what is missing. With `add`, whatever is sure is added at once.
    fn compare(&mut self, i: usize, add: bool) {
        let Some(pair) = self.prefs.pairs.get(i).cloned().filter(|_| self.busy.is_none()) else { return };
        let Some((spotify, youtube)) = self.both() else { return };
        let stop = Arc::new(AtomicBool::new(false));
        (self.busy, self.review) = (Some((0, 0, stop.clone())), None);
        let mut known = self.known.clone();
        self.post.run(move |post| {
            let plans = plans(&pair, &spotify, &youtube, &mut known, &stop, post);
            if add {
                let result = plans.and_then(|p| add_all(&pair, &p, &spotify, &youtube, &stop, post));
                post.send(News::Synced(i, known, result));
            } else {
                post.send(News::Planned(i, known, plans));
            }
        });
    }

    /// Adds what was chosen in the list.
    fn add_reviewed(&mut self) {
        let Some((i, plans)) = self.review.take() else { return };
        let (Some(pair), Some((spotify, youtube))) = (self.prefs.pairs.get(i).cloned(), self.both()) else { return };
        let stop = Arc::new(AtomicBool::new(false));
        self.busy = Some((0, 0, stop.clone()));
        let mut known = self.known.clone();
        // What the user has confirmed is known from now on.
        for (service, plan) in &plans {
            for step in plan.steps.iter().filter(|s| s.on) {
                if let Some((to, _)) = &step.to {
                    known.put(&step.from.id, &to.id, *service);
                }
            }
        }
        self.post.run(move |post| {
            let result = add_all(&pair, &plans, &spotify, &youtube, &stop, post);
            post.send(News::Synced(i, known, result));
        });
    }

    /// The first pair that wants to be brought together by itself and was not lately.
    fn sync_old(&mut self) {
        let due = |p: &Pair| p.auto && seconds().saturating_sub(p.last) > AGAIN;
        if self.accounts.len() == 2
            && let Some(i) = self.prefs.pairs.iter().position(due)
        {
            self.compare(i, true);
        }
    }
}

/// Videos are not shown here. Programs and pages for music name the album, which those for videos do not.
fn is_music(app: &str, album: &str) -> bool {
    let app = app.to_lowercase();
    !album.is_empty() || app.contains("spotify") || app.contains("music")
}

fn seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}

fn create(account: &Account, name: &str) -> monet_music::Result<String> {
    if account.service == Service::Spotify { spotify::create(account, name) } else { youtube::create(account, name) }
}

fn add(account: &Account, list: &str, song: &str) -> monet_music::Result<()> {
    match account.service {
        Service::Spotify => spotify::add(account, list, &[song.to_owned()]),
        Service::YouTube => youtube::add(account, list, song),
    }
}

/// Plays on the device that was chosen, that plays already, or on this computer, where Spotify is started if it has to be.
fn play_spotify(account: &Account, list: Option<&str>, ids: &[String], first: usize, wanted: &str) -> monet_music::Result<()> {
    let mut devices = spotify::devices(account)?;
    if devices.is_empty() {
        let _ = apps::open("spotify:");
        for _ in 0..15 {
            std::thread::sleep(Duration::from_secs(1));
            devices = spotify::devices(account)?;
            if !devices.is_empty() {
                break;
            }
        }
    }
    let device = choose(&devices, wanted).ok_or(Error::Refused("Spotify runs on no device.".into()))?;
    spotify::play(account, Some(&device.id), list, ids, first)
}

fn choose<'a>(devices: &'a [Device], wanted: &str) -> Option<&'a Device> {
    let find = |test: &dyn Fn(&&Device) -> bool| devices.iter().find(test);
    find(&|d| d.active).or(find(&|d| d.id == wanted)).or(find(&|d| d.kind == "Computer")).or(devices.first())
}

fn plans(
    pair: &Pair,
    spotify: &Account,
    youtube: &Account,
    known: &mut Known,
    stop: &AtomicBool,
    post: &Post,
) -> monet_music::Result<Vec<(Service, Plan)>> {
    let a = spotify::tracks(spotify, &pair.spotify)?;
    let b = youtube::tracks(youtube, &pair.youtube)?;
    let progress = |done, all| {
        post.send(News::Progress(done, all));
        !stop.load(Ordering::Relaxed)
    };
    let mut all = vec![];
    if pair.way != Way::ToSpotify {
        all.push((Service::YouTube, sync::plan(&a, &b, youtube, known, progress)));
    }
    if pair.way != Way::ToYouTube {
        all.push((Service::Spotify, sync::plan(&b, &a, spotify, known, progress)));
    }
    Ok(all)
}

fn add_all(
    pair: &Pair,
    plans: &[(Service, Plan)],
    spotify: &Account,
    youtube: &Account,
    stop: &AtomicBool,
    post: &Post,
) -> monet_music::Result<String> {
    let mut words = vec![];
    let mut stopped = None;
    for (service, plan) in plans {
        let (account, id, name) = match service {
            Service::Spotify => (spotify, &pair.spotify, &pair.spotify_name),
            Service::YouTube => (youtube, &pair.youtube, &pair.youtube_name),
        };
        let list = Playlist { service: *service, id: id.clone(), name: name.clone(), count: None, art: None, own: true };
        let (added, why) = sync::apply(plan, &list, account, |done, all| {
            post.send(News::Progress(done, all));
            !stop.load(Ordering::Relaxed)
        });
        words.push(format!("{added} songs were added to {name} on {}.", service.name()));
        stopped = stopped.or(why).or(plan.stopped.clone());
    }
    words.extend(stopped.map(|why| format!("Not everything: {why}")));
    Ok(words.join(" "))
}

/// The songs of a list that fit the search, in the chosen order, as numbers in the list.
fn arrange(songs: &[Track], search: &str, sort: Sort) -> Vec<usize> {
    let search = search.trim().to_lowercase();
    let fits = |t: &Track| [&t.title, &t.artist, &t.album].iter().any(|w| w.to_lowercase().contains(&search));
    let mut all: Vec<usize> = (0..songs.len()).filter(|i| search.is_empty() || fits(&songs[*i])).collect();
    match sort {
        Sort::Own => {}
        Sort::Title => all.sort_by_cached_key(|i| songs[*i].title.to_lowercase()),
        Sort::Artist => all.sort_by_cached_key(|i| (songs[*i].artist.to_lowercase(), songs[*i].album.to_lowercase())),
        Sort::Album => all.sort_by_cached_key(|i| songs[*i].album.to_lowercase()),
        Sort::Length => all.sort_by_key(|i| songs[*i].duration),
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn songs(names: &[&str]) -> Vec<Track> {
        names.iter().map(|n| Track { id: (*n).into(), title: (*n).into(), ..Default::default() }).collect()
    }

    #[test]
    fn videos_are_no_music() {
        assert!(!is_music("MSEdge", "") && !is_music("308046B0AF4A39CB", ""));
        assert!(is_music("MSEdge", "First Album") && is_music("Spotify.exe", "") && is_music("AppleInc.AppleMusicWin_x!App", ""));
    }

    #[test]
    fn lists_are_searched_and_sorted() {
        let mut list = songs(&["Bee", "ant", "Cat"]);
        list[2].artist = "Beethoven".into();
        assert_eq!(arrange(&list, "", Sort::Title), [1, 0, 2]);
        assert_eq!(arrange(&list, " BEE ", Sort::Own), [0, 2]);
    }

    #[test]
    fn where_spotify_plays() {
        let d = |id: &str, kind: &str, active| Device { id: id.into(), name: id.into(), kind: kind.into(), active };
        let all = [d("phone", "Smartphone", false), d("pc", "Computer", false)];
        assert_eq!((&*choose(&all, "").unwrap().id, &*choose(&all, "phone").unwrap().id), ("pc", "phone"));
        assert_eq!(choose(&[d("a", "Computer", false), d("tv", "TV", true)], "a").unwrap().id, "tv");
        assert!(choose(&[], "x").is_none());
    }

    #[test]
    fn covers_become_square() {
        let p = Image { width: 4, height: 2, bgra: (0..32).collect() };
        let s = square(p);
        assert_eq!((s.width, s.height, s.bgra), (2, 2, [(4..12).collect::<Vec<u8>>(), (20..28).collect()].concat()));
    }

    #[test]
    fn settings_come_back() {
        let prefs = Prefs { pairs: vec![Pair { auto: true, ..Default::default() }], only: Some(Service::YouTube), ..Default::default() };
        assert_eq!(toml::from_str::<Prefs>(&toml::to_string(&prefs).unwrap()).unwrap(), prefs);
        assert_eq!(toml::from_str::<Prefs>("").unwrap(), Prefs::default());
    }
}
