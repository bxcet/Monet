//! Prints whether Explorer shows icons on the desktop and how many. `-- --toggle` changes that for two seconds and puts it back.

use monet_platform::deskview;

fn main() {
    let shown = deskview::are_shown().unwrap();
    println!("shown: {shown}, {} icons", deskview::places().map_or(0, |p| p.len()));
    if std::env::args().any(|a| a == "--toggle") {
        deskview::show(!shown).unwrap();
        println!("now: {}", deskview::are_shown().unwrap());
        std::thread::sleep(std::time::Duration::from_secs(2));
        let places = deskview::places().unwrap();
        println!("{} icons, places from {:?} to {:?}", places.len(), places.iter().map(|p| p.1).min(), places.iter().map(|p| p.1).max());
        deskview::show(shown).unwrap();
        println!("back: {}", deskview::are_shown().unwrap());
    }
}
