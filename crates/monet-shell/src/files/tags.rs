//! Tags of files. Kept in a file of Monet and never in the files themselves, so that nothing of the user is changed.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use monet_platform::fileops::Moved;
use serde::{Deserialize, Serialize};

use crate::config::write_atomic;

const FILE: &str = "tags.toml";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Tag {
    name: String,
    #[serde(default)]
    files: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    tag: Vec<Tag>,
}

#[derive(Default)]
pub struct Tags {
    saved: Saved,
    /// Numbers of the tags of each path in small letters.
    by_path: HashMap<String, Vec<usize>>,
    /// The file is there and cannot be understood, so it is not written.
    broken: bool,
}

fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// `path` is `old` or lies in it: where it is after `old` became `new`.
pub fn follow(path: &Path, old: &Path, new: &Path) -> Option<PathBuf> {
    let (p, o) = (key(path), key(old));
    let rest = p.strip_prefix(&o)?;
    if rest.is_empty() {
        return Some(new.to_owned());
    }
    // As many parts as `old` has are replaced.
    rest.starts_with('\\').then(|| new.join(path.components().skip(old.components().count()).collect::<PathBuf>()))
}

/// The same for all of them, one after the other: something in a folder can move, and then the folder.
pub fn follow_all(path: &Path, moved: &[Moved]) -> Option<PathBuf> {
    moved.iter().fold(None, |now: Option<PathBuf>, m| follow(now.as_deref().unwrap_or(path), &m.from, &m.to).or(now))
}

pub fn is_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && name.chars().count() <= 40 && !name.contains(['\\', '/']) && !name.contains(char::is_control)
}

impl Tags {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(monet_recovery::state_dir().join(FILE));
        let mut tags = Self::default();
        match text.as_deref().map(toml::from_str) {
            Ok(Ok(saved)) => tags.saved = saved,
            Ok(Err(error)) => {
                monet_recovery::log(&format!("{FILE} is damaged and stays as it is: {error}"));
                tags.broken = true;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            // In use, or not even a text. Whatever is in it must not be written over.
            Err(error) => {
                monet_recovery::log(&format!("{FILE} cannot be read and stays as it is: {error}"));
                tags.broken = true;
            }
        }
        tags.sort();
        tags
    }

    fn sort(&mut self) {
        self.by_path.clear();
        for (i, tag) in self.saved.tag.iter().enumerate() {
            tag.files.iter().for_each(|f| self.by_path.entry(key(f)).or_default().push(i));
        }
    }

    /// Another window may have changed them meanwhile, so each change begins with what is on the disk.
    fn change(&mut self, change: impl FnOnce(&mut Vec<Tag>) -> bool) {
        let mut now = Self::load();
        if now.broken {
            return;
        }
        if change(&mut now.saved.tag) {
            now.sort();
            if let Err(error) = toml::to_string(&now.saved).map_err(std::io::Error::other).and_then(|t| write_atomic(FILE, &t)) {
                monet_recovery::log(&format!("could not save {FILE}: {error}"));
            }
        }
        *self = now;
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.saved.tag.iter().map(|t| &*t.name)
    }

    pub fn color(&self, name: &str) -> usize {
        self.saved.tag.iter().position(|t| t.name == name).unwrap_or(0)
    }

    pub fn of(&self, path: &Path) -> &[usize] {
        if self.by_path.is_empty() { &[] } else { self.by_path.get(&key(path)).map_or(&[], Vec::as_slice) }
    }

    pub fn has(&self, path: &Path, name: &str) -> bool {
        self.of(path).iter().any(|i| self.saved.tag[*i].name == name)
    }

    pub fn files(&self, name: &str) -> Vec<PathBuf> {
        self.saved.tag.iter().find(|t| t.name == name).map_or_else(Vec::new, |t| t.files.clone())
    }

    /// Makes the tag when it is new.
    pub fn set(&mut self, files: &[PathBuf], name: &str, on: bool) {
        self.change(|all| {
            let i = all.iter().position(|t| t.name == name).unwrap_or_else(|| {
                all.push(Tag { name: name.to_owned(), files: vec![] });
                all.len() - 1
            });
            let gone: Vec<String> = files.iter().map(|f| key(f)).collect();
            all[i].files.retain(|f| !gone.contains(&key(f)));
            if on {
                all[i].files.extend(files.iter().cloned());
            }
            true
        });
    }

    pub fn remove(&mut self, name: &str) {
        self.change(|all| {
            all.retain(|t| t.name != name);
            true
        });
    }

    /// Files that got another path keep their tags.
    pub fn moved(&mut self, moved: &[Moved]) {
        if self.by_path.is_empty() || moved.is_empty() {
            return;
        }
        self.change(|all| {
            let mut any = false;
            for file in all.iter_mut().flat_map(|t| &mut t.files) {
                if let Some(new) = follow_all(file, moved) {
                    (*file, any) = (new, true);
                }
            }
            any
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_follow_files_and_what_is_in_folders() {
        let f = |p: &str, o: &str, n: &str| follow(Path::new(p), Path::new(o), Path::new(n));
        assert_eq!(f(r"C:\a\B.txt", r"c:\A\b.txt", r"C:\x.txt"), Some(r"C:\x.txt".into()));
        assert_eq!(f(r"C:\a\b\c.txt", r"C:\a", r"D:\z"), Some(r"D:\z\b\c.txt".into()));
        assert_eq!((f(r"C:\ab\c", r"C:\a", r"D:\z"), f(r"C:\a", r"C:\a\b", r"D:\z")), (None, None));
        let m = |from: &str, to: &str| Moved { from: from.into(), to: to.into() };
        let both = [m(r"C:\a\a", r"C:\a\z"), m(r"C:\a", r"C:\z")];
        assert_eq!((follow_all(Path::new(r"C:\a\a"), &both), follow_all(Path::new(r"C:\b"), &both)), (Some(r"C:\z\z".into()), None));
        assert!(is_name(" to do ") && !is_name("  ") && !is_name(r"a\b"));
        let saved = Saved { tag: vec![Tag { name: "ä".into(), files: vec![r"C:\ß".into()] }] };
        assert_eq!(toml::from_str::<Saved>(&toml::to_string(&saved).unwrap()).unwrap(), saved);
    }
}
