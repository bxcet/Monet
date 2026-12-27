//! Finds the uninstaller of an app, and runs it. The registry is only read.

use std::path::{Path, PathBuf};

use windows::{
    Management::Deployment::PackageManager,
    Win32::{
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_SAM_FLAGS, RRF_RT_REG_DWORD,
            RRF_RT_REG_SZ, RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
        },
        UI::{
            Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{Error, HSTRING, PCWSTR, PWSTR, Result, w},
};

use crate::apps::{App, Com};

#[derive(Clone, Debug, PartialEq)]
pub enum Uninstaller {
    /// Command line of a program that asks the user itself.
    Command(String),
    /// Family name of a package. Windows removes it without a question.
    Package(String),
}

#[derive(Clone, Debug, Default)]
struct Entry {
    name: String,
    command: String,
    /// Folder of the program, when the installer wrote it down.
    folder: String,
    icon: String,
}

/// None for parts of Windows and for programs that were only copied to the disk.
pub fn find(app: &App) -> Option<Uninstaller> {
    if let Some((family, _)) = app.id.split_once('!') {
        return Some(Uninstaller::Package(family.to_owned()));
    }
    choose(app, &entries()).map(Uninstaller::Command)
}

fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A folder that belongs to one program, in lower case with a backslash at the end.
fn own_folder(path: &str) -> Option<String> {
    let path = path.trim().trim_matches('"').trim_end_matches('\\').to_lowercase();
    // A drive, or a folder such as C:\Program Files, says nothing.
    let last = path.rsplit('\\').next().unwrap_or_default();
    let shared =
        ["program files", "program files (x86)", "programs", "local", "roaming", "programdata", "windows", "system32", "installer"];
    (path.matches('\\').count() >= 1 && !shared.contains(&last)).then(|| path + "\\")
}

fn choose(app: &App, entries: &[Entry]) -> Option<String> {
    let name = plain(&app.name);
    let target = app.target.as_ref().map(|t| t.to_string_lossy().to_lowercase()).unwrap_or_default();
    let place = |e: &Entry, named: bool| {
        let program = split(&e.command).0;
        let beside = Path::new(&program).parent().and_then(|p| own_folder(&p.to_string_lossy()));
        // Some installers write down a folder that they share with others, so that alone is not enough.
        let folder = own_folder(&e.folder).filter(|f| named || beside.as_ref().is_some_and(|b| b.starts_with(f.as_str())));
        [folder, beside].into_iter().flatten().filter(|f| target.starts_with(f.as_str())).map(|f| f.len()).max()
    };
    let score = |e: &Entry| {
        let theirs = plain(&e.name);
        let icon = e.icon.rsplit_once(',').map_or(&*e.icon, |i| i.0).trim_matches('"').to_lowercase();
        // The names of entries often end with a version.
        let named = if name.is_empty() || theirs.is_empty() {
            0
        } else if theirs == name {
            3
        } else if name.len() >= 4 && theirs.starts_with(&name) {
            2
        } else if theirs.len() >= 4 && name.starts_with(&theirs) {
            1
        } else {
            0
        };
        let same = !target.is_empty() && icon == target;
        (named, same, place(e, named > 0).unwrap_or(0))
    };
    let known = |s: &(u8, bool, usize)| s.0 >= 2 || s.1 || s.2 > 0;
    let mut found: Vec<_> = entries.iter().map(|e| (score(e), e)).filter(|(s, _)| known(s)).collect();
    // The place on the disk counts more than a name that many programs could have.
    found.sort_by_key(|((named, same, place), _)| std::cmp::Reverse((u8::from(*same) + u8::from(*place > 0), *named, *place)));
    // Two programs of one folder, such as the games of a launcher, and none has the name: better none than the wrong one.
    if let [a, b, ..] = &found[..]
        && a.0 == b.0
        && a.1.command != b.1.command
        && a.0.0 < 2
    {
        return None;
    }
    found.first().map(|(_, e)| e.command.clone())
}

pub(crate) struct Key(HKEY);

impl Key {
    pub fn open(root: HKEY, path: &str, view: REG_SAM_FLAGS) -> Option<Self> {
        let mut key = HKEY::default();
        // SAFETY: the string outlives the call, and the key is closed in Drop.
        unsafe { RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_READ | view, &mut key) }.is_ok().then_some(Key(key))
    }

    pub fn names(&self) -> Vec<String> {
        let mut names = Vec::new();
        loop {
            let mut text = [0u16; 256];
            let mut size = text.len() as u32;
            // SAFETY: `size` is the size of `text`.
            let status =
                unsafe { RegEnumKeyExW(self.0, names.len() as u32, Some(PWSTR(text.as_mut_ptr())), &mut size, None, None, None, None) };
            if status.is_err() {
                return names;
            }
            names.push(String::from_utf16_lossy(&text[..size as usize]));
        }
    }

    pub fn text(&self, sub: &str, name: PCWSTR) -> String {
        let mut text = [0u16; 2048];
        let mut size = size_of_val(&text) as u32;
        let out = Some(text.as_mut_ptr().cast());
        // SAFETY: `size` is the size of `text`. Variables such as %ProgramFiles% are replaced.
        let status = unsafe { RegGetValueW(self.0, &HSTRING::from(sub), name, RRF_RT_REG_SZ, None, out, Some(&mut size)) };
        if status.is_err() {
            return String::new();
        }
        let text = &text[..size as usize / 2];
        // Some values have more than one end.
        let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
        String::from_utf16_lossy(&text[..end]).trim().to_owned()
    }

    fn is_on(&self, sub: &str, name: PCWSTR) -> bool {
        let (mut value, mut size) = (0u32, 4u32);
        let out = Some((&raw mut value).cast());
        // SAFETY: a number of four bytes.
        let status = unsafe { RegGetValueW(self.0, &HSTRING::from(sub), name, RRF_RT_REG_DWORD, None, out, Some(&mut size)) };
        status.is_ok() && value != 0
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: opened in `open`.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn entries() -> Vec<Entry> {
    const PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
    let mut all = Vec::new();
    for (root, view) in [(HKEY_CURRENT_USER, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY), (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY)]
    {
        let Some(key) = Key::open(root, PATH, view) else { continue };
        for sub in key.names() {
            let mut command = key.text(&sub, w!("UninstallString"));
            if command.is_empty() || key.is_on(&sub, w!("SystemComponent")) || key.is_on(&sub, w!("NoRemove")) {
                continue;
            }
            // Many packages of Windows Installer name the command that changes them.
            if key.is_on(&sub, w!("WindowsInstaller")) && sub.starts_with('{') {
                command = format!("MsiExec.exe /X{sub}");
            }
            all.push(Entry {
                name: key.text(&sub, w!("DisplayName")),
                command,
                folder: key.text(&sub, w!("InstallLocation")),
                icon: key.text(&sub, w!("DisplayIcon")),
            });
        }
    }
    all
}

/// Program and arguments. Many installers forget the quotes around a path with spaces.
fn split(command: &str) -> (String, String) {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        let (program, rest) = rest.split_once('"').unwrap_or((rest, ""));
        return (program.to_owned(), rest.trim().to_owned());
    }
    let lower = command.to_ascii_lowercase();
    let ends = lower.match_indices(".exe").map(|(i, _)| i + 4).filter(|i| command[*i..].is_empty() || command[*i..].starts_with(' '));
    let end = ends.clone().find(|i| Path::new(&command[..*i]).is_file()).or(ends.min()).or(command.find(' ')).unwrap_or(command.len());
    (command[..end].to_owned(), command[end..].trim().to_owned())
}

/// Starts the program that removes it. It has its own window with a question. Windows asks for the rights it needs.
pub fn run(command: &str) -> Result<()> {
    let _com = Com::init();
    let (program, arguments) = split(command);
    let folder = PathBuf::from(&program).parent().map(HSTRING::from).unwrap_or_default();
    let (program, arguments) = (HSTRING::from(program), HSTRING::from(arguments));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(arguments.as_ptr()),
        lpDirectory: if folder.is_empty() { PCWSTR::null() } else { PCWSTR(folder.as_ptr()) },
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the strings outlive the synchronous call.
    unsafe { ShellExecuteExW(&mut info) }
}

/// Removes a package of this user with its data. Windows does not ask, so the caller has to. Takes seconds.
pub fn remove_package(family: &str) -> Result<()> {
    let _com = Com::init();
    let manager = PackageManager::new()?;
    // No user means the one who runs this.
    let packages = manager.FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(family))?;
    let mut found = false;
    for package in packages {
        let name = package.Id()?.FullName()?;
        let done = manager.RemovePackageAsync(&name)?.join()?;
        done.ExtendedErrorCode()?.ok()?;
        found = true;
    }
    if found { Ok(()) } else { Err(Error::empty()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, command: &str, folder: &str) -> Entry {
        Entry { name: name.into(), command: command.into(), folder: folder.into(), icon: String::new() }
    }

    fn app(name: &str, target: &str) -> App {
        App { id: "x".into(), name: name.into(), target: (!target.is_empty()).then(|| target.into()) }
    }

    #[test]
    fn commands_are_split_with_and_without_quotes() {
        let of = |c: &str| {
            let (a, b) = split(c);
            [a, b]
        };
        assert_eq!(of(r#""C:\A b\un.exe" /S x"#), [r"C:\A b\un.exe", "/S x"]);
        assert_eq!(of(r"C:\No such\un.exe /S"), [r"C:\No such\un.exe", "/S"]);
        assert_eq!(of("MsiExec.exe /X{1}"), ["MsiExec.exe", "/X{1}"]);
        assert_eq!(of("rundll32 a.dll,Do it"), ["rundll32", "a.dll,Do it"]);
    }

    #[test]
    fn the_right_program_is_found_or_none() {
        let list = [
            entry("Paint Pro 3.1", r"C:\Program Files\PaintPro\un.exe", ""),
            entry("Paint", r"C:\Program Files\Other\un.exe", ""),
            entry("Game One", r#""C:\Launcher\l.exe" one"#, r"C:\Launcher\games\one"),
            entry("Game Two", r#""C:\Launcher\l.exe" two"#, r"C:\Launcher\games\two"),
            entry("Other plugin", r"C:\Other\un.exe", r"C:\Launcher2\plugins"),
            entry("Everything there", "bad.exe", r"C:\Program Files"),
        ];
        let find = |name, target| choose(&app(name, target), &list).unwrap_or_default();
        assert_eq!(find("Paint Pro", r"C:\Program Files\PaintPro\p.exe"), r"C:\Program Files\PaintPro\un.exe");
        assert_eq!(find("Game Two", r"C:\launcher\Games\Two\g.exe"), r#""C:\Launcher\l.exe" two"#);
        assert_eq!(find("Plugin", r"C:\Launcher2\plugins\p.exe"), "");
        assert_eq!(find("Paint", ""), r"C:\Program Files\Other\un.exe");
        // Belongs to the launcher, and nobody knows which of its entries.
        assert_eq!(find("Tool", r"C:\Launcher\tool.exe"), "");
        assert_eq!(find("Notes", r"C:\Program Files\Notes\n.exe"), "");
        assert_eq!(find("Notes", r"C:\Windows\notepad.exe"), "");
    }

    /// Only reads. Prints how many of the installed apps have one.
    #[test]
    fn this_computer_can_be_read() {
        let apps = crate::apps::installed();
        let list = entries();
        let found = apps.iter().filter(|a| !a.id.contains('!') && choose(a, &list).is_some()).count();
        println!("{} entries, {found} of {} desktop apps", list.len(), apps.iter().filter(|a| !a.id.contains('!')).count());
        if std::env::var_os("MONET_LIST").is_some() {
            for a in &apps {
                println!("{} | {:?}", a.name, find(a));
            }
        }
    }
}
