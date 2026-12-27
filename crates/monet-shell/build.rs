//! Puts the icons of the programs into monet.exe. The linker takes a compiled resource file as it is, so no resource compiler is
//! needed. Shortcuts name an icon by its number, see `programs.rs`.

use std::{env, fs, path::Path};

const NAMES: [&str; 6] = ["monet", "files", "settings", "music", "tasks", "snip"];

/// One resource with a number as type and as name.
fn put(out: &mut Vec<u8>, kind: u16, name: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for number in [kind, name] {
        out.extend(0xFFFFu16.to_le_bytes());
        out.extend(number.to_le_bytes());
    }
    // Version of the data, flags, language, version, characteristics.
    out.extend([0; 16]);
    out.extend(data);
    out.resize(out.len().next_multiple_of(4), 0);
}

fn main() {
    let folder = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../assets/icons");
    let mut out = vec![];
    // Marks a file for 32-bit Windows and later.
    put(&mut out, 0, 0, &[]);
    let mut next = 1u16;
    for (i, name) in NAMES.iter().enumerate() {
        let file = folder.join(format!("{name}.ico"));
        println!("cargo:rerun-if-changed={}", file.display());
        let ico = fs::read(&file).unwrap();
        let count = usize::from(u16::from_le_bytes([ico[4], ico[5]]));
        let mut group = ico[..6].to_vec();
        for entry in ico[6..6 + 16 * count].chunks(16) {
            let number = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
            let (size, at) = (number(8), number(12));
            put(&mut out, 3, next, &ico[at..at + size]);
            // The same as in the file, but with a number in the place of the position.
            group.extend(&entry[..12]);
            group.extend(next.to_le_bytes());
            next += 1;
        }
        put(&mut out, 14, i as u16 + 1, &group);
    }
    let file = Path::new(&env::var("OUT_DIR").unwrap()).join("icons.res");
    fs::write(&file, out).unwrap();
    println!("cargo:rustc-link-arg-bins={}", file.display());
}
