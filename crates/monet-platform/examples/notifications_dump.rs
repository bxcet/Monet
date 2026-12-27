//! Counts the notifications in the notification centre and shows when the number changes. Prints no text of them.
//! `cargo run -p monet-platform --example notifications_dump -- [seconds] [text that marks those to remove]`

use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use monet_platform::notifications::NotificationService;

fn main() {
    let mut args = std::env::args().skip(1);
    let seconds = args.next().and_then(|s| s.parse().ok()).unwrap_or(10);
    let marked = args.next();
    let (tx, rx) = mpsc::channel();
    let service = NotificationService::start(Arc::new(move || _ = tx.send(()))).unwrap();
    let (began, mut seen) = (Instant::now(), 0);
    while let Ok(()) = rx.recv_timeout(Duration::from_secs(seconds).saturating_sub(began.elapsed())) {
        let s = service.state();
        let named = s.items.iter().filter(|n| !n.app.is_empty()).count();
        let unnamed = s.items.iter().filter(|n| n.app_name.is_empty()).count();
        let titled = s.items.iter().filter(|n| !n.title.is_empty()).count();
        println!(
            "{:>6.2?}: {} notifications, {named} with an app, {unnamed} without a name, {titled} with a title, {:?}, quiet {}",
            began.elapsed(),
            s.items.len(),
            s.access,
            s.quiet
        );
        seen += 1;
        let mine: Vec<u32> = s.items.iter().filter(|n| marked.as_ref().is_some_and(|m| n.title == *m)).map(|n| n.id).collect();
        if !mine.is_empty() {
            println!("        removing {} marked with {:?}", mine.len(), marked.as_ref().unwrap());
            service.remove(mine);
        }
    }
    println!("{seen} changes in {seconds} s");
}
