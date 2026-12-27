//! Icon packs: a folder with pictures that are named like the programs.

use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

use monet_platform::{apps::App, icons::IconSource};

/// Which icons have another picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Replaced {
    /// Pictures of the pack by name.
    pack: HashMap<String, PathBuf>,
    /// What the user chose, by app.
    own: BTreeMap<String, PathBuf>,
    /// Under which names an app can be in a pack.
    names: HashMap<String, Vec<String>>,
}

/// Only letters and digits, small: "Visual Studio Code" and "visual-studio-code" are the same.
fn plain(name: &str) -> String {
    name.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

fn stem(path: &Path) -> String {
    plain(&path.file_stem().unwrap_or_default().to_string_lossy())
}

/// The pictures in a folder. Not for the thread of the window.
pub fn read(folder: &Path) -> HashMap<String, PathBuf> {
    if folder.as_os_str().is_empty() {
        return HashMap::new();
    }
    let is_picture = |p: &PathBuf| {
        let ending = p.extension().map(|e| e.to_string_lossy().to_lowercase());
        ending.is_some_and(|e| ["png", "ico", "webp", "bmp", "jpg", "jpeg"].contains(&&*e))
    };
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten().take(20_000).map(|e| e.path());
    files.filter(is_picture).map(|p| (stem(&p), p)).filter(|p| !p.0.is_empty()).collect()
}

impl Replaced {
    pub fn new(pack: HashMap<String, PathBuf>, own: &BTreeMap<String, PathBuf>, apps: &[App]) -> Self {
        let names = |a: &App| {
            let target = a.target.as_deref().map(stem);
            (a.id.clone(), [Some(plain(&a.name)), target].into_iter().flatten().filter(|n| !n.is_empty()).collect())
        };
        // Without a pack nobody asks for them.
        let names = if pack.is_empty() { HashMap::new() } else { apps.iter().map(names).collect() };
        Self { pack, own: own.clone(), names }
    }

    pub fn pack(&self) -> HashMap<String, PathBuf> {
        self.pack.clone()
    }

    /// The picture to show in the place of an icon.
    pub fn of(&self, source: &IconSource) -> Option<IconSource> {
        let found = match source {
            IconSource::App(id) => self.own.get(id).or_else(|| self.names.get(id)?.iter().find_map(|n| self.pack.get(n))),
            // Files keep the icon of their kind. Shortcuts and programs are named like what they start.
            IconSource::Path(path) if !self.pack.is_empty() => {
                let starts = path.extension().is_some_and(|e| ["lnk", "exe", "url"].iter().any(|x| e.eq_ignore_ascii_case(x)));
                if starts { self.pack.get(&stem(path)) } else { None }
            }
            _ => None,
        };
        found.cloned().map(IconSource::Picture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_are_found_by_name_or_program() {
        let base = std::env::temp_dir().join(format!("monet pack {}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        ["Visual-Studio Code.png", "calc.ICO", "read me.txt"].iter().for_each(|f| std::fs::write(base.join(f), "").unwrap());
        let pack = read(&base);
        std::fs::remove_dir_all(&base).unwrap();
        assert_eq!(pack.len(), 2);
        let app = |id: &str, name: &str, target: Option<&str>| App { id: id.into(), name: name.into(), target: target.map(Into::into) };
        let apps = [app("1", "Visual Studio Code", None), app("2", "Rechner", Some(r"C:\x\Calc.exe")), app("3", "Other", None)];
        let own = BTreeMap::from([("3".to_owned(), PathBuf::from("mine.png"))]);
        let all = Replaced::new(pack, &own, &apps);
        let name = |s: IconSource| match all.of(&s) {
            Some(IconSource::Picture(p)) => p.file_name().unwrap().to_string_lossy().into_owned(),
            _ => String::new(),
        };
        let id = |i: &str| name(IconSource::App(i.into()));
        assert_eq!(
            (id("1"), id("2"), id("3"), id("4")),
            ("Visual-Studio Code.png".into(), "calc.ICO".into(), "mine.png".into(), String::new())
        );
        assert_eq!(name(IconSource::Path(r"C:\d\Visual Studio Code.lnk".into())), "Visual-Studio Code.png");
        assert_eq!(name(IconSource::Path(r"C:\d\calc.txt".into())), "");
    }
}
