//! Launcher matching and ranking, the inline calculator and the settings catalogue.
//! Pure Rust, no system calls.

mod calc;
mod settings;

pub use calc::calculate;
pub use settings::{Setting, WINDOWS_SETTINGS};

use nucleo_matcher::{Config, Utf32Str};

pub struct Item {
    pub id: String,
    pub name: String,
    pub keywords: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub index: usize,
    pub score: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Usage {
    pub launches: u32,
    pub days_since_last: Option<f32>,
}

// Tier bases. Quality (0..=200) plus usage (0..=1200) can pass the next tier but
// never the one after it, and nothing reaches EXACT.
const EXACT: u32 = 10_000;
const PREFIX: u32 = 7_000;
const WORD_PREFIX: u32 = 6_000;
const ACRONYM: u32 = 5_000;
const SUBSTRING: u32 = 4_000;
const KEYWORD: u32 = 3_000;
const FUZZY: u32 = 2_000;
const TYPO: u32 = 1_000;

const MAX_QUERY: usize = 64;

/// Holds the scratch buffers, so a search allocates only for what it returns.
pub struct Matcher {
    fuzzy: nucleo_matcher::Matcher,
    query: Vec<char>,
    name: Vec<char>,
    keywords: Vec<char>,
    /// Indices in `name` where a word begins.
    words: Vec<u32>,
}

impl Default for Matcher {
    fn default() -> Self {
        Self::new()
    }
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

fn find(haystack: &[char], needle: &[char]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// Whether one insertion, deletion, substitution or adjacent swap turns `a` into `b`.
fn one_edit(a: &[char], b: &[char]) -> bool {
    if a.len() > b.len() {
        return one_edit(b, a);
    }
    let i = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    match b.len() - a.len() {
        0 if i == a.len() => false,
        0 => a[i + 1..] == b[i + 1..] || (i + 1 < a.len() && a[i] == b[i + 1] && a[i + 1] == b[i] && a[i + 2..] == b[i + 2..]),
        1 => a[i..] == b[i + 1..],
        _ => false,
    }
}

fn usage_bonus(usage: Usage) -> u32 {
    let often = usage.launches.min(20) * 30;
    let recent = usage.days_since_last.map_or(0.0, |days| 600.0 / (1.0 + days.max(0.0) / 3.0));
    often + recent as u32
}

impl Matcher {
    pub fn new() -> Self {
        Self {
            fuzzy: nucleo_matcher::Matcher::new(Config::DEFAULT),
            query: Vec::new(),
            name: Vec::new(),
            keywords: Vec::new(),
            words: Vec::new(),
        }
    }

    /// Best matches first. An empty query matches nothing.
    pub fn search(&mut self, items: &[Item], query: &str, usage: &dyn Fn(&str) -> Usage, limit: usize) -> Vec<Match> {
        self.query.clear();
        self.query.extend(query.trim().chars().take(MAX_QUERY).map(lower));
        if self.query.is_empty() {
            return Vec::new();
        }
        let mut found = Vec::new();
        for (index, item) in items.iter().enumerate() {
            if let Some(score) = self.score(item) {
                let score = score + usage_bonus(usage(&item.id));
                found.push((score, self.name.len(), index));
            }
        }
        found.sort_unstable_by_key(|&(score, len, index)| (u32::MAX - score, len, index));
        // With a solid match on top, guesses are only noise.
        if found.first().is_some_and(|f| f.0 >= SUBSTRING) {
            found.retain(|f| f.0 >= KEYWORD);
        }
        found.truncate(limit);
        found.into_iter().map(|(score, _, index)| Match { index, score }).collect()
    }

    fn load_name(&mut self, name: &str) {
        self.name.clear();
        self.words.clear();
        let mut previous = ' ';
        for (i, c) in name.chars().enumerate() {
            let starts = c.is_alphanumeric() && (!previous.is_alphanumeric() || previous.is_lowercase() && c.is_uppercase());
            if starts {
                self.words.push(i as u32);
            }
            previous = c;
            self.name.push(lower(c));
        }
    }

    /// Tier plus quality for one item.
    fn score(&mut self, item: &Item) -> Option<u32> {
        self.load_name(&item.name);
        let (query, name) = (&self.query[..], &self.name[..]);
        let len = query.len();
        // Shorter names and earlier hits are better.
        let quality = |at: usize| 200 - (name.len() + at).min(200) as u32;

        if name.starts_with(query) {
            let tier = if name.len() == len { EXACT } else { PREFIX };
            return Some(tier + quality(0));
        }
        if let Some(at) = self.words.iter().map(|&w| w as usize).find(|&w| name[w..].starts_with(query)) {
            return Some(WORD_PREFIX + quality(at));
        }
        if len >= 2
            && let Some(at) = self.words.windows(len).position(|initials| initials.iter().zip(query).all(|(&w, &c)| name[w as usize] == c))
        {
            return Some(ACRONYM + quality(at));
        }
        if let Some(at) = find(name, query) {
            return Some(SUBSTRING + quality(at));
        }

        self.keywords.clear();
        self.keywords.extend(item.keywords.chars().map(lower));
        let keywords = &self.keywords[..];
        let in_keywords = (0..keywords.len()).any(|i| (i == 0 || !keywords[i - 1].is_alphanumeric()) && keywords[i..].starts_with(query));
        if in_keywords {
            return Some(KEYWORD + quality(0));
        }

        let haystack = Utf32Str::Unicode(name);
        let needle = Utf32Str::Unicode(query);
        if let Some(score) = self.fuzzy.fuzzy_match(haystack, needle) {
            return Some(FUZZY + u32::from(score).min(200));
        }

        if len < 4 {
            return None;
        }
        // One typo against the start of any word, so it also works while typing.
        for &word in &self.words {
            let rest = &name[word as usize..];
            for take in [len, len + 1, len - 1] {
                if take <= rest.len() && one_edit(query, &rest[..take]) {
                    return Some(TYPO + quality(word as usize));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(names: &[&str]) -> Vec<Item> {
        names.iter().map(|n| Item { id: n.to_string(), name: n.to_string(), keywords: String::new() }).collect()
    }

    fn unused(_: &str) -> Usage {
        Usage::default()
    }

    fn search(items: &[Item], query: &str) -> Vec<Match> {
        Matcher::new().search(items, query, &unused, 20)
    }

    fn tier(name: &str, query: &str) -> Option<u32> {
        search(&items(&[name]), query).first().map(|m| m.score / 1000 * 1000)
    }

    #[test]
    fn guesses_disappear_when_something_really_matches() {
        let items = items(&["Settings", "Blackmagic RAW Speed Test"]);
        assert_eq!(search(&items, "sett").len(), 1);
        assert_eq!(search(&items[1..], "sett").len(), 1);
    }

    #[test]
    fn every_tier() {
        assert_eq!(tier("Paint", "PAINT"), Some(EXACT));
        assert_eq!(tier("Paint 3D", "paint"), Some(PREFIX));
        assert_eq!(tier("Microsoft Paint", "pai"), Some(WORD_PREFIX));
        assert_eq!(tier("PowerShell", "shell"), Some(WORD_PREFIX));
        assert_eq!(tier("Visual Studio Code", "vsc"), Some(ACRONYM));
        assert_eq!(tier("Paint", "ain"), Some(SUBSTRING));
        assert_eq!(tier("Visual Studio Code", "vstdco"), Some(FUZZY));
        for typo in ["chorme", "chroome", "chrpme"] {
            assert_eq!(tier("Google Chrome", typo), Some(TYPO), "{typo}");
        }
        assert_eq!(tier("Notepad", "ntoepad"), Some(TYPO));
        assert_eq!(tier("Notepad", "ntp"), Some(FUZZY));
        assert_eq!(tier("Paint", "pnx"), None);
        assert_eq!(tier("Google Chrome", "chxxme"), None);
        assert_eq!(tier("Paint", ""), None);
    }

    #[test]
    fn keywords_match() {
        let mut list = items(&["Network"]);
        list[0].keywords = "wi-fi wifi ethernet".into();
        let found = search(&list, "wifi");
        assert_eq!(found[0].score / 1000 * 1000, KEYWORD);
    }

    #[test]
    fn usage_reorders_neighbours_only() {
        let list = items(&["Code", "Code Writer", "VS Code", "Cxoxdxe"]);
        let heavy = |id: &'static str| {
            move |other: &str| Usage { launches: if other == id { 1000 } else { 0 }, days_since_last: (other == id).then_some(0.0) }
        };
        let order = |usage: &dyn Fn(&str) -> Usage| -> Vec<usize> {
            let found = Matcher::new().search(&list, "code", usage, 10);
            found.iter().map(|m| m.index).collect()
        };
        // The fuzzy match is a guess and goes when others really match.
        assert_eq!(order(&unused), [0, 1, 2]);
        // A used word prefix passes an unused prefix, but not the exact match.
        assert_eq!(order(&heavy("VS Code")), [0, 2, 1]);
        // Much use keeps it, below all of them.
        assert_eq!(order(&heavy("Cxoxdxe")), [0, 1, 2, 3]);
    }

    #[test]
    fn hostile_input() {
        let list = items(&["", "İstanbul", "a\u{301}b", "🦀 Ferris"]);
        for query in ["🦀", "\0\0\0\0", "istanbul", &"x".repeat(100_000), "    "] {
            search(&list, query);
        }
        assert!(Matcher::new().search(&list, "a", &unused, 0).is_empty());
    }

    /// `cargo test -p monet-search --release -- --ignored --nocapture`
    #[test]
    #[ignore = "timing, release builds only"]
    fn bench_2000_items() {
        let words = [
            "Visual",
            "Studio",
            "Code",
            "Google",
            "Chrome",
            "Microsoft",
            "Paint",
            "Note",
            "Pad",
            "Player",
            "Manager",
            "Settings",
            "Tools",
            "Editor",
            "Cloud",
            "Photo",
        ];
        let word = |i: usize| words[i % words.len()];
        let list: Vec<Item> = (0..2000)
            .map(|i| Item {
                id: i.to_string(),
                name: format!("{} {} {} {i}", word(i), word(i / 16 + 3), word(i / 5 + 7)),
                keywords: format!("app program {}", word(i / 3)),
            })
            .collect();
        let queries = ["v", "vs", "vsc", "chrome", "chorme", "studio co", "ntoepad", "zzzzzz", "settings", "gc", "pho", "edtior"];
        let mut matcher = Matcher::new();
        let mut times: Vec<_> = (0..600)
            .map(|i| {
                let start = std::time::Instant::now();
                std::hint::black_box(matcher.search(&list, queries[i % 12], &unused, 8));
                start.elapsed()
            })
            .collect();
        times.sort();
        println!("p50 {:?}, p95 {:?}, max {:?}", times[300], times[570], times[599]);
        assert!(times[570].as_millis() < 2);
    }
}
