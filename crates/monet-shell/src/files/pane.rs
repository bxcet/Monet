//! One folder view: where it is, what is selected, and how keys and clicks change that. Draws nothing.

use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use monet_platform::{
    Wake,
    fileops::name_problem,
    listing::{Entry, Lister, Listing, Order, SortBy},
    lists,
};
use monet_ui::{Point, Rect};

/// The name field in a row.
pub struct Rename {
    pub name: OsString,
    pub text: String,
    /// It has the focus from the next frame on.
    pub begins: bool,
}

impl Rename {
    pub fn problem(&self) -> Option<&'static str> {
        name_problem(&self.text)
    }
}

/// A frame drawn with the mouse, in the coordinates of the content.
pub struct Band {
    pub from: Point,
    pub to: Point,
    /// What was selected before, when Control is held.
    pub kept: HashSet<OsString>,
}

pub struct Pane {
    pub id: u64,
    /// Empty for the start page.
    pub path: PathBuf,
    /// A second folder that is shown together with it.
    pub also: Option<PathBuf>,
    lister: Lister,
    /// How the user sorts folders. The lists of the shell begin with the newest instead.
    usual: (SortBy, bool),
    pub listing: Listing,
    pub back: Vec<PathBuf>,
    pub forward: Vec<PathBuf>,
    pub selected: HashSet<OsString>,
    /// Where a selection with Shift begins.
    anchor: Option<OsString>,
    pub cursor: Option<OsString>,
    /// The one with the ring of the keyboard.
    focused: Option<OsString>,
    pub rename: Option<Rename>,
    pub band: Option<Band>,
    /// To be selected as soon as they are there: what was pasted, or the folder one came from.
    wish: Vec<OsString>,
    /// The first of them gets the name field.
    rename_wish: bool,
    /// Counts what the user did to the selection, so that work that ends later does not change it under their hand.
    pub touched: u64,
    /// The view has to show the cursor.
    pub reveal: bool,
    /// Entries in a row, and rows that fit, as drawn last.
    pub columns: usize,
    /// All in one line, so that the arrows to the sides go on.
    pub strip: bool,
    pub page: usize,
    last_click: Option<(OsString, Instant)>,
    typed: (String, Option<Instant>),
}

/// What a click asked for beyond the selection.
#[derive(Debug, PartialEq)]
pub enum Clicked {
    Selected,
    Open(usize),
}

impl Pane {
    pub fn new(id: u64, path: PathBuf, order: Order, wake: Wake) -> Self {
        let mut lister = Lister::new(wake);
        let usual = (order.by, order.descending);
        lister.set_order(order);
        let mut pane = Self {
            id,
            path: PathBuf::new(),
            also: None,
            lister,
            usual,
            listing: Listing::default(),
            back: vec![],
            forward: vec![],
            selected: HashSet::new(),
            anchor: None,
            cursor: None,
            focused: None,
            rename: None,
            band: None,
            wish: vec![],
            rename_wish: false,
            touched: 0,
            reveal: false,
            columns: 1,
            strip: false,
            page: 10,
            last_click: None,
            typed: Default::default(),
        };
        pane.show(path);
        pane
    }

    pub fn is_bin(&self) -> bool {
        lists::is_bin(&self.path)
    }

    /// The Recycle Bin or the recent files, which are no folder: nothing can be put there.
    pub fn is_list(&self) -> bool {
        self.is_bin() || lists::is_recent(&self.path) || lists::tag_of(&self.path).is_some()
    }

    /// What the date of an entry means here.
    pub fn date_label(&self) -> &'static str {
        match () {
            () if self.is_bin() => "Deleted",
            () if lists::is_recent(&self.path) => "Used",
            () => "Changed",
        }
    }

    pub fn is_home(&self) -> bool {
        self.path.as_os_str().is_empty()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.listing.entries
    }

    pub fn order(&self) -> &Order {
        self.lister.order()
    }

    pub fn set_order(&mut self, order: Order) {
        // What was measured belongs to the folder and not to the way it is sorted.
        let now = self.lister.order();
        let mut order = Order { sizes: now.sizes.clone(), only: now.only.clone(), ..order };
        if self.is_list() {
            // Somebody clicked a column, or changed something else.
            let same = self.usual == (order.by, order.descending);
            (order.by, order.descending) = if same { (now.by, now.descending) } else { (order.by, order.descending) };
            order.deep = false;
        }
        self.usual = if self.is_list() { self.usual } else { (order.by, order.descending) };
        self.lister.set_order(order);
    }

    /// The files of a list that is no folder, such as those with a tag.
    pub fn set_files(&mut self, files: Vec<PathBuf>) {
        if self.lister.order().only.as_deref() != Some(&files) {
            let order = Order { only: Some(std::sync::Arc::new(files)), ..self.lister.order().clone() };
            self.lister.set_order(order);
        }
    }

    /// The size of a folder in this one is known now, or not any more.
    pub fn measured(&mut self, sizes: Vec<(OsString, u64)>) {
        let mut order = self.lister.order().clone();
        if sizes.is_empty() {
            order.sizes = Default::default();
        } else {
            std::sync::Arc::make_mut(&mut order.sizes).extend(sizes);
        }
        self.lister.set_order(order);
    }

    pub fn refresh(&self) {
        self.lister.refresh();
    }

    fn touch(&mut self) {
        self.touched += 1;
        self.wish.clear();
        self.rename_wish = false;
    }

    fn show(&mut self, path: PathBuf) {
        // A filter belongs to the folder it was typed in.
        let mut order = Order { filter: String::new(), sizes: Default::default(), ..self.lister.order().clone() };
        self.path = path;
        (order.by, order.descending) =
            if self.is_list() && lists::tag_of(&self.path).is_none() { (SortBy::Modified, true) } else { self.usual };
        order.only = None;
        self.lister.set_order(order);
        if self.is_home() {
            self.listing = Listing { done: true, version: self.listing.version, ..Default::default() };
        } else {
            self.lister.open_both(&self.path, self.also.as_deref());
            self.listing = self.lister.listing();
        }
        self.selected.clear();
        (self.anchor, self.cursor, self.rename, self.band, self.last_click) = (None, None, None, None, None);
        self.touch();
        self.typed = Default::default();
    }

    pub fn go(&mut self, path: PathBuf) {
        if path != self.path {
            let from = std::mem::replace(&mut self.path, PathBuf::new());
            self.forward.clear();
            self.leave(from, path);
        }
    }

    /// Goes one step back or forward. Returns whether there was one.
    pub fn step(&mut self, back: bool) -> bool {
        let Some(path) = (if back { self.back.pop() } else { self.forward.pop() }) else { return false };
        let from = std::mem::replace(&mut self.path, PathBuf::new());
        if back {
            self.forward.push(from.clone());
            let child = child_of(&path, &from);
            self.show(path);
            self.wish.extend(child);
        } else {
            self.back.push(from);
            self.show(path);
        }
        true
    }

    fn leave(&mut self, from: PathBuf, to: PathBuf) {
        // Going up selects the folder that one came from.
        let child = child_of(&to, &from);
        self.back.push(from);
        if self.back.len() > 100 {
            self.back.remove(0);
        }
        self.show(to);
        self.wish.extend(child);
    }

    /// To the folder above. From the root of a drive to the start page.
    pub fn up(&mut self) {
        if !self.is_home() {
            let to = self.path.parent().map(Path::to_owned).unwrap_or_default();
            self.go(to);
        }
    }

    /// Selects these as soon as they are in the list.
    pub fn wish_for(&mut self, names: Vec<OsString>, rename: bool) {
        (self.wish, self.rename_wish) = (names, rename);
        self.grant();
    }

    /// Takes over what the lister has read. Returns whether something is new.
    pub fn update(&mut self) -> bool {
        if self.is_home() {
            return false;
        }
        let new = self.lister.listing();
        if new.version == self.listing.version {
            return false;
        }
        let at = self.cursor.as_ref().and_then(|c| self.index_of(c));
        // With two folders, a file can go and one of the same name in the other folder show up. That is not the one that was chosen.
        let was: HashMap<OsString, bool> = match self.also {
            Some(_) => self.listing.entries.iter().map(|e| (e.name.clone(), e.elsewhere)).collect(),
            None => HashMap::new(),
        };
        self.listing = new;
        if self.listing.done {
            // What is gone cannot stay selected, or the next command would be about something nobody sees.
            let same = |e: &&Entry| was.get(&e.name).is_none_or(|w| *w == e.elsewhere);
            let there: HashSet<&OsString> = self.listing.entries.iter().filter(same).map(|e| &e.name).collect();
            self.selected.retain(|n| there.contains(n));
            for name in [&mut self.anchor, &mut self.cursor] {
                if name.as_ref().is_some_and(|n| !there.contains(n)) {
                    *name = None;
                }
            }
            // Something was deleted: the keys go on from the next one.
            if let (None, Some(at)) = (&self.cursor, at) {
                self.cursor = self.listing.entries.get(at).or(self.listing.entries.last()).map(|e| e.name.clone());
            }
            if self.rename.as_ref().is_some_and(|r| !there.contains(&r.name)) {
                self.rename = None;
            }
        }
        self.grant();
        true
    }

    fn grant(&mut self) {
        let found: Vec<OsString> = self.wish.iter().filter(|w| self.index_of(w).is_some()).cloned().collect();
        let Some(first) = found.first().cloned() else { return };
        self.wish.clear();
        self.selected = found.into_iter().collect();
        (self.anchor, self.cursor) = (Some(first.clone()), Some(first.clone()));
        self.reveal = true;
        if std::mem::take(&mut self.rename_wish) {
            self.begin_rename(first);
        }
    }

    fn begin_rename(&mut self, name: OsString) {
        // Of a hit in a subfolder only the end.
        let text = Path::new(&name).file_name().unwrap_or(&name).to_string_lossy().into_owned();
        self.rename = Some(Rename { name, text, begins: true });
        self.reveal = true;
    }

    /// Shows the name field for the one that is selected.
    pub fn rename_selected(&mut self) {
        if let (1, Some(name)) = (self.selected.len(), self.selected.iter().next().cloned()) {
            self.begin_rename(name);
        }
    }

    pub fn index_of(&self, name: &OsString) -> Option<usize> {
        self.listing.entries.iter().position(|e| e.name == *name)
    }

    /// In the order in which they are shown.
    pub fn selected_entries(&self) -> Vec<&Entry> {
        self.listing.entries.iter().filter(|e| self.selected.contains(&e.name)).collect()
    }

    pub fn selected_paths(&self) -> Vec<PathBuf> {
        self.selected_entries().iter().map(|e| self.path_of(e)).collect()
    }

    pub fn path_of(&self, e: &Entry) -> PathBuf {
        self.also.as_ref().filter(|_| e.elsewhere).unwrap_or(&self.path).join(&e.name)
    }

    /// The files are in different folders, which the menu of Windows cannot handle.
    pub fn is_mixed(&self) -> bool {
        let chosen = self.selected_entries();
        let folder = |e: &Entry| (e.elsewhere, Path::new(&e.name).parent().map(Path::to_owned));
        chosen.iter().any(|e| folder(e) != folder(chosen[0]))
    }

    /// Tab has gone to an entry, or away from it. The keys are about what has the ring, so it becomes the selection.
    /// Returns whether that has just happened.
    pub fn follow_focus(&mut self, i: usize, has_ring: bool) -> bool {
        let Some(name) = self.listing.entries.get(i).map(|e| e.name.clone()) else { return false };
        let had = self.focused.as_ref() == Some(&name);
        if has_ring && !had {
            self.focused = Some(name);
            self.go_to(i, false);
        } else if had && !has_ring {
            self.focused = None;
        }
        has_ring && !had
    }

    /// Selects one entry, or adds it to those that are.
    pub fn go_to(&mut self, i: usize, add: bool) {
        let Some(name) = self.listing.entries.get(i).map(|e| e.name.clone()) else { return };
        self.touch();
        if !add {
            self.selected.clear();
        }
        self.selected.insert(name.clone());
        (self.anchor, self.cursor) = (Some(name.clone()), Some(name));
    }

    pub fn click(&mut self, i: usize, ctrl: bool, shift: bool, double: Duration) -> Clicked {
        let Some(name) = self.listing.entries.get(i).map(|e| e.name.clone()) else { return Clicked::Selected };
        self.touch();
        self.cursor = Some(name.clone());
        if shift {
            self.select_to(i, ctrl);
            return Clicked::Selected;
        }
        self.anchor = Some(name.clone());
        if ctrl {
            if !self.selected.remove(&name) {
                self.selected.insert(name);
            }
            self.last_click = None;
            return Clicked::Selected;
        }
        self.selected = HashSet::from([name.clone()]);
        let now = Instant::now();
        let twice = self.last_click.take().is_some_and(|(last, at)| last == name && now - at <= double);
        if twice {
            return Clicked::Open(i);
        }
        self.last_click = Some((name, now));
        Clicked::Selected
    }

    /// For the menu and for dragging: something that is not selected becomes the selection.
    pub fn grab(&mut self, i: usize) {
        self.touch();
        if let Some(name) = self.listing.entries.get(i).map(|e| e.name.clone())
            && !self.selected.contains(&name)
        {
            self.selected = HashSet::from([name.clone()]);
            (self.anchor, self.cursor) = (Some(name.clone()), Some(name));
        }
    }

    fn select_to(&mut self, i: usize, add: bool) {
        let from = self.anchor.as_ref().and_then(|a| self.index_of(a)).unwrap_or(i);
        if self.anchor.is_none() {
            self.anchor = self.listing.entries.get(i).map(|e| e.name.clone());
        }
        let range = from.min(i)..=from.max(i);
        let names = self.listing.entries[range].iter().map(|e| e.name.clone());
        if add {
            self.selected.extend(names);
        } else {
            self.selected = names.collect();
        }
    }

    /// Moves the cursor by a number of entries.
    pub fn walk(&mut self, by: isize, shift: bool) {
        let count = self.listing.entries.len();
        if count == 0 {
            return;
        }
        self.touch();
        let now = self.cursor.as_ref().and_then(|c| self.index_of(c));
        // The first press shows where one is.
        let to = now.map_or(if by < 0 && by != isize::MIN { count - 1 } else { 0 }, |i| i.saturating_add_signed(by).min(count - 1));
        let name = self.listing.entries[to].name.clone();
        self.cursor = Some(name.clone());
        if shift {
            self.select_to(to, false);
        } else {
            self.anchor = Some(name.clone());
            self.selected = HashSet::from([name]);
        }
        self.reveal = true;
    }

    pub fn select_all(&mut self) {
        self.touch();
        self.selected = self.listing.entries.iter().map(|e| e.name.clone()).collect();
    }

    pub fn select_none(&mut self) {
        self.touch();
        self.selected.clear();
        self.anchor = None;
    }

    /// Selects what the frame touches. `place` is where an entry lies in the content.
    pub fn apply_band(&mut self, place: impl Fn(usize) -> Rect) {
        let Some(band) = &self.band else { return };
        let (left, right) = (band.from.x.min(band.to.x), band.from.x.max(band.to.x));
        let (top, bottom) = (band.from.y.min(band.to.y), band.from.y.max(band.to.y));
        let touches = |i: &usize| {
            let r = place(*i);
            r.x < right && r.right() > left && r.y < bottom && r.bottom() > top
        };
        let entries = &self.listing.entries;
        let names = (0..entries.len()).filter(touches).map(|i| entries[i].name.clone());
        self.selected = band.kept.iter().cloned().chain(names).collect();
        self.touch();
    }

    /// A space belongs to the name that is being typed.
    pub fn is_typing(&self, now: Instant) -> bool {
        !self.typed.0.is_empty() && self.typed.1.is_some_and(|t| now - t <= Duration::from_millis(1000))
    }

    /// Goes to the next name that begins with what was typed. The same letter again goes to the next one.
    pub fn type_ahead(&mut self, text: &str, now: Instant) {
        if self.typed.1.is_none_or(|t| now - t > Duration::from_millis(1000)) {
            self.typed.0.clear();
        }
        // A space belongs to a name only after something else.
        if self.typed.0.is_empty() && text.trim().is_empty() {
            return;
        }
        self.touch();
        self.typed.0 += &text.to_lowercase();
        self.typed.1 = Some(now);
        let typed = &self.typed.0;
        let mut letters = typed.chars();
        let first = letters.next();
        let same = letters.all(|c| Some(c) == first);
        let wanted = if same { first.map(String::from).unwrap_or_default() } else { typed.clone() };
        let count = self.listing.entries.len();
        let at = self.cursor.as_ref().and_then(|c| self.index_of(c));
        // With more letters the current one may still fit.
        let start = at.map_or(0, |i| if same { i + 1 } else { i });
        let hit = (0..count).map(|k| (start + k) % count).find(|i| self.listing.entries[*i].text.to_lowercase().starts_with(&wanted));
        if let Some(i) = hit {
            let name = self.listing.entries[i].name.clone();
            self.selected = HashSet::from([name.clone()]);
            (self.anchor, self.cursor) = (Some(name.clone()), Some(name));
            self.reveal = true;
        }
    }
}

/// The name in `parent` through which one gets to `path`.
fn child_of(parent: &Path, path: &Path) -> Option<OsString> {
    if parent.as_os_str().is_empty() {
        return None;
    }
    path.strip_prefix(parent).ok()?.components().next().map(|c| c.as_os_str().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A pane on a real folder with these files.
    fn pane(name: &str, files: &[&str]) -> (Pane, PathBuf) {
        let base = std::env::temp_dir().join(format!("monet pane {name} {}", std::process::id()));
        std::fs::create_dir_all(base.join("sub").join("deep")).unwrap();
        files.iter().for_each(|f| std::fs::write(base.join(f), "").unwrap());
        let mut pane = Pane::new(1, base.clone(), Order::default(), Arc::new(|| ()));
        wait(&mut pane, files.len() + 1);
        (pane, base)
    }

    fn wait(pane: &mut Pane, count: usize) {
        let end = Instant::now() + Duration::from_secs(5);
        while !(pane.listing.done && pane.entries().len() == count) {
            assert!(Instant::now() < end, "{} entries", pane.entries().len());
            std::thread::sleep(Duration::from_millis(5));
            pane.update();
        }
    }

    fn chosen(pane: &Pane) -> String {
        pane.selected_entries().iter().map(|e| &*e.text).collect::<Vec<_>>().join(" ")
    }

    const DOUBLE: Duration = Duration::from_millis(500);

    #[test]
    fn clicks_select_as_in_explorer() {
        let (mut p, base) = pane("clicks", &["a", "b", "c", "d"]);
        assert_eq!(p.click(1, false, false, DOUBLE), Clicked::Selected);
        p.click(3, false, true, DOUBLE);
        assert_eq!(chosen(&p), "a b c");
        p.click(2, false, true, DOUBLE);
        assert_eq!(chosen(&p), "a b", "Shift goes from the same place again");
        p.click(4, true, false, DOUBLE);
        p.click(1, true, false, DOUBLE);
        assert_eq!(chosen(&p), "b d");
        assert_eq!((p.click(2, false, false, DOUBLE), p.click(2, false, false, DOUBLE)), (Clicked::Selected, Clicked::Open(2)));
        assert_eq!(p.click(2, false, false, DOUBLE), Clicked::Selected, "a third click begins anew");
        assert_eq!(p.click(3, false, false, DOUBLE), Clicked::Selected);
        assert_eq!(p.click(3, false, false, Duration::ZERO), Clicked::Selected, "too slow");
        assert_eq!(p.click(99, false, false, DOUBLE), Clicked::Selected);
        p.click(1, false, false, DOUBLE);
        p.click(2, true, false, DOUBLE);
        p.grab(2);
        assert_eq!(chosen(&p), "a b", "dragging takes all that are selected");
        p.grab(4);
        assert_eq!(chosen(&p), "d");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn keys_walk_and_letters_jump() {
        let (mut p, base) = pane("keys", &["alpha", "beta", "bravo", "gamma", "gamma 2"]);
        p.walk(1, false);
        assert_eq!(chosen(&p), "sub");
        p.walk(99, true);
        assert_eq!(chosen(&p), "sub alpha beta bravo gamma gamma 2");
        p.walk(-2, true);
        assert_eq!(chosen(&p), "sub alpha beta bravo");
        p.walk(isize::MIN, false);
        assert_eq!(chosen(&p), "sub");
        let now = Instant::now();
        p.type_ahead("b", now);
        assert_eq!(chosen(&p), "beta");
        p.type_ahead("b", now);
        assert_eq!(chosen(&p), "bravo", "the same letter goes on");
        p.type_ahead("G", now + Duration::from_secs(3));
        assert_eq!(chosen(&p), "gamma");
        p.type_ahead("b", now + Duration::from_secs(6));
        p.type_ahead("r", now + Duration::from_secs(6));
        assert_eq!(chosen(&p), "bravo");
        p.type_ahead("x", now + Duration::from_secs(9));
        assert_eq!(chosen(&p), "bravo");
        let later = now + Duration::from_secs(12);
        ["g", "a", "m", "m", "a", " ", "2"].iter().for_each(|c| p.type_ahead(c, later));
        assert_eq!(chosen(&p), "gamma 2", "with the space in it");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn going_up_and_back_selects_where_one_came_from() {
        let (mut p, base) = pane("ways", &["a"]);
        p.go(base.join("sub").join("deep"));
        wait(&mut p, 0);
        p.up();
        wait(&mut p, 1);
        assert_eq!(chosen(&p), "deep");
        assert!(p.step(true) && p.path.ends_with("deep"));
        assert!(p.step(true));
        wait(&mut p, 2);
        assert_eq!((p.path == base, chosen(&p)), (true, "sub".into()));
        assert!(!p.step(true) && p.step(false) && p.path.ends_with("deep"));
        p.go(base.clone());
        assert!(!p.step(false), "a new way forgets the old one");
        // What disappears is not selected any more.
        wait(&mut p, 2);
        std::fs::remove_file(base.join("a")).unwrap();
        p.walk(isize::MAX, false);
        p.refresh();
        wait(&mut p, 1);
        assert_eq!((chosen(&p), p.cursor.clone()), (String::new(), Some("sub".into())));
        assert_eq!(child_of(Path::new(r"C:\"), Path::new(r"C:\a\b")), Some("a".into()));
        assert_eq!((child_of(Path::new(""), Path::new(r"C:\")), child_of(Path::new(r"D:\"), Path::new(r"C:\a"))), (None, None));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_frame_selects_what_it_touches() {
        let (mut p, base) = pane("frame", &["a", "b", "c"]);
        let place = |i: usize| monet_ui::rect(0.0, i as f32 * 10.0, 50.0, 10.0);
        p.band = Some(Band { from: monet_ui::point(60.0, 31.0), to: monet_ui::point(40.0, 15.0), kept: HashSet::from(["sub".into()]) });
        p.apply_band(place);
        assert_eq!(chosen(&p), "sub a b c");
        p.band.as_mut().unwrap().to = monet_ui::point(55.0, 15.0);
        p.apply_band(place);
        assert_eq!(chosen(&p), "sub");
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn what_the_user_selects_is_not_replaced() {
        let (mut p, base) = pane("hands", &["a", "b"]);
        p.wish_for(vec!["later".into()], true);
        p.click(1, false, false, DOUBLE);
        std::fs::write(base.join("later"), "").unwrap();
        p.refresh();
        wait(&mut p, 4);
        assert_eq!((chosen(&p), p.rename.is_none(), p.touched > 0), ("a".into(), true, true));
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn a_new_folder_gets_the_name_field_when_it_shows_up() {
        let (mut p, base) = pane("wish", &["a"]);
        p.wish_for(vec!["New folder".into()], true);
        assert!(p.rename.is_none());
        std::fs::create_dir(base.join("New folder")).unwrap();
        p.refresh();
        wait(&mut p, 3);
        assert_eq!((p.rename.as_ref().map(|r| r.text.as_str()), chosen(&p)), (Some("New folder"), "New folder".into()));
        p.rename.as_mut().unwrap().text = "a:b".into();
        assert!(p.rename.as_ref().unwrap().problem().is_some());
        std::fs::remove_dir_all(base).unwrap();
    }
}
