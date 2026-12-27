//! Prints the wallpaper of Windows. With `-- --write <picture>` it shows that picture for five seconds, then a plain colour,
//! and puts back what was there before. `-- --plain 000000` leaves a plain colour (blue, green, red)
//! and `-- --leave <picture>` a picture, as another program would.

use std::{path::PathBuf, thread::sleep, time::Duration};

use monet_platform::desktop::{self, Fit, Look};

fn main() {
    for m in desktop::monitors() {
        println!("{m:?}");
    }
    let before = desktop::save().expect("the wallpaper can be read");
    println!("{before:#?}");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let on_all = |look: Look| before.looks.iter().map(|l| (l.0.clone(), look.clone())).collect::<Vec<_>>();
    let picture = match &args[..] {
        [how, color] if how == "--plain" => {
            let color = u32::from_str_radix(color, 16).unwrap();
            return println!("{:?}", desktop::show(&on_all(Look::Plain(color)), before.fit, color));
        }
        [how, picture] if how == "--leave" => {
            return println!("{:?}", desktop::show(&on_all(Look::Picture(PathBuf::from(picture))), before.fit, before.color));
        }
        [how, picture] if how == "--write" => Look::Picture(PathBuf::from(picture)),
        _ => return,
    };
    println!("picture: {:?}", desktop::show(&on_all(picture.clone()), Fit::Fill, before.color));
    sleep(Duration::from_secs(5));
    println!("  shown: {}", desktop::save().is_ok_and(|s| s.looks.iter().all(|l| l.1 == picture)));
    println!("plain:   {:?}", desktop::show(&on_all(Look::Plain(0x40_2080)), Fit::Fill, 0));
    sleep(Duration::from_secs(2));
    println!("  shown: {:?}", desktop::save().map(|s| (s.looks, s.color)));
    println!("back:    {:?}", desktop::restore(&before));
    sleep(Duration::from_secs(1));
    println!("  as before: {}", desktop::save().is_ok_and(|s| s == before));
}
