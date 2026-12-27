//! Weather from Open-Meteo and an offline city list.
//!
//! Nothing is sent until [`WeatherService::set_request`] is given a place. See `docs/weather.md`.

mod cities;
pub mod http;
mod parse;

pub use cities::{City, cities};

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    MostlyClear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    HeavyRain,
    FreezingRain,
    Snow,
    HeavySnow,
    Showers,
    Thunderstorm,
}

impl Sky {
    pub fn name(self) -> &'static str {
        match self {
            Sky::Clear => "Clear",
            Sky::MostlyClear => "Mostly clear",
            Sky::PartlyCloudy => "Partly cloudy",
            Sky::Cloudy => "Cloudy",
            Sky::Fog => "Fog",
            Sky::Drizzle => "Drizzle",
            Sky::Rain => "Rain",
            Sky::HeavyRain => "Heavy rain",
            Sky::FreezingRain => "Freezing rain",
            Sky::Snow => "Snow",
            Sky::HeavySnow => "Heavy snow",
            Sky::Showers => "Showers",
            Sky::Thunderstorm => "Thunderstorm",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Current {
    /// Degrees Celsius.
    pub temperature: f32,
    pub feels_like: f32,
    /// 0..1
    pub humidity: f32,
    /// km/h
    pub wind_speed: f32,
    /// Degrees, where the wind comes from.
    pub wind_direction: f32,
    /// hPa at sea level.
    pub pressure: f32,
    /// km
    pub visibility: Option<f32>,
    pub dew_point: f32,
    pub sky: Sky,
    pub is_day: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hour {
    /// Unix seconds.
    pub time: i64,
    pub temperature: f32,
    /// 0..1
    pub rain_chance: f32,
    pub sky: Sky,
    pub is_day: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    /// Year, month, day at the place.
    pub date: (i32, u32, u32),
    pub high: f32,
    pub low: f32,
    /// 0..1
    pub rain_chance: f32,
    /// mm
    pub rain: f32,
    /// cm
    pub snow: f32,
    pub sky: Sky,
    /// Unix seconds, 0 if unknown.
    pub sunrise: i64,
    pub sunset: i64,
    pub uv_index: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    /// Unix seconds.
    pub fetched: i64,
    /// Seconds east of UTC at the place.
    pub utc_offset: i32,
    pub current: Current,
    /// The next 48 hours.
    pub hours: Vec<Hour>,
    /// Today and the 6 days after it.
    pub days: Vec<Day>,
    /// European air quality index.
    pub air_quality: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    pub latitude: f64,
    pub longitude: f64,
    pub every_minutes: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Off,
    Loading,
    Fresh,
    /// The last try failed; old data may exist.
    Offline,
}

#[derive(Clone)]
pub struct Snapshot {
    pub status: Status,
    pub weather: Option<Arc<Weather>>,
}

type Fetch = fn(host: &str, path: &str) -> Option<String>;

const FORECAST_HOST: &str = "api.open-meteo.com";
const AIR_HOST: &str = "air-quality-api.open-meteo.com";

struct State {
    /// Coordinates already rounded.
    request: Option<Request>,
    /// Bumped when the place changes, so a reply for the old place is dropped.
    generation: u64,
    refresh: bool,
    stop: bool,
    fetching: bool,
    last_success: Option<Instant>,
    snapshot: Snapshot,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    cache: PathBuf,
    wake: Wake,
    fetch: Fetch,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct WeatherService {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl WeatherService {
    pub fn start(cache_dir: PathBuf, wake: Wake) -> Self {
        Self::start_with(cache_dir, wake, http::get)
    }

    fn start_with(cache_dir: PathBuf, wake: Wake, fetch: Fetch) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                request: None,
                generation: 0,
                refresh: false,
                stop: false,
                fetching: false,
                last_success: None,
                snapshot: Snapshot { status: Status::Off, weather: None },
            }),
            changed: Condvar::new(),
            cache: cache_dir.join("weather.json"),
            wake,
            fetch,
        });
        let worker = shared.clone();
        let thread = thread::Builder::new().name("monet-weather".into()).spawn(move || run(&worker)).ok();
        Self { shared, thread }
    }

    /// `None`, or coordinates that are not on Earth, turns weather off.
    pub fn set_request(&self, request: Option<Request>) {
        let request = request.and_then(rounded);
        let mut state = self.shared.lock();
        let before = state.snapshot.status;
        let had_weather = state.snapshot.weather.is_some();
        let place = |r: Option<Request>| r.map(|r| (r.latitude, r.longitude));
        let moved = place(state.request) != place(request);
        state.request = request;
        if moved {
            state.generation += 1;
            state.refresh = false;
            state.last_success = None;
            state.snapshot = Snapshot { status: if request.is_some() { Status::Loading } else { Status::Off }, weather: None };
        }
        if request.is_none() {
            // Under the lock, so the worker cannot write it back.
            remove_cache(&self.shared.cache);
        }
        let changed = before != state.snapshot.status || had_weather != state.snapshot.weather.is_some();
        drop(state);
        self.shared.changed.notify_all();
        if changed {
            (self.shared.wake)();
        }
    }

    pub fn refresh(&self) {
        let mut state = self.shared.lock();
        let recent = state.last_success.is_some_and(|t| t.elapsed() < Duration::from_secs(60));
        if state.request.is_some() && !recent {
            state.refresh = true;
            self.shared.changed.notify_all();
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.shared.lock().snapshot.clone()
    }
}

impl Drop for WeatherService {
    fn drop(&mut self) {
        let mut state = self.shared.lock();
        state.stop = true;
        let fetching = state.fetching;
        drop(state);
        self.shared.changed.notify_all();
        // shortcut: a thread inside a request (at most about a minute) is left to finish and exit on
        // its own rather than stall the UI; use asynchronous WinHTTP if it ever has to be joined.
        if let Some(thread) = self.thread.take().filter(|_| !fetching) {
            let _ = thread.join();
        }
    }
}

fn rounded(r: Request) -> Option<Request> {
    let valid = r.latitude.abs() <= 90.0 && r.longitude.abs() <= 180.0;
    valid.then(|| Request {
        latitude: (r.latitude * 100.0).round() / 100.0,
        longitude: (r.longitude * 100.0).round() / 100.0,
        every_minutes: r.every_minutes.clamp(10, 24 * 60),
    })
}

/// How long to wait after a try: the chosen interval, or a growing back-off after failures.
fn delay(failures: u32, every_minutes: u32) -> Duration {
    const BACKOFF: [u32; 6] = [1, 2, 5, 15, 30, 60];
    let minutes = match failures {
        0 => every_minutes,
        n => BACKOFF[(n as usize - 1).min(BACKOFF.len() - 1)],
    };
    Duration::from_secs(u64::from(minutes) * 60)
}

fn run(shared: &Shared) {
    let mut seen = 0;
    let mut failures = 0;
    let mut last_try: Option<Instant> = None;
    let mut state = shared.lock();
    while !state.stop {
        let Some(request) = state.request else {
            state = shared.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
            continue;
        };
        if state.generation != seen {
            seen = state.generation;
            failures = 0;
            last_try = None;
            drop(state);
            let cached = load_cache(&shared.cache, request);
            state = shared.lock();
            if state.generation == seen && cached.is_some() {
                state.snapshot.weather = cached.map(Arc::new);
                drop(state);
                (shared.wake)();
                state = shared.lock();
            }
            continue;
        }
        let left = last_try.map(|t| delay(failures, request.every_minutes).saturating_sub(t.elapsed()));
        if let Some(left) = left.filter(|left| !left.is_zero() && !state.refresh) {
            state = shared.changed.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0;
            continue;
        }
        state.refresh = false;
        state.fetching = true;
        drop(state);

        let at = format!("latitude={:.2}&longitude={:.2}", request.latitude, request.longitude);
        let forecast = (shared.fetch)(FORECAST_HOST, &forecast_path(&at));
        // Checked again so that turning weather off stops the second request.
        let wanted = {
            let state = shared.lock();
            !state.stop && state.generation == seen
        };
        let air = (wanted && forecast.is_some())
            .then(|| (shared.fetch)(AIR_HOST, &format!("/v1/air-quality?{at}&current=european_aqi")))
            .flatten();
        let now = unix_now();
        let weather = forecast.as_deref().and_then(|f| parse::weather(f, air.as_deref(), now, now));
        last_try = Some(Instant::now());

        state = shared.lock();
        state.fetching = false;
        if state.stop || state.generation != seen {
            continue;
        }
        let changed = match weather {
            Some(weather) => {
                failures = 0;
                store_cache(&shared.cache, request, now, forecast.as_deref(), air.as_deref());
                state.last_success = last_try;
                state.refresh = false;
                state.snapshot = Snapshot { status: Status::Fresh, weather: Some(Arc::new(weather)) };
                true
            }
            None => {
                failures += 1;
                std::mem::replace(&mut state.snapshot.status, Status::Offline) != Status::Offline
            }
        };
        if changed {
            drop(state);
            (shared.wake)();
            state = shared.lock();
        }
    }
}

fn forecast_path(at: &str) -> String {
    format!(
        "/v1/forecast?{at}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,wind_speed_10m,\
         wind_direction_10m,pressure_msl,visibility,dew_point_2m,\
         weather_code,is_day\
         &hourly=temperature_2m,precipitation_probability,weather_code,is_day\
         &daily=temperature_2m_max,temperature_2m_min,precipitation_probability_max,\
         precipitation_sum,snowfall_sum,weather_code,sunrise,sunset,uv_index_max\
         &timeformat=unixtime&timezone=auto&forecast_days=7&forecast_hours=48"
    )
}

fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The cache holds the replies as received, so it goes through the same careful parser.
fn store_cache(path: &Path, at: Request, fetched: i64, forecast: Option<&str>, air: Option<&str>) {
    let text = serde_json::json!({
        "latitude": at.latitude,
        "longitude": at.longitude,
        "fetched": fetched,
        "forecast": forecast,
        "air": air,
    })
    .to_string();
    let temporary = path.with_extension("json.tmp");
    // A cache that cannot be written only costs the head start at the next run.
    let _ = path
        .parent()
        .map_or(Ok(()), fs::create_dir_all)
        .and_then(|()| fs::write(&temporary, text))
        .and_then(|()| fs::rename(&temporary, path));
}

fn load_cache(path: &Path, at: Request) -> Option<Weather> {
    let text = fs::read_to_string(path).ok()?;
    let cache: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
    let same = cache["latitude"].as_f64() == Some(at.latitude) && cache["longitude"].as_f64() == Some(at.longitude);
    let weather =
        same.then(|| parse::weather(cache["forecast"].as_str()?, cache["air"].as_str(), cache["fetched"].as_i64()?, unix_now())).flatten();
    if weather.is_none() {
        remove_cache(path);
    }
    weather
}

/// Deletes the stored forecast, for a start with the weather turned off.
pub fn forget(cache_dir: &Path) {
    remove_cache(&cache_dir.join("weather.json"));
}

fn remove_cache(path: &Path) {
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(path.with_extension("json.tmp"));
}

#[cfg(test)]
mod tests;
