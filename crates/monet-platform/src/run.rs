//! What a typed command means, words that complete it, and starting it. For the run box.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Foundation::ERROR_CANCELLED,
        System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY},
        UI::{
            Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HRESULT, HSTRING, PCWSTR, Result, w},
};

use crate::{apps::Com, uninstall::Key};

const KINDS: [&str; 6] = ["exe", "com", "bat", "cmd", "msc", "cpl"];
const MOST: usize = 6;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum What {
    #[default]
    Nothing,
    /// A web page, a settings page, or anything else that has a scheme.
    Address,
    Folder(PathBuf),
    File(PathBuf),
    Program(PathBuf),
    Unknown,
}

/// Programs that can be started by name, and where they are. The names are in lower case, without `.exe` and the like.
#[derive(Default)]
pub struct Names(BTreeMap<String, PathBuf>);

impl Names {
    /// Reads the folders of PATH and the registry. Takes a moment.
    pub fn read() -> Self {
        let mut all = BTreeMap::new();
        for folder in std::env::var_os("PATH").iter().flat_map(std::env::split_paths) {
            // Another computer could take seconds to answer.
            if is_remote(&folder) {
                continue;
            }
            for file in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = file.path();
                let kind = |p: &Path| p.extension().and_then(|e| KINDS.iter().position(|k| e.eq_ignore_ascii_case(k)));
                let (Some(new), Some(name)) = (kind(&path), path.file_stem()) else { continue };
                // `services.msc` is something else than `services.exe`.
                let whole = KINDS[new] == "msc" || KINDS[new] == "cpl";
                let name = if whole { path.file_name().unwrap_or(name) } else { name }.to_string_lossy().to_lowercase();
                // The first folder wins, and in one folder the first kind.
                let better = all.get(&name).is_none_or(|old: &PathBuf| old.parent() == path.parent() && kind(old) > Some(new));
                if better {
                    all.insert(name, path);
                }
            }
        }
        const APPS: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths";
        for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let Some(key) = Key::open(root, APPS, KEY_WOW64_64KEY) else { continue };
            for name in key.names() {
                let path = PathBuf::from(key.text(&name, PCWSTR::null()).trim_matches('"'));
                if path.is_absolute() {
                    all.entry(name.to_lowercase().trim_end_matches(".exe").to_owned()).or_insert(path);
                }
            }
        }
        Self(all)
    }

    fn find(&self, name: &str) -> Option<&PathBuf> {
        let name = name.to_lowercase();
        let found = self.0.get(&name).or_else(|| self.0.get(&format!("{name}.msc")));
        found.or_else(|| {
            let (stem, kind) = name.rsplit_once('.')?;
            self.0.get(stem).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case(kind)))
        })
    }
}

/// Looking at a path on another computer makes this one sign in there, which typing alone must not do.
fn is_remote(path: &Path) -> bool {
    path.to_string_lossy().replace('/', "\\").starts_with(r"\\")
}

/// Puts in the variables between percent signs. Unknown ones stay as they are.
pub fn expand(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        match after.split_once('%').and_then(|(name, more)| Some((std::env::var(name).ok()?, more))) {
            Some((value, more)) if !after.starts_with('%') => {
                out.push_str(&value);
                rest = more;
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}

fn is_address(text: &str) -> bool {
    let scheme = text.split(':').next().unwrap_or_default();
    // One letter is a drive.
    text.contains(':')
        && scheme.len() > 1
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        || text.to_lowercase().starts_with("www.") && !text.contains(' ')
}

/// What it is, and the arguments after it.
fn resolve(text: &str, names: &Names) -> (What, String) {
    let text = expand(text.trim());
    if text.is_empty() {
        return (What::Nothing, String::new());
    }
    if is_address(&text) {
        return (What::Address, String::new());
    }
    let look = |name: &str| {
        let path = Path::new(name);
        if is_remote(path) {
            return Some(What::File(path.into()));
        }
        if path.is_absolute() {
            let runs = path.extension().is_some_and(|e| KINDS.iter().any(|k| e.eq_ignore_ascii_case(k)));
            return match path {
                p if p.is_dir() => Some(What::Folder(p.into())),
                p if p.is_file() && runs => Some(What::Program(p.into())),
                p if p.is_file() => Some(What::File(p.into())),
                _ => None,
            };
        }
        names.find(name).map(|p| What::Program(p.clone()))
    };
    if let Some((name, rest)) = text.strip_prefix('"').and_then(|t| t.split_once('"')) {
        return look(name).map_or((What::Unknown, String::new()), |what| (what, rest.trim().to_owned()));
    }
    // A path may have spaces: the longest part that exists is the program.
    let ends = text.match_indices(' ').map(|(i, _)| i).chain([text.len()]).collect::<Vec<_>>();
    for end in ends.into_iter().rev() {
        if let Some(what) = look(text[..end].trim_end()) {
            return (what, text[end..].trim().to_owned());
        }
    }
    (What::Unknown, String::new())
}

/// What the text means, and whole texts that begin with it or have it in them. `before` are earlier commands, newest first.
/// Reads folders of this computer, so it does not belong on the thread of a window.
pub fn look(text: &str, names: &Names, before: &[String]) -> (What, Vec<String>) {
    let what = resolve(text, names).0;
    let typed = text.trim_start().to_lowercase();
    let mut more: Vec<String> = before.iter().filter(|b| b.to_lowercase().starts_with(&typed)).cloned().collect();
    if typed.is_empty() {
        more.truncate(MOST);
        return (what, more);
    }
    let path = text.trim_start().trim_start_matches('"');
    if let Some(end) = path.rfind(['\\', '/']) {
        let (folder, start) = (&path[..=end], path[end + 1..].to_lowercase());
        let real = PathBuf::from(expand(folder));
        if real.is_absolute() && !is_remote(&real) {
            let mut found: Vec<(bool, String)> = std::fs::read_dir(real)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| (e.path().is_file(), e.file_name().to_string_lossy().into_owned()))
                .filter(|(_, name)| name.to_lowercase().starts_with(&start) && name.to_lowercase() != start)
                .collect();
            found.sort_by_cached_key(|(file, name)| (*file, name.to_lowercase()));
            more.extend(found.into_iter().take(MOST).map(|(file, name)| format!("{folder}{name}{}", if file { "" } else { "\\" })));
        }
    } else {
        let mut found: Vec<&String> = names.0.range(typed.clone()..).map(|n| n.0).take_while(|n| n.starts_with(&typed)).collect();
        // Short names are what people type.
        found.sort_by_key(|n| n.len());
        more.extend(found.into_iter().take(MOST).cloned());
        more.extend(before.iter().filter(|b| b.to_lowercase().contains(&typed)).cloned());
    }
    let mut seen = std::collections::HashSet::from([typed.trim_end().to_owned()]);
    more.retain(|m| seen.insert(m.to_lowercase()));
    more.truncate(MOST);
    (what, more)
}

/// Starts it. `keep` runs it in a console that stays open. False when the user did not want to give it more rights.
pub fn start(text: &str, admin: bool, keep: bool) -> Result<bool> {
    let _com = Com::init();
    let text = text.trim();
    let (file, arguments) = if keep {
        ("cmd.exe".to_owned(), format!("/k {text}"))
    } else {
        match resolve(text, &Names::read()) {
            (What::Folder(p) | What::File(p) | What::Program(p), rest) => (p.to_string_lossy().into_owned(), rest),
            (What::Address, _) if text.to_lowercase().starts_with("www.") => (format!("https://{text}"), String::new()),
            // Windows knows names that are not in any list.
            _ => (expand(text), String::new()),
        }
    };
    let home = HSTRING::from(std::env::home_dir().unwrap_or_default().as_path());
    let (file, arguments) = (HSTRING::from(file), HSTRING::from(arguments));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: if admin { w!("runas") } else { PCWSTR::null() },
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        lpDirectory: PCWSTR(home.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the synchronous call.
    match unsafe { ShellExecuteExW(&mut info) } {
        Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => Ok(false),
        done => done.map(|()| true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> Names {
        Names(["notepad", "note", "ping"].map(|n| (n.to_owned(), PathBuf::from(format!(r"C:\w\{n}.exe")))).into())
    }

    #[test]
    fn typed_words_get_a_meaning() {
        let names = names();
        let what = |t: &str| resolve(t, &names);
        assert_eq!(what("  "), (What::Nothing, String::new()));
        assert_eq!(what("NotePad.exe  a b.txt"), (What::Program(r"C:\w\notepad.exe".into()), "a b.txt".into()));
        assert_eq!(what("ping.com"), (What::Unknown, String::new()));
        for address in ["https://example.org/a b", "ms-settings:display", "shell:startup", "www.example.org"] {
            assert_eq!(what(address).0, What::Address, "{address}");
        }
        assert_eq!(what("nothing like this").0, What::Unknown);
    }

    #[test]
    fn paths_with_spaces_and_variables_are_found() {
        let folder = std::env::temp_dir().join(format!("monet run {}", std::process::id()));
        std::fs::create_dir_all(folder.join("sub one")).unwrap();
        std::fs::write(folder.join("a b.txt"), "").unwrap();
        let at = folder.to_string_lossy().into_owned();
        let names = names();
        assert_eq!(resolve(&format!(r"{at}\a b.txt -x"), &names), (What::File(folder.join("a b.txt")), "-x".into()));
        assert_eq!(resolve(&format!(r#""{at}" more"#), &names), (What::Folder(folder.clone()), "more".into()));
        let (_, more) = look(&format!(r"{at}\S"), &names, &[]);
        assert_eq!(more, [format!(r"{at}\sub one\")]);
        std::fs::remove_dir_all(folder).unwrap();
        assert_eq!(expand("%NO_SUCH_THING%\\a 100%"), "%NO_SUCH_THING%\\a 100%");
        assert_eq!(expand("%SystemRoot%\\x"), std::env::var("SystemRoot").unwrap() + "\\x");
    }

    #[test]
    fn earlier_commands_come_before_programs() {
        let before = ["notepad a.txt".to_owned(), "ping note".to_owned()];
        assert_eq!(look("note", &names(), &before).1, ["notepad a.txt", "notepad", "ping note"]);
        assert_eq!(look("", &names(), &before).1, before);
    }

    #[test]
    fn other_computers_are_not_asked_while_typing() {
        let now = std::time::Instant::now();
        let (what, more) = look(r"\\no-such-computer\share\fi", &names(), &[]);
        assert_eq!((what, more), (What::File(r"\\no-such-computer\share\fi".into()), vec![]));
        assert!(now.elapsed().as_millis() < 200);
    }

    #[test]
    fn this_computer_knows_its_programs() {
        let names = Names::read();
        assert!(matches!(resolve("cmd", &names).0, What::Program(p) if p.is_file()));
        let ends = |text: &str, end: &str| matches!(resolve(text, &names).0, What::Program(p) if p.to_string_lossy().to_lowercase().ends_with(end));
        assert!(ends("services.msc", "services.msc") && ends("services", "services.exe") && ends("devmgmt", "devmgmt.msc"));
    }
}
