//! What the displays showed before Monet, and what Monet gave them since.
//!
//! The wallpaper of the user must never be lost. So the pictures are copied, because the original can be deleted or be the cache
//! of Windows that the next wallpaper overwrites. And whatever a display shows that Monet did not set is a choice of the user, made
//! in Windows, by another program or while Monet was closed. It is left alone.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use monet_platform::desktop::{self, Fit, Look, Saved};
use serde::{Deserialize, Serialize};

use crate::config::write_atomic;

const FILE: &str = "wallpaper-before.toml";
/// Folder for the copies.
const COPIES: &str = "wallpaper-before";
/// Folder for the pictures that Monet makes.
const MADE: &str = "wallpaper";

/// Changes of the wallpaper and looks at it follow each other, or one would see the other half done.
static BUSY: Mutex<()> = Mutex::new(());

fn alone() -> MutexGuard<'static, ()> {
    BUSY.lock().unwrap_or_else(|e| e.into_inner())
}

/// Each display, by its name in Windows, and what it shows.
pub type Looks = Vec<(String, Look)>;

pub enum Fail {
    /// Somebody else has changed the wallpaper since Monet did.
    Elsewhere,
    Other(String),
}

impl From<String> for Fail {
    fn from(error: String) -> Self {
        Self::Other(error)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Note {
    before: Saved,
    /// Original and copy.
    copies: Vec<(PathBuf, PathBuf)>,
    /// All that a display can show because of Monet. More than one while it changes.
    given: Looks,
}

fn path(name: &str) -> PathBuf {
    monet_recovery::state_dir().join(name)
}

/// The folder for the pictures that Monet makes.
pub fn made_folder() -> PathBuf {
    path(MADE)
}

/// Names that Monet gives: 16 hexadecimal digits, for generated ones also the colour.
pub fn is_made(file: &Path) -> bool {
    let Some(name) = file.file_name().and_then(|n| n.to_str()?.strip_suffix(".png")) else { return false };
    let (number, color) = name.split_once('-').unwrap_or((name, "000000"));
    let digits = |text: &str, count: usize| text.len() == count && text.bytes().all(|b| b.is_ascii_hexdigit());
    digits(number, 16) && digits(color, 6)
}

impl Note {
    fn load() -> Result<Option<Self>, String> {
        match fs::read_to_string(path(FILE)) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
            Ok(text) => toml::from_str(&text).map(Some).map_err(|e| format!("{FILE} is damaged: {}", e.message())),
        }
    }

    fn save(&self) -> Result<(), String> {
        let text = toml::to_string(self).map_err(|e| e.to_string())?;
        write_atomic(FILE, &text).map_err(|e| format!("the old wallpaper could not be noted: {e}"))
    }

    /// A display shows this because of Monet, or because Windows gave a new display what the others have.
    fn is_ours(&self, look: &Look) -> bool {
        self.given.iter().any(|g| g.1 == *look)
    }

    /// Whether a display shows something that somebody else has set since.
    fn is_changed(&self, now: &Saved) -> bool {
        // What a display without a name shows cannot be told while there are others.
        let sure = |id: &str| !id.is_empty() || now.looks.len() == 1;
        let known = |id: &str| self.given.iter().any(|g| g.0 == id);
        now.looks.iter().any(|(id, look)| sure(id) && known(id) && !self.is_ours(look))
    }

    /// Notes displays that were not there before.
    fn add(&mut self, now: &Saved) {
        for (id, look) in &now.looks {
            if self.before.looks.iter().any(|l| l.0 == *id) {
                continue;
            }
            // Of a display that came later and shows what Monet gave to the others, nobody knows what it had.
            let first = self.before.looks.first().map(|l| l.1.clone());
            let look = if self.is_ours(look) { first.unwrap_or_else(|| look.clone()) } else { look.clone() };
            self.keep(&look);
            self.before.looks.push((id.clone(), look));
        }
    }

    /// Copies a picture. Without a copy the path is still noted, which is better than nothing.
    fn keep(&mut self, look: &Look) {
        let Look::Picture(original) = look else { return };
        if self.copies.iter().any(|c| c.0 == *original) {
            return;
        }
        // Windows shows a picture that is gone from this file of its own.
        let cache = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Themes\TranscodedWallpaper"));
        let bytes = fs::read(original).ok().or_else(|| fs::read(cache?).ok());
        let Some(bytes) = bytes else { return monet_recovery::log("the old wallpaper could not be copied, only its path is noted") };
        let copy = path(COPIES).join(format!("{}.{}", self.copies.len(), extension_of(&bytes)));
        match fs::create_dir_all(path(COPIES)).and_then(|()| fs::write(&copy, bytes)) {
            Ok(()) => self.copies.push((original.clone(), copy)),
            Err(error) => monet_recovery::log(&format!("the old wallpaper could not be copied: {error}")),
        }
    }

    /// The file to show for a noted look: the original while it is the same as then, the copy otherwise.
    fn original(&self, look: &Look) -> Look {
        let Look::Picture(original) = look else { return look.clone() };
        let copy = self.copies.iter().find(|c| c.0 == *original).map(|c| &c.1).filter(|c| c.is_file());
        match copy {
            Some(copy) if fs::read(original).ok() != fs::read(copy).ok() => Look::Picture(copy.clone()),
            None if !original.is_file() => Look::Plain(self.before.color),
            _ => look.clone(),
        }
    }

    /// What to set to undo all that Monet did, and what is left for displays that are not connected.
    fn undo(&self, now: &Saved) -> (Looks, Looks) {
        let shows = |id: &str| now.looks.iter().find(|l| l.0 == id).map(|l| &l.1);
        let (mut back, mut later) = (vec![], vec![]);
        for (id, look) in &self.before.looks {
            match shows(id) {
                Some(shown) if self.is_ours(shown) => back.push((id.clone(), look.clone())),
                // A choice of the user.
                Some(_) => {}
                // One without a name has got it by now.
                None if id.is_empty() => {}
                None => later.push((id.clone(), look.clone())),
            }
        }
        if let Some((_, first)) = self.before.looks.first() {
            let new = now.looks.iter().filter(|(id, look)| self.is_ours(look) && !self.before.looks.iter().any(|l| l.0 == *id));
            back.extend(new.map(|(id, _)| (id.clone(), first.clone())));
        }
        (back, later)
    }
}

/// Windows goes by the ending of a name.
fn extension_of(bytes: &[u8]) -> &'static str {
    match bytes {
        [0xff, 0xd8, ..] => "jpg",
        [b'B', b'M', ..] => "bmp",
        [b'G', b'I', b'F', ..] => "gif",
        [b'I', b'I', ..] | [b'M', b'M', ..] => "tif",
        _ => "png",
    }
}

fn read() -> Result<Saved, String> {
    desktop::save().map_err(|e| format!("Windows does not say which wallpaper it shows: {}", e.message().trim()))
}

/// Shows these looks, after everything is noted that is needed to undo it.
pub fn give(looks: &[(String, Look)], fit: Fit) -> Result<(), Fail> {
    let _alone = alone();
    let now = read()?;
    let first = Note { before: Saved { looks: vec![], ..now.clone() }, copies: vec![], given: vec![] };
    let mut note = Note::load()?.unwrap_or(first);
    if note.is_changed(&now) {
        return Err(Fail::Elsewhere);
    }
    note.add(&now);
    // Before the change, so that a crash in between leaves nothing that looks like a choice of the user.
    note.given.extend(looks.iter().cloned());
    note.save()?;
    desktop::show(looks, fit, now.color).map_err(|e| e.message().trim().to_owned())?;
    note.given = looks.to_vec();
    note.save()?;
    clean(|file| looks.iter().any(|l| l.1 == Look::Picture(file.to_owned())));
    Ok(())
}

/// Whether somebody else has changed the wallpaper since Monet did.
pub fn is_changed_elsewhere() -> bool {
    let _alone = alone();
    let (Ok(Some(note)), Ok(now)) = (Note::load(), read()) else { return false };
    note.is_changed(&now)
}

/// Brings back what was there before Monet, wherever a display still shows what Monet gave it.
pub fn give_back() -> Result<(), String> {
    let _alone = alone();
    let Some(mut note) = Note::load()? else { return Ok(()) };
    let now = read()?;
    let untouched = !note.is_changed(&now);
    let (back, later) = note.undo(&now);
    let back: Looks = back.into_iter().map(|(id, look)| (id, note.original(&look))).collect();
    if !back.is_empty() {
        // How pictures fill and the colour behind them count for all displays together.
        let (fit, color) = if untouched { (note.before.fit, note.before.color) } else { (now.fit, now.color) };
        desktop::show(&back, fit, color).map_err(|e| e.message().trim().to_owned())?;
        if untouched {
            desktop::start_slideshow(&note.before).map_err(|e| e.message().trim().to_owned())?;
        }
    }
    if !later.is_empty() {
        note.before.looks = later;
        return note.save();
    }
    // Windows may show a copy from now on, which then has to stay.
    for (_, copy) in note.copies.iter().filter(|c| !back.iter().any(|b| b.1 == Look::Picture(c.1.clone()))) {
        let _ = fs::remove_file(copy);
    }
    let _ = fs::remove_file(path(FILE));
    clean(|_| false);
    // Only when they are empty.
    let _ = fs::remove_dir(path(COPIES));
    let _ = fs::remove_dir(made_folder());
    Ok(())
}

/// Whether there is something to bring back.
pub fn exists() -> bool {
    path(FILE).exists()
}

/// Deletes what Monet made and nobody needs any more. Other files in that folder are not touched.
fn clean(is_needed: impl Fn(&Path) -> bool) {
    for file in fs::read_dir(made_folder()).into_iter().flatten().flatten().map(|e| e.path()) {
        if is_made(&file) && !is_needed(&file) {
            let _ = fs::remove_file(file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(name: &str) -> Look {
        Look::Picture(format!(r"C:\nowhere\{name}.jpg").into())
    }

    fn saved(looks: &[(&str, Look)]) -> Saved {
        let looks = looks.iter().map(|(id, look)| ((*id).to_owned(), look.clone())).collect();
        Saved { fit: Fit::Fit, color: 7, slideshow: vec![], shuffle: false, slide_ms: 0, looks }
    }

    fn note(before: &[(&str, Look)], given: &[(&str, Look)]) -> Note {
        Note { before: saved(before), copies: vec![], given: saved(given).looks }
    }

    #[test]
    fn a_choice_of_the_user_is_recognised() {
        let n = note(&[("a", picture("old"))], &[("a", picture("ours")), ("b", picture("ours 2"))]);
        assert!(!n.is_changed(&saved(&[("a", picture("ours")), ("b", picture("ours 2"))])));
        assert!(n.is_changed(&saved(&[("a", picture("ours")), ("b", picture("new"))])));
        assert!(n.is_changed(&saved(&[("a", Look::Plain(1))])));
        // Of a display that Monet has not given anything, nothing can be said.
        assert!(!n.is_changed(&saved(&[("c", picture("other"))])));
        // Between two pictures of Monet, for example after a crash.
        let n = note(&[("a", picture("old"))], &[("a", picture("one")), ("a", picture("two"))]);
        assert!(!n.is_changed(&saved(&[("a", picture("two"))])) && !n.is_changed(&saved(&[("a", picture("one"))])));
        // Another plain colour is a choice as well.
        let n = note(&[("", picture("old"))], &[("", Look::Plain(3))]);
        assert!(!n.is_changed(&saved(&[("", Look::Plain(3))])) && n.is_changed(&saved(&[("", Look::Plain(4))])));
        assert!(!n.is_changed(&saved(&[("", Look::Plain(4)), ("a", picture("x"))])), "nobody can tell what one without a name shows");
    }

    #[test]
    fn everything_comes_back_where_nobody_else_was() {
        let old = [("a", picture("old a")), ("b", picture("old b")), ("c", picture("old c"))];
        let ours = [("a", picture("ours")), ("b", picture("ours")), ("c", picture("ours"))];
        let n = note(&old, &ours);
        assert_eq!(n.undo(&saved(&ours)), (saved(&old).looks, vec![]));
        // The user has changed b, and c is not connected.
        let (back, later) = n.undo(&saved(&[("a", picture("ours")), ("b", picture("new"))]));
        assert_eq!((back, later), (saved(&old[..1]).looks, saved(&old[2..]).looks));
        // Monitor off: the display has no name, then another one that was never noted.
        let n = note(&[("", picture("old"))], &[("", picture("ours"))]);
        assert_eq!(n.undo(&saved(&[("a", picture("ours"))])), (saved(&[("a", picture("old"))]).looks, vec![]));
    }

    #[test]
    fn displays_that_come_later_are_noted() {
        let mut n = note(&[("a", picture("old"))], &[("a", picture("ours"))]);
        n.add(&saved(&[("a", picture("ours")), ("b", picture("ours")), ("c", picture("own"))]));
        assert_eq!(n.before, saved(&[("a", picture("old")), ("b", picture("old")), ("c", picture("own"))]));
    }

    #[test]
    fn the_copy_is_used_when_the_original_is_not_the_same_any_more() {
        let base = std::env::temp_dir().join(format!("monet note {}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let (original, copy) = (base.join("a.jpg"), base.join("0.jpg"));
        fs::write(&original, "picture").unwrap();
        fs::write(&copy, "picture").unwrap();
        let look = Look::Picture(original.clone());
        let mut n = note(&[], &[]);
        n.copies = vec![(original.clone(), copy.clone())];
        assert_eq!(n.original(&look), look);
        fs::write(&original, "another").unwrap();
        assert_eq!(n.original(&look), Look::Picture(copy.clone()));
        fs::remove_file(&original).unwrap();
        assert_eq!(n.original(&look), Look::Picture(copy));
        n.copies.clear();
        assert_eq!(n.original(&look), Look::Plain(7));
        fs::remove_dir_all(base).unwrap();
        // The file keeps everything.
        let n = note(&[("", Look::Plain(3)), (r"\\?\DISPLAY#X", picture("old"))], &[("", picture("ours"))]);
        assert_eq!(toml::from_str::<Note>(&toml::to_string(&n).unwrap()).unwrap(), n);
    }

    #[test]
    fn only_names_of_monet_are_deleted() {
        for made in ["0123456789abcdef.png", "0123456789abcdef-0b84a5.png"] {
            assert!(is_made(Path::new(made)));
        }
        for other in
            ["holiday.png", "0123456789abcdef.jpg", "0123456789abcde.png", "0123456789abcdef-red.png", "0123456789abcdeg.png", "-.png"]
        {
            assert!(!is_made(Path::new(other)), "{other}");
        }
    }
}
