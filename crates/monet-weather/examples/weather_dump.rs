//! Fetches the weather for a city for real: `cargo run --release --example weather_dump -- Paris`

use std::process::Command;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use monet_weather::{Request, Status, WeatherService, cities};

fn main() {
    let query = std::env::args().skip(1).collect::<Vec<_>>().join(" ");
    let start = Instant::now();
    let found = cities(&query, 1);
    println!("search (builds the index): {:?}", start.elapsed());
    let start = Instant::now();
    cities(&query, 8);
    println!("search again: {:?}", start.elapsed());
    let Some(city) = found.first() else {
        eprintln!("no city matches {query:?}");
        std::process::exit(1);
    };

    let dir = std::env::temp_dir().join(format!("monet-weather-dump-{}", std::process::id()));
    let (send, receive) = mpsc::channel();
    let service = WeatherService::start(
        dir.clone(),
        Arc::new(move || {
            let _ = send.send(());
        }),
    );
    let start = Instant::now();
    service.set_request(Some(Request { latitude: city.latitude, longitude: city.longitude, every_minutes: 30 }));
    while service.snapshot().status == Status::Loading {
        if receive.recv_timeout(Duration::from_secs(90)).is_err() {
            break;
        }
    }
    let took = start.elapsed();
    let snapshot = service.snapshot();
    println!("{}, {}: {:?} after {took:?}", city.name, city.region, snapshot.status);
    if let Some(w) = snapshot.weather {
        println!("fetched {} offset {} air quality {:?}", w.fetched, w.utc_offset, w.air_quality);
        println!("{:#?}", w.current);
        println!("{} hours, first {:?}", w.hours.len(), w.hours.first());
        for day in &w.days {
            println!("{day:?}");
        }
    }
    let _ = Command::new("tasklist").args(["/FI", &format!("PID eq {}", std::process::id()), "/FO", "LIST"]).status();
    service.set_request(None);
    let _ = std::fs::remove_dir(dir);
}
