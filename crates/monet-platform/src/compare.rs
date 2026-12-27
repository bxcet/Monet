//! Tells how two files or two folders differ. Only reads.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufReader, Read},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use crate::listing::{Entry, read};

/// Larger files are compared byte by byte only.
const TEXT: u64 = 4 << 20;
/// With more differences than this nobody reads them one by one, and finding them takes long.
const FAR: usize = 3000;
/// Lines of a list of files.
const MOST: usize = 20_000;

/// A line in both, in one of them, or another one in each.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Number and text on the left.
    pub left: Option<(usize, String)>,
    pub right: Option<(usize, String)>,
    pub same: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    OnlyLeft,
    OnlyRight,
    Different,
    /// Could not be read, or is only online.
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Result {
    /// Not one byte differs.
    Same,
    /// The words are the same, and the bytes are not: line endings, or how letters are written.
    SameWords,
    Text(Vec<Row>),
    /// Where the first byte differs.
    Bytes {
        at: u64,
    },
    Folders {
        differ: Vec<(String, How)>,
        same: u64,
        capped: bool,
    },
    Failed(String),
}

/// The text in these bytes, if it is one, for showing it.
pub fn text_of(bytes: &[u8]) -> Option<String> {
    // Tabs are as wide as the font wants, which is too much.
    Some(decode(bytes)?.replace('\t', "    "))
}

fn decode(bytes: &[u8]) -> Option<String> {
    let wide =
        |from: fn([u8; 2]) -> u16| String::from_utf16_lossy(&bytes[2..].as_chunks::<2>().0.iter().map(|b| from(*b)).collect::<Vec<_>>());
    let text = match bytes {
        [] => return None,
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ if bytes.iter().any(|b| *b < 32 && !matches!(b, b'\t' | b'\r' | b'\n' | 0x0C | 0x1B)) => return None,
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => text.trim_start_matches('\u{feff}').to_owned(),
            // Only cut off in the middle of a letter. Without other such letters it is rather an old text that ends with one.
            Err(e) if e.error_len().is_none() && !bytes[..e.valid_up_to()].is_ascii() => String::from_utf8_lossy(bytes).into_owned(),
            // From before Unicode. Each byte is a letter, so that different bytes stay different.
            Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
        },
    };
    Some(text.replace("\r\n", "\n"))
}

/// Compares two files or two folders. `None` when it was stopped.
pub fn compare(a: &Path, b: &Path, stop: &AtomicBool) -> Option<Result> {
    let infos = std::fs::metadata(a).and_then(|a| Ok((a, std::fs::metadata(b)?)));
    let (x, y) = match infos {
        Ok(both) => both,
        Err(e) => return Some(Result::Failed(e.to_string())),
    };
    if x.is_dir() != y.is_dir() {
        return Some(Result::Failed("One is a folder and the other a file".into()));
    }
    if x.is_dir() {
        return folders(a, b, stop);
    }
    // Reading one of these would download it.
    if [&x, &y].iter().any(|i| is_away(i)) {
        return Some(Result::Failed("One of them is only online".into()));
    }
    let at = match first_difference(a, b, stop) {
        Ok(Some(None)) => return Some(Result::Same),
        Ok(Some(Some(at))) => at,
        Ok(None) => return None,
        Err(e) => return Some(Result::Failed(e.to_string())),
    };
    if x.len() > TEXT || y.len() > TEXT {
        return Some(Result::Bytes { at });
    }
    let words = |p: &Path, len: u64| if len == 0 { Some(String::new()) } else { decode(&std::fs::read(p).ok()?) };
    let (Some(left), Some(right)) = (words(a, x.len()), words(b, y.len())) else { return Some(Result::Bytes { at }) };
    if left == right {
        // Letters that nobody can read look the same, whatever they are.
        return Some(if left.contains('\u{fffd}') { Result::Bytes { at } } else { Result::SameWords });
    }
    let (left, right): (Vec<&str>, Vec<&str>) = (left.lines().collect(), right.lines().collect());
    // Only one of them ends with an empty line.
    if left == right {
        return Some(Result::SameWords);
    }
    Some(Result::Text(rows(&left, &right)))
}

fn is_away(info: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // Offline, recall on open, recall on data access.
    info.file_attributes() & 0x0044_1000 != 0
}

/// `None` when stopped, otherwise where they differ first, if they do.
fn first_difference(a: &Path, b: &Path, stop: &AtomicBool) -> io::Result<Option<Option<u64>>> {
    const PART: usize = 256 * 1024;
    let open = |p| File::open(p).map(|f| BufReader::with_capacity(0, f));
    let (mut a, mut b) = (open(a)?, open(b)?);
    let (mut x, mut y) = (vec![], vec![]);
    let mut done = 0;
    loop {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        x.clear();
        y.clear();
        a.by_ref().take(PART as u64).read_to_end(&mut x)?;
        b.by_ref().take(PART as u64).read_to_end(&mut y)?;
        if x != y {
            let same = x.iter().zip(&y).take_while(|(p, q)| p == q).count();
            return Ok(Some(Some(done + same as u64)));
        }
        if x.is_empty() {
            return Ok(Some(None));
        }
        done += x.len() as u64;
    }
}

fn folders(a: &Path, b: &Path, stop: &AtomicBool) -> Option<Result> {
    let (mut differ, mut same) = (vec![], 0);
    let mut waiting = vec![PathBuf::new()];
    while let Some(way) = waiting.pop() {
        let list = |base: &Path| {
            let mut all = BTreeMap::<String, Entry>::new();
            let ok = read(&base.join(&way), |e| {
                all.insert(e.text.to_lowercase(), e);
                !stop.load(Ordering::Relaxed)
            });
            ok.is_ok().then_some(all)
        };
        let (left, right) = (list(a), list(b));
        if stop.load(Ordering::Relaxed) {
            return None;
        }
        let shown = |e: &Entry| way.join(&e.name).to_string_lossy().into_owned();
        let (Some(left), Some(mut right)) = (left, right) else {
            differ.push((way.to_string_lossy().into_owned(), How::Unknown));
            continue;
        };
        let mut inside = vec![];
        for (key, x) in left {
            let Some(y) = right.remove(&key) else {
                differ.push((shown(&x), How::OnlyLeft));
                continue;
            };
            if x.is_link() || y.is_link() {
                differ.push((shown(&x), How::Unknown));
            } else if x.is_folder() && y.is_folder() {
                inside.push(way.join(&x.name));
            } else if x.is_folder() != y.is_folder() || x.size != y.size {
                differ.push((shown(&x), How::Different));
            } else if x.is_online_only() || y.is_online_only() {
                differ.push((shown(&x), How::Unknown));
            } else {
                // The same size says nothing about what is in them.
                match first_difference(&a.join(&way).join(&x.name), &b.join(&way).join(&y.name), stop) {
                    Ok(None) => return None,
                    Ok(Some(None)) => same += 1,
                    Ok(Some(Some(_))) => differ.push((shown(&x), How::Different)),
                    Err(_) => differ.push((shown(&x), How::Unknown)),
                }
            }
        }
        differ.extend(right.values().map(|y| (shown(y), How::OnlyRight)));
        waiting.extend(inside);
        if differ.len() > MOST {
            break;
        }
    }
    let capped = differ.len() > MOST;
    differ.sort();
    Some(if differ.is_empty() { Result::Same } else { Result::Folders { differ, same, capped } })
}

impl PartialOrd for How {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for How {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (*self as u8).cmp(&(*other as u8))
    }
}

/// Puts both texts side by side. Lines that were changed stand beside each other.
fn rows(a: &[&str], b: &[&str]) -> Vec<Row> {
    let head = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (inner_a, inner_b) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let line = |all: &[&str], i: usize| Some((i + 1, all[i].to_owned()));
    let mut out: Vec<Row> = (0..head).map(|i| Row { left: line(a, i), right: line(b, i), same: true }).collect();
    let (mut i, mut j) = (head, head);
    let change = |out: &mut Vec<Row>, i: &mut usize, j: &mut usize, to: (usize, usize)| {
        while *i < to.0 || *j < to.1 {
            let left = if *i < to.0 { line(a, *i) } else { None };
            let right = if *j < to.1 { line(b, *j) } else { None };
            (*i, *j) = (*i + usize::from(left.is_some()), *j + usize::from(right.is_some()));
            out.push(Row { left, right, same: false });
        }
    };
    for (x, y) in common(inner_a, inner_b) {
        change(&mut out, &mut i, &mut j, (head + x, head + y));
        out.push(Row { left: line(a, i), right: line(b, j), same: true });
        (i, j) = (i + 1, j + 1);
    }
    change(&mut out, &mut i, &mut j, (a.len() - tail, b.len() - tail));
    out.extend((0..tail).map(|k| Row { left: line(a, i + k), right: line(b, j + k), same: true }));
    out
}

/// Pairs of equal lines in order, as many as possible (Myers, "An O(ND) Difference Algorithm"). None when there is too much to find.
fn common(a: &[&str], b: &[&str]) -> Vec<(usize, usize)> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let most = ((n + m) as usize).min(FAR) as isize;
    let at = |k: isize| (k + most + 1) as usize;
    let mut far = vec![0isize; 2 * most as usize + 3];
    let mut steps: Vec<Vec<isize>> = vec![];
    'found: {
        for d in 0..=most {
            // Only the part that this step can change.
            steps.push(far[at(-d - 1).min(at(-d))..=at(d + 1).max(at(d))].to_vec());
            for k in (-d..=d).step_by(2) {
                let down = k == -d || k != d && far[at(k - 1)] < far[at(k + 1)];
                let mut x = if down { far[at(k + 1)] } else { far[at(k - 1)] + 1 };
                while x < n && x - k < m && a[x as usize] == b[(x - k) as usize] {
                    x += 1;
                }
                far[at(k)] = x;
                if x >= n && x - k >= m {
                    break 'found;
                }
            }
        }
        return vec![];
    }
    // Back from the end, one step after the other.
    let (mut x, mut y, mut out) = (n, m, vec![]);
    for (d, far) in steps.iter().enumerate().rev() {
        let d = d as isize;
        let at = |k: isize| (k + d + 1) as usize;
        let k = x - y;
        let down = k == -d || k != d && far[at(k - 1)] < far[at(k + 1)];
        let before = if down { k + 1 } else { k - 1 };
        let (px, start) = if d == 0 { (0, 0) } else { (far[at(before)], if down { far[at(before)] } else { far[at(before)] + 1 }) };
        while x > start && y > 0 {
            (x, y) = (x - 1, y - 1);
            out.push((x as usize, y as usize));
        }
        if d > 0 {
            (x, y) = (px, px - before);
        }
    }
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(a: &str, b: &str) -> String {
        let split = |t: &str| t.chars().map(String::from).collect::<Vec<_>>();
        let (a, b) = (split(a), split(b));
        let refs = |v: &'_ [String]| v.iter().map(String::as_str).map(str::to_owned).collect::<Vec<_>>();
        let (a, b) = (refs(&a), refs(&b));
        let rows = rows(&a.iter().map(String::as_str).collect::<Vec<_>>(), &b.iter().map(String::as_str).collect::<Vec<_>>());
        let word = |s: &Option<(usize, String)>| s.as_ref().map_or("-".into(), |l| l.1.clone());
        rows.iter().map(|r| if r.same { word(&r.left) } else { format!("[{}{}]", word(&r.left), word(&r.right)) }).collect()
    }

    #[test]
    fn lines_side_by_side() {
        assert_eq!(show("abc", "abc"), "abc");
        assert_eq!(show("abcd", "axcd"), "a[bx]cd");
        assert_eq!(show("abc", "abxc"), "ab[-x]c");
        assert_eq!(show("", "ab"), "[-a][-b]");
        assert_eq!(show("ab", ""), "[a-][b-]");
        // The example of the paper: four lines stay.
        let split = |t: &'static str| t.split("").filter(|s| !s.is_empty()).collect::<Vec<_>>();
        assert_eq!(common(&split("abcabba"), &split("cbabac")).len(), 4);
    }

    #[test]
    fn what_is_a_text() {
        assert_eq!(text_of(b"a\r\n\tb").as_deref(), Some("a\n    b"));
        assert_eq!(text_of(&[0xFF, 0xFE, 0x61, 0, 0xE4, 0]).as_deref(), Some("aä"));
        assert_eq!(text_of("\u{feff}ü".as_bytes()).as_deref(), Some("ü"));
        assert_eq!((text_of(b""), text_of(b"MZ\0\x01")), (None, None));
        assert_eq!((text_of(b"prix \xE9!").as_deref(), text_of(b"\xC3\xBC\xC3").as_deref()), (Some("prix é!"), Some("ü\u{fffd}")));
    }

    #[test]
    fn small_differences_are_not_overlooked() {
        let base = std::env::temp_dir().join(format!("monet small differences {}", std::process::id()));
        std::fs::create_dir_all(&base).unwrap();
        let of = |a: &[u8], b: &[u8]| {
            std::fs::write(base.join("a"), a).unwrap();
            std::fs::write(base.join("b"), b).unwrap();
            compare(&base.join("a"), &base.join("b"), &AtomicBool::new(false)).unwrap()
        };
        for (a, b) in [(&b"prix \xE9"[..], &b"prix \xE8"[..]), (b"\ta", b"    a"), (b"a", b"b")] {
            assert!(matches!(of(a, b), Result::Text(rows) if rows.iter().any(|r| !r.same)), "{a:?}");
        }
        assert_eq!((of(b"a\n", b"a"), of(b"a\r\n", b"a\n")), (Result::SameWords, Result::SameWords));
        assert_eq!(of(b"\xC3\xBC\xC3", b"\xC3\xBC\xC2"), Result::Bytes { at: 2 });
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Whatever is in them, both texts can be read again from the rows, and equal rows are equal.
    #[test]
    fn nothing_gets_lost() {
        let mut seed = 7u32;
        let mut next = |most: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) % most
        };
        for _ in 0..400 {
            let mut make = || (0..next(14)).map(|_| ["a", "b", "c"][next(3) as usize]).collect::<Vec<_>>();
            let (a, b) = (make(), make());
            let rows = rows(&a, &b);
            let side = |f: fn(&Row) -> &Option<(usize, String)>| rows.iter().filter_map(|r| f(r).clone()).collect::<Vec<_>>();
            let numbered = |v: &[&str]| v.iter().enumerate().map(|(i, s)| (i + 1, (*s).to_owned())).collect::<Vec<_>>();
            assert_eq!((side(|r| &r.left), side(|r| &r.right)), (numbered(&a), numbered(&b)));
            assert!(rows.iter().filter(|r| r.same).all(|r| r.left.as_ref().unwrap().1 == r.right.as_ref().unwrap().1));
        }
    }

    #[test]
    fn files_and_folders() {
        let base = std::env::temp_dir().join(format!("monet compare {}", std::process::id()));
        let (a, b) = (base.join("a"), base.join("b"));
        for f in [&a, &b] {
            std::fs::create_dir_all(f.join("sub")).unwrap();
            std::fs::write(f.join("equal"), "1").unwrap();
        }
        std::fs::write(a.join("sub").join("x"), "one").unwrap();
        std::fs::write(b.join("sub").join("X"), "two").unwrap();
        std::fs::write(a.join("left"), "").unwrap();
        std::fs::write(b.join("right"), "a\r\nb").unwrap();
        std::fs::write(b.join("unix"), "a\nb").unwrap();
        std::fs::write(b.join("bytes"), [0, 1, 2]).unwrap();
        std::fs::write(b.join("bytes 2"), [0, 1, 3]).unwrap();
        let go = AtomicBool::new(false);
        let cmp = |x: PathBuf, y: PathBuf| compare(&x, &y, &go).unwrap();
        assert_eq!(cmp(a.join("equal"), b.join("equal")), Result::Same);
        assert_eq!(cmp(b.join("right"), b.join("unix")), Result::SameWords);
        assert_eq!(cmp(b.join("bytes"), b.join("bytes 2")), Result::Bytes { at: 2 });
        assert!(matches!(cmp(a.join("left"), b.join("unix")), Result::Text(rows) if rows.len() == 2));
        assert!(matches!(cmp(a.clone(), b.join("unix")), Result::Failed(_)) && matches!(cmp(a.join("no"), b.clone()), Result::Failed(_)));
        std::fs::remove_file(b.join("bytes")).unwrap();
        std::fs::remove_file(b.join("bytes 2")).unwrap();
        std::fs::remove_file(b.join("unix")).unwrap();
        let differ = vec![("left".into(), How::OnlyLeft), ("right".into(), How::OnlyRight), (r"sub\x".into(), How::Different)];
        assert_eq!(cmp(a.clone(), b.clone()), Result::Folders { differ, same: 1, capped: false });
        assert_eq!(compare(&a, &b, &AtomicBool::new(true)), None);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
