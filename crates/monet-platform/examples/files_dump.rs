//! Live check of file search and the small system queries. Never calls `session::perform`.

use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use monet_platform::files::{FileResults, FileSearch};
use monet_platform::{image, session, stats};

/// Waits until the results belong to `query`.
fn wait(search: &FileSearch, woken: &mpsc::Receiver<()>, query: &str) -> Option<Arc<FileResults>> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let results = search.results();
        if results.query == query {
            return Some(results);
        }
        woken.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok()?;
    }
}

fn main() {
    let mut sampler = stats::StatsSampler::new();
    let (tx, woken) = mpsc::channel();
    let search = FileSearch::start(Arc::new(move || {
        let _ = tx.send(());
    }));
    println!("available at start: {}", search.results().available);

    for query in ["notepad", "*.rs monet", "kernel32.dll", "windows", "C:", "zzqqxx-no-such-file", "   "] {
        let start = Instant::now();
        search.query(query, 5);
        match wait(&search, &woken, query) {
            Some(r) => {
                println!("{query:?}: {} hits in {:?}, available {}", r.hits.len(), start.elapsed(), r.available);
                for hit in r.hits.iter().take(2) {
                    println!("    dir={} {} -> {}", hit.is_dir, hit.name, hit.path.display());
                }
            }
            None => println!("{query:?}: TIMEOUT"),
        }
    }

    for round in 0..20 {
        let queries = ["a", "ex", "sys", "conf", "cargo.toml"];
        let start = Instant::now();
        for query in queries {
            search.query(query, 50);
        }
        let results = wait(&search, &woken, "cargo.toml").expect("newest query answered");
        let elapsed = start.elapsed();
        // Give any late reply to an older query the chance to overwrite the newest.
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(search.results().query, "cargo.toml", "stale result won");
        assert!(results.hits.iter().all(|h| h.name.to_lowercase().contains("cargo.toml")));
        if round == 0 {
            println!("5 rapid queries: newest won, {} hits in {elapsed:?}", results.hits.len());
        }
    }
    println!("20 rapid rounds: no stale result");

    let start = Instant::now();
    drop(search);
    println!("drop: {:?}", start.elapsed());

    let start = Instant::now();
    let wallpaper = image::wallpaper_path();
    println!("wallpaper: {wallpaper:?} ({:?})", start.elapsed());
    let user = session::current_user();
    let stock = std::path::PathBuf::from(r"C:\Windows\Web\Wallpaper\Windows\img0.jpg");
    for (path, max) in [(Some(wallpaper.as_ref().unwrap_or(&stock)), 1920), (user.picture.as_ref(), 96)] {
        if let Some(path) = path {
            let start = Instant::now();
            let size = image::load_file(path, max).map(|i| (i.width, i.height));
            println!("load_file max {max}: {size:?} in {:?}", start.elapsed());
        }
    }
    println!("dark: {}", image::system_uses_dark());
    println!("user: {user:?}");
    println!("actions: {:?}", session::available_actions());
    let start = Instant::now();
    let now = sampler.sample();
    println!("stats: {now:?} ({:?})", start.elapsed());
}
