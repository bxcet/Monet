//! What takes the room on a disk: a tree of folders with their sizes. Small things are put together, or a whole drive would take
//! hundreds of megabytes of memory.

use std::{
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

use crate::listing::read;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Node {
    pub name: String,
    pub size: u64,
    pub is_folder: bool,
    /// The largest first. What is missing to `size` is many small things.
    pub children: Vec<Node>,
}

/// How far it is. Read by the window while the disk is read.
#[derive(Default)]
pub struct Count {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    /// Folders that could not be read.
    pub unread: AtomicU64,
}

/// Smaller things are not kept one by one.
const SMALL: u64 = 1 << 20;
/// More nobody can tell apart in a picture.
const MOST: usize = 60;

/// Looks through a folder and everything below it. Links are not followed. Files that are only online take no room.
/// `None` when it was stopped.
pub fn scan(path: &Path, count: &Count, stop: &AtomicBool) -> Option<Node> {
    let mut node = Node { name: path.to_string_lossy().into_owned(), is_folder: true, ..Default::default() };
    let mut folders = vec![];
    let result = read(path, |e| {
        if e.is_folder() {
            if !e.is_link() {
                folders.push(e);
            }
        } else if !e.is_online_only() {
            count.files.fetch_add(1, Ordering::Relaxed);
            count.bytes.fetch_add(e.size, Ordering::Relaxed);
            node.size += e.size;
            if e.size >= SMALL {
                node.children.push(Node { name: e.text.into(), size: e.size, ..Default::default() });
            }
        }
        !stop.load(Ordering::Relaxed)
    });
    if stop.load(Ordering::Relaxed) {
        return None;
    }
    if result.is_err() {
        count.unread.fetch_add(1, Ordering::Relaxed);
    }
    for e in folders {
        let child = scan(&path.join(&e.name), count, stop)?;
        node.size += child.size;
        if child.size >= SMALL {
            node.children.push(Node { name: e.text.into(), ..child });
        }
    }
    node.children.sort_by_key(|c| std::cmp::Reverse(c.size));
    node.children.truncate(MOST);
    node.children.shrink_to_fit();
    Some(node)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_things_are_kept_and_small_ones_counted() {
        let base = std::env::temp_dir().join(format!("monet space {}", std::process::id()));
        std::fs::create_dir_all(base.join("a").join("b")).unwrap();
        let put = |p: std::path::PathBuf, size: u64| std::fs::File::create(p).unwrap().set_len(size).unwrap();
        put(base.join("a").join("b").join("large"), 3 * SMALL);
        put(base.join("a").join("small"), 10);
        put(base.join("middle"), 2 * SMALL);
        let (count, go) = (Count::default(), AtomicBool::new(false));
        let tree = scan(&base, &count, &go).unwrap();
        assert_eq!((tree.size, count.files.into_inner()), (5 * SMALL + 10, 3));
        let names: Vec<(&str, usize)> = tree.children.iter().map(|c| (&*c.name, c.children.len())).collect();
        assert_eq!(names, [("a", 1), ("middle", 0)]);
        assert_eq!(tree.children[0].size, 3 * SMALL + 10);
        assert_eq!(scan(&base, &Count::default(), &AtomicBool::new(true)), None);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
