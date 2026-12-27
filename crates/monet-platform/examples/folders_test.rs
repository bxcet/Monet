//! `folders_test take <monet.exe>` makes folders and Win + E open Monet Files, `folders_test give-back` undoes it. Writes to the registry of the user.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match &args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["take", exe] => monet_platform::folders::take(exe.as_ref()),
        ["give-back"] => monet_platform::folders::give_back(),
        _ => return println!("take <monet.exe> | give-back"),
    };
    println!("{done:?}, folders open with {:?}", monet_platform::folders::program());
}
