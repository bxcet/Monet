//! Prints whether Explorer shows icons on the desktop. `-- --show` and `-- --hide` **change that**, for tests of bringing them back.

use monet_recovery::icons;

fn main() {
    for arg in std::env::args().skip(1) {
        icons::show(arg == "--show").unwrap();
    }
    println!("shown: {}, hidden by Monet: {}", icons::are_shown().unwrap(), icons::has_saved_state());
}
