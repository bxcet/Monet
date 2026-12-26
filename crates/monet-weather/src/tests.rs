use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;

use super::*;

const FORECAST: &str = include_str!("../testdata/paris_forecast.json");
const AIR: &str = include_str!("../testdata/paris_air.json");
const PARIS: Request = Request { latitude: 48.8566, longitude: 2.3522, every_minutes: 30 };
const WAIT: Duration = Duration::from_secs(5);

/// The time at which the saved reply was current.
fn then() -> i64 {
    let root: serde_json::Value = serde_json::from_str(FORECAST).unwrap();
    root["current"]["time"].as_i64().unwrap()
}

#[test]
fn saved_reply() {
    let w = parse::weather(FORECAST, Some(AIR), then(), then()).unwrap();
    assert_eq!(w.utc_offset, 3600);
    assert_eq!(w.days.len(), 7);
    assert_eq!(w.days[0].date, (2026, 12, 26));
    assert_eq!(w.days[6].date, (2027, 1, 1));
    assert!(w.days.iter().all(|d| d.high >= d.low && d.sunset > d.sunrise));
    assert!(w.hours.len() >= 47);
    assert!(w.hours.windows(2).all(|p| p[1].time - p[0].time == 3600));
    assert!((0.0..=1.0).contains(&w.current.humidity));
    assert!(w.current.visibility.unwrap() < 200.0, "kilometres");
    assert_eq!(w.air_quality, Some(23.0));

    let later = parse::weather(FORECAST, None, then(), then() + 3 * 86_400).unwrap();
    assert_eq!(later.days.len(), 4);
    assert!(later.hours.is_empty());
}

#[test]
fn hostile_and_truncated_replies() {
    let bad = [
        "",
        "null",
        "[]",
        "{}",
        "7",
        r#"{"current":null}"#,
        r#"{"current":{"temperature_2m":null}}"#,
        r#"{"current":{"temperature_2m":"hot"}}"#,
        r#"{"current":{"temperature_2m":1e999}}"#,
        r#"{"current":{"temperature_2m":NaN}}"#,
    ];
    for text in bad {
        assert!(parse::weather(text, Some(text), 0, 0).is_none(), "{text}");
    }
    assert!(parse::weather(&"[".repeat(100_000), None, 0, 0).is_none());
    for end in (0..FORECAST.len()).step_by(7) {
        if let Some(cut) = FORECAST.get(..end) {
            assert!(parse::weather(cut, None, 0, 0).is_none());
        }
    }

    let odd = r#"{"utc_offset_seconds": 9223372036854775807,
        "current": {"temperature_2m": 1e30, "relative_humidity_2m": -5, "wind_speed_10m": -1,
            "wind_direction_10m": 725, "pressure_msl": 0, "weather_code": "x", "visibility": null},
        "hourly": {"time": [9223372036854775807, -1, 7200, 10800, null], "temperature_2m": [1, 2, 3]},
        "daily": {"time": [86400, 172800], "temperature_2m_max": [5], "temperature_2m_min": []}}"#;
    let w = parse::weather(odd, Some("{}"), 0, 0).unwrap();
    assert_eq!(w.current.temperature, 70.0);
    assert_eq!(w.current.humidity, 0.0);
    assert_eq!(w.current.wind_speed, 0.0);
    assert_eq!(w.current.pressure, 850.0);
    assert_eq!(w.current.sky, Sky::Cloudy);
    assert_eq!(w.current.visibility, None);
    assert_eq!(w.hours.len(), 1);
    assert!(w.days.is_empty());
    assert_eq!(w.air_quality, None);
}

#[test]
fn wmo_codes() {
    use Sky::*;
    let table = [
        (0, Clear),
        (1, MostlyClear),
        (2, PartlyCloudy),
        (3, Cloudy),
        (48, Fog),
        (55, Drizzle),
        (57, FreezingRain),
        (63, Rain),
        (65, HeavyRain),
        (67, FreezingRain),
        (73, Snow),
        (75, HeavySnow),
        (80, Showers),
        (82, HeavyRain),
        (86, HeavySnow),
        (99, Thunderstorm),
        (-1, Cloudy),
        (1000, Cloudy),
    ];
    for (code, sky) in table {
        assert_eq!(parse::sky(code), sky, "{code}");
    }
    assert_eq!(PartlyCloudy.name(), "Partly cloudy");
}

#[test]
fn back_off() {
    let minutes: Vec<u64> = (0..9).map(|f| delay(f, 30).as_secs() / 60).collect();
    assert_eq!(minutes, [30, 1, 2, 5, 15, 30, 60, 60, 60]);
}

#[test]
fn coordinates_are_rounded_before_they_leave() {
    let r = rounded(PARIS).unwrap();
    assert_eq!((r.latitude, r.longitude), (48.86, 2.35));
    for latitude in [f64::NAN, f64::INFINITY, 91.0] {
        assert!(rounded(Request { latitude, ..PARIS }).is_none());
    }
}

fn top(query: &str) -> String {
    let c = cities(query, 1).pop().unwrap_or_else(|| panic!("{query}"));
    format!("{}, {}", c.name, c.region)
}

#[test]
fn city_search() {
    assert_eq!(top("Zurich"), "Zürich, Switzerland");
    assert_eq!(top("zürich"), "Zürich, Switzerland");
    assert_eq!(top("sao paulo"), "São Paulo, Brazil");
    assert_eq!(top("makkah"), "Makkah, Saudi Arabia");
    assert_eq!(top("Mecca"), "Makkah, Saudi Arabia");
    assert_eq!(top("medina"), "Madinah, Saudi Arabia");
    assert_eq!(top("cologne"), "Köln, Germany");
    assert_eq!(top("münchen"), "Munich, Germany");
    assert_eq!(top("LOND"), "London, United Kingdom");
    assert_eq!(top("paulo"), "São Paulo, Brazil");
    let regions: Vec<String> = cities("springfield", 9).into_iter().map(|c| c.region).collect();
    assert!(regions.contains(&"Illinois, United States".to_owned()));
    assert!(cities("", 5).is_empty());
    assert!(cities(" - ", 5).is_empty());
    assert!(cities("qqqqzz", 5).is_empty());
    assert_eq!(cities("a", 8).len(), 8);

    let start = Instant::now();
    for query in ["a", "san", "new y", "zzzz"] {
        cities(query, 10);
    }
    let each = start.elapsed() / 4;
    println!("search: {each:?}");
    assert!(cfg!(debug_assertions) || each < Duration::from_millis(5));
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("monet-weather-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn service(dir: &Path, fetch: Fetch) -> (WeatherService, mpsc::Receiver<()>) {
    let (send, receive) = mpsc::channel();
    let wake: Wake = Arc::new(move || {
        let _ = send.send(());
    });
    (WeatherService::start_with(dir.to_owned(), wake, fetch), receive)
}

fn settle(service: &WeatherService, wakes: &mpsc::Receiver<()>, status: Status) {
    while service.snapshot().status != status {
        wakes.recv_timeout(WAIT).expect("no wake");
    }
}

static IDLE: AtomicUsize = AtomicUsize::new(0);

#[test]
fn no_request_without_a_place() {
    let dir = folder("idle");
    let (s, wakes) = service(&dir, |_, _| {
        IDLE.fetch_add(1, Ordering::SeqCst);
        None
    });
    s.refresh();
    s.set_request(None);
    s.refresh();
    s.set_request(Some(Request { latitude: f64::NAN, ..PARIS }));
    assert!(wakes.recv_timeout(Duration::from_millis(200)).is_err());
    assert_eq!(s.snapshot().status, Status::Off);
    drop(s);
    assert_eq!(IDLE.load(Ordering::SeqCst), 0);
    let _ = fs::remove_dir_all(dir);
}

static SENT: Mutex<Vec<String>> = Mutex::new(Vec::new());

#[test]
fn fetch_cache_and_turn_off() {
    let dir = folder("cycle");
    let cache = dir.join("weather.json");
    let (s, wakes) = service(&dir, |host, path| {
        SENT.lock().unwrap().push(format!("{host}{path}"));
        Some(if host == AIR_HOST { AIR } else { FORECAST }.to_owned())
    });
    s.set_request(Some(PARIS));
    settle(&s, &wakes, Status::Fresh);
    assert_eq!(s.snapshot().weather.unwrap().air_quality, Some(23.0));
    assert!(cache.exists());
    s.refresh(); // Under a minute old, so ignored.
    thread::sleep(Duration::from_millis(100));
    drop(s);
    {
        let sent = SENT.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert!(sent[0].starts_with("api.open-meteo.com/v1/forecast?latitude=48.86&longitude=2.35&"));
        assert_eq!(sent[1], "air-quality-api.open-meteo.com/v1/air-quality?latitude=48.86&longitude=2.35&current=european_aqi");
    }

    // The next start shows the cache while the network is down.
    let (s, wakes) = service(&dir, |_, _| None);
    s.set_request(Some(PARIS));
    settle(&s, &wakes, Status::Offline);
    assert!(s.snapshot().weather.is_some());
    s.set_request(None);
    assert_eq!(s.snapshot().status, Status::Off);
    assert!(s.snapshot().weather.is_none());
    assert!(!cache.exists());

    // A cache for another place is thrown away.
    store_cache(&cache, rounded(PARIS).unwrap(), then(), Some(FORECAST), None);
    s.set_request(Some(Request { latitude: 10.0, ..PARIS }));
    settle(&s, &wakes, Status::Offline);
    assert!(s.snapshot().weather.is_none());
    assert!(!cache.exists());
    drop(s);
    let _ = fs::remove_dir_all(dir);
}

#[test]
fn city_time_zones() {
    let table = [
        ("paris", "Romance Standard Time"),
        ("london", "GMT Standard Time"),
        ("makkah", "Arab Standard Time"),
        ("dubai", "Arabian Standard Time"),
        ("istanbul", "Turkey Standard Time"),
        ("sydney", "AUS Eastern Standard Time"),
        ("karachi", "Pakistan Standard Time"),
        ("casablanca", "Morocco Standard Time"),
        ("kathmandu", "Nepal Standard Time"),
    ];
    for (query, zone) in table {
        assert_eq!(cities(query, 1)[0].timezone, zone, "{query}");
    }
    // Every line parses and has a zone; a space matches nothing, so go letter by letter.
    let all: Vec<City> = ('a'..='z').flat_map(|c| cities(&c.to_string(), usize::MAX)).collect();
    assert!(all.len() > 10_000);
    assert!(all.iter().all(|c| !c.timezone.is_empty()));
}
