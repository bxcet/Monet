//! Installing and removing, without a window. Only for the user who runs it, and without administrator rights.
//!
//! The setup program is `monet.exe` itself with a ZIP file at its end, which holds the recovery program and the licences.

use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use monet_platform::{folders, identity};
use windows::{
    Win32::{
        Storage::FileSystem::{MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile, STGM_READ},
        UI::{
            Shell::{
                FOLDERID_LocalAppData, FOLDERID_Programs, FOLDERID_Startup, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
            },
            WindowsAndMessaging::FindWindowW,
        },
    },
    core::{GUID, HSTRING, Interface, PCWSTR, w},
};

use crate::programs::{self, Program, REMOVE};

const PROGRAM: &str = "monet.exe";
const RECOVERY: &str = "monet-recovery.exe";
/// Everything that is ever put into the folder of the program. Nothing else is removed from it.
const OURS: [&str; 7] = [
    PROGRAM,
    RECOVERY,
    "GoogleSansFlex-OFL.txt",
    "MaterialSymbols-LICENSE.txt",
    "U2Net-LICENSE.txt",
    "third-party-licenses.md",
    "monet.old.exe",
];

/// Where everything goes.
#[derive(Clone, Debug)]
pub struct Places {
    pub program: PathBuf,
    pub menu: PathBuf,
    pub startup: PathBuf,
}

fn known(id: &GUID) -> Option<PathBuf> {
    // SAFETY: a constant id. The string is copied and freed.
    unsafe {
        let name = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let path = name.to_string().ok().map(PathBuf::from);
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0.cast()));
        path
    }
}

impl Places {
    pub fn find() -> Option<Self> {
        // For tests: one folder that holds all three.
        if let Some(base) = std::env::var_os("MONET_SETUP").map(PathBuf::from) {
            return Some(Self { program: base.join("program"), menu: base.join("menu"), startup: base.join("startup") });
        }
        Some(Self {
            program: known(&FOLDERID_LocalAppData)?.join("Programs").join("Monet"),
            menu: known(&FOLDERID_Programs)?,
            startup: known(&FOLDERID_Startup)?,
        })
    }

    pub fn exe(&self) -> PathBuf {
        self.program.join(PROGRAM)
    }

    pub fn is_installed(&self) -> bool {
        self.exe().is_file()
    }

    /// The entries in the Start menu.
    fn entries(&self) -> Vec<(PathBuf, &'static Program)> {
        programs::ALL.iter().copied().chain([&REMOVE]).map(|p| (self.menu.join(format!("{}.lnk", p.name)), p)).collect()
    }

    fn startup_link(&self) -> PathBuf {
        self.startup.join("Monet.lnk")
    }

    pub fn starts_with_windows(&self) -> bool {
        self.is_ours(&self.startup_link())
    }

    /// Puts a shortcut into the folder of programs that start with Windows, or takes it away.
    pub fn start_with_windows(&self, on: bool) -> Result<(), String> {
        let link = self.startup_link();
        if on {
            shortcut(&link, &self.exe(), &programs::SHELL)
        } else if self.is_ours(&link) {
            fs::remove_file(link).map_err(|e| e.to_string())
        } else {
            Ok(())
        }
    }

    pub fn opens_folders(&self) -> bool {
        folders::program().is_some_and(|exe| exe == self.exe())
    }

    /// A shortcut of the same name can belong to somebody else.
    fn is_ours(&self, link: &Path) -> bool {
        // The same folder can be written in more than one way. A program that is gone cannot be looked up any more.
        let whole = |p: PathBuf| fs::canonicalize(&p).unwrap_or(p).to_string_lossy().to_lowercase();
        target(link).is_some_and(|t| whole(t) == whole(self.exe()))
    }
}

/// Needs COM on this thread.
fn shortcut(link: &Path, to: &Path, program: &Program) -> Result<(), String> {
    let folder = to.parent().unwrap_or(to);
    fs::create_dir_all(link.parent().unwrap_or(link)).map_err(|e| e.to_string())?;
    // SAFETY: plain COM calls; all strings outlive them.
    let result = unsafe {
        (|| {
            let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            shell.SetPath(&HSTRING::from(to))?;
            shell.SetArguments(&HSTRING::from(program.arguments))?;
            shell.SetDescription(&HSTRING::from(program.about))?;
            shell.SetIconLocation(&HSTRING::from(to), -program.icon)?;
            identity::set_link(&shell, program.id)?;
            shell.SetWorkingDirectory(&HSTRING::from(folder))?;
            shell.cast::<IPersistFile>()?.Save(&HSTRING::from(link), true)
        })()
    };
    result.map_err(|e: windows::core::Error| format!("{}: {}", link.display(), e.message()))
}

fn target(link: &Path) -> Option<PathBuf> {
    // SAFETY: plain COM calls; the buffer has its size.
    unsafe {
        let shell: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        shell.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(link), STGM_READ).ok()?;
        let mut name = [0u16; 1024];
        shell.GetPath(&mut name, std::ptr::null_mut(), 0).ok()?;
        let end = name.iter().position(|c| *c == 0)?;
        (end > 0).then(|| PathBuf::from(String::from_utf16_lossy(&name[..end])))
    }
}

/// The ZIP file at the end of a program, and where it begins.
fn payload(exe: &Path) -> Option<(zip::ZipArchive<File>, u64)> {
    let archive = zip::ZipArchive::new(File::open(exe).ok()?).ok()?;
    let start = archive.offset();
    (start > 0).then_some((archive, start))
}

/// This program carries what is to be installed.
pub fn is_setup(exe: &Path) -> bool {
    payload(exe).is_some()
}

/// The shell runs, from whatever folder.
pub fn is_running() -> bool {
    // SAFETY: a constant name.
    unsafe { FindWindowW(w!("MonetMain"), PCWSTR::null()) }.is_ok()
}

/// Asks the shell to end, which also brings the Windows taskbar and the icons of Explorer back, and waits for it.
fn end_shell() -> Result<(), String> {
    let end = Instant::now() + Duration::from_secs(15);
    while is_running() {
        crate::send_quit();
        if Instant::now() > end {
            return Err("Monet still runs and does not answer. Close it with Ctrl + Alt + Shift + R and try again".into());
        }
        std::thread::sleep(Duration::from_millis(300));
    }
    // The window is gone a moment before the process.
    std::thread::sleep(Duration::from_millis(500));
    Ok(())
}

/// Puts a file in the place of another one in a single step.
fn put(from: &Path, to: &Path) -> Result<(), String> {
    let (a, b) = (HSTRING::from(from), HSTRING::from(to));
    // SAFETY: both names outlive the call.
    unsafe { MoveFileExW(&a, &b, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }
        .map_err(|e| format!("{}: {}", to.display(), e.message()))
}

/// Installs, or puts a new version in the place of the old one. Needs COM on this thread.
pub fn install(setup: &Path, places: &Places, startup: bool, instead_of_explorer: bool) -> Result<(), String> {
    let (mut archive, start) = payload(setup).ok_or("This program has nothing in it to install")?;
    end_shell()?;
    let tell = |e: io::Error| e.to_string();
    fs::create_dir_all(&places.program).map_err(tell)?;
    // Everything is written beside the old files first. Until then nothing has changed.
    let new = |name: &str| places.program.join(format!("{name}.new"));
    let mut names = vec![PROGRAM.to_owned()];
    let write = || -> Result<Vec<String>, String> {
        let mut program = File::open(setup).map_err(tell)?.take(start);
        io::copy(&mut program, &mut File::create(new(PROGRAM)).map_err(tell)?).map_err(tell)?;
        for i in 0..archive.len() {
            let mut file = archive.by_index(i).map_err(|e| e.to_string())?;
            let name = file.name().map_err(|e| e.to_string())?.into_owned();
            // Only what is expected, so that no name can lead anywhere else.
            if OURS.contains(&&*name) && name != PROGRAM {
                io::copy(&mut file, &mut File::create(new(&name)).map_err(tell)?).map_err(tell)?;
                names.push(name);
            }
        }
        Ok(names)
    };
    let names = match write() {
        Ok(names) if names.iter().any(|n| n == RECOVERY) => names,
        other => {
            OURS.iter().for_each(|n| _ = fs::remove_file(new(n)));
            return Err(other.err().unwrap_or_else(|| "The recovery program is missing in this file".into()));
        }
    };
    // Windows of Files may still use the old program. A running program cannot be replaced, but it can get another name.
    let old = places.program.join("monet.old.exe");
    let _ = fs::remove_file(&old);
    let had = places.is_installed();
    if had {
        fs::rename(places.exe(), &old).map_err(|e| format!("The old version cannot be replaced: {e}"))?;
    }
    for name in &names {
        if let Err(error) = put(&new(name), &places.program.join(name)) {
            // Back to how it was.
            if had && !places.exe().exists() {
                let _ = fs::rename(&old, places.exe());
            }
            OURS.iter().for_each(|n| _ = fs::remove_file(new(n)));
            return Err(error);
        }
    }
    let _ = fs::remove_file(&old);
    // Monet Music was a part of earlier versions.
    let gone = places.menu.join("Monet Music.lnk");
    if places.is_ours(&gone) {
        let _ = fs::remove_file(gone);
    }
    for (link, program) in places.entries() {
        shortcut(&link, &places.exe(), program)?;
    }
    places.start_with_windows(startup)?;
    let done = if instead_of_explorer {
        folders::take(&places.exe())
    } else if places.opens_folders() {
        folders::give_back()
    } else {
        Ok(())
    };
    done.map_err(|e| format!("Monet is installed, but not in the place of File Explorer: {}", e.message()))
}

/// Removes what [`install`] has made. `settings`: also what Monet has kept, which goes to the Recycle Bin.
/// Returns what is left to be deleted after this program has ended.
pub fn uninstall(places: &Places, settings: bool) -> Result<Option<PathBuf>, String> {
    end_shell()?;
    // If the shell has crashed before, the taskbar may still be hidden.
    if monet_recovery::has_saved_state() || monet_recovery::icons::has_saved_state() {
        let taskbar = !monet_recovery::has_saved_state() || monet_recovery::restore();
        if !(monet_recovery::icons::restore() && taskbar) {
            return Err("The Windows taskbar could not be brought back, so nothing was removed. Is Explorer running?".into());
        }
    }
    // The picture that was on the desktop before Monet drew there. Its note is in the settings.
    let _ = crate::wallpaper::note::give_back();
    // Not worth to stop for: Equalizer APO works on without it.
    let _ = monet_platform::equaliser::write(None);
    for (link, ..) in places.entries() {
        if places.is_ours(&link) {
            fs::remove_file(&link).map_err(|e| format!("{}: {e}", link.display()))?;
        }
    }
    places.start_with_windows(false)?;
    // Or no folder would open any more.
    if places.opens_folders() {
        folders::give_back().map_err(|e| format!("Folders still open with Monet: {}", e.message()))?;
    }
    if settings {
        let kept = monet_recovery::state_dir();
        if kept.is_dir() {
            recycle(&kept)?;
        }
    }
    // This may be the program itself, which cannot be deleted while it runs. It is moved away and deleted later.
    let mut later = None;
    for name in OURS {
        let file = places.program.join(name);
        if !file.exists() || fs::remove_file(&file).is_ok() {
            continue;
        }
        let away = std::env::temp_dir().join(format!("monet-removed-{}.exe", std::process::id()));
        fs::rename(&file, &away).map_err(|e| format!("{}: {e}. Close all windows of Monet and try again", file.display()))?;
        later = Some(away);
    }
    // Stays when somebody has put something else there.
    let _ = fs::remove_dir(&places.program);
    Ok(later)
}

fn recycle(folder: &Path) -> Result<(), String> {
    use monet_platform::{
        fileops::{Op, start},
        talk::Talk,
    };
    let (send, receive) = std::sync::mpsc::channel();
    let talk = Talk::new(std::sync::Arc::new(|| ()));
    // Nobody answers, so what does not fit into the Recycle Bin stays.
    talk.leave();
    start(0, Op::Recycle(vec![folder.to_owned()]), talk, move |outcome| _ = send.send(outcome.error));
    match receive.recv() {
        Ok(None) if !folder.exists() => Ok(()),
        Ok(error) => Err(format!("The settings are still there: {}", error.unwrap_or_else(|| folder.display().to_string()))),
        Err(_) => Err("The settings are still there".into()),
    }
}

/// Deletes the program that was moved away, a few seconds after this process has ended.
pub fn delete_later(file: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    // The name was made above, so there is nothing in it that this could misunderstand. The folder is given as such.
    let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else { return };
    let command = format!("ping -n 4 127.0.0.1 >nul & del \"{}\"", name.to_string_lossy());
    let _ = Command::new("cmd").arg("/d").arg("/c").raw_arg(command).current_dir(folder).creation_flags(CREATE_NO_WINDOW).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    /// The program without what is at its end.
    fn head(exe: &Path) -> Vec<u8> {
        let mut bytes = vec![];
        File::open(exe).unwrap().take(payload(exe).unwrap().1).read_to_end(&mut bytes).unwrap();
        bytes
    }

    fn package(base: &Path, program: &[u8], files: &[(&str, &str)]) -> PathBuf {
        let zip = base.join("payload.zip");
        let mut z = zip::ZipWriter::new(File::create(&zip).unwrap());
        for (name, words) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(words.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        let setup = base.join("setup.exe");
        fs::write(&setup, [program, &fs::read(&zip).unwrap()].concat()).unwrap();
        setup
    }

    /// In a folder of its own. Does nothing while a real Monet runs, because that would be asked to end.
    #[test]
    fn installs_updates_and_removes() {
        if is_running() {
            return;
        }
        // SAFETY: a thread of the test.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let base = std::env::temp_dir().join(format!("monet setup {}", std::process::id()));
        fs::create_dir_all(&base).unwrap();
        let p = Places { program: base.join("program"), menu: base.join("menu"), startup: base.join("startup") };
        let all = [(RECOVERY, "recovery 1"), ("GoogleSansFlex-OFL.txt", "licence"), ("..\\evil.txt", "no"), ("other.exe", "no")];
        let setup = package(&base, b"MZ program 1", &all);
        assert!(is_setup(&setup) && head(&setup) == b"MZ program 1" && !is_setup(&base.join("payload.zip")));
        install(&setup, &p, true, false).unwrap();
        let read = |n: &str| fs::read_to_string(p.program.join(n)).ok();
        let files = || fs::read_dir(&p.program).unwrap().count();
        assert_eq!((read(PROGRAM).as_deref(), read(RECOVERY).as_deref(), files()), (Some("MZ program 1"), Some("recovery 1"), 3));
        assert!(!base.join("evil.txt").exists() && p.starts_with_windows() && p.menu.join("Remove Monet.lnk").exists());

        // Without the recovery program nothing is changed.
        let bad = package(&base, b"MZ bad", &[("GoogleSansFlex-OFL.txt", "x")]);
        assert!(install(&bad, &p, true, false).is_err() && read(PROGRAM).as_deref() == Some("MZ program 1") && files() == 3);
        // The old one is in use, as by a window of Files.
        use std::os::windows::fs::OpenOptionsExt;
        let used = fs::OpenOptions::new().read(true).share_mode(1 | 4).open(p.exe()).unwrap();
        let setup = package(&base, b"MZ program 2", &all[..1]);
        install(&setup, &p, false, false).unwrap();
        assert!(read(PROGRAM).as_deref() == Some("MZ program 2") && !p.starts_with_windows());
        drop(used);

        // What belongs to somebody else stays.
        fs::write(p.program.join("mine.txt"), "mine").unwrap();
        shortcut(&p.startup.join("Monet.lnk"), Path::new(r"C:\Windows\notepad.exe"), &programs::SHELL).unwrap();
        // The parts of `uninstall` that do not touch the state of the real Monet.
        for (link, ..) in p.entries() {
            assert!(p.is_ours(&link));
        }
        p.start_with_windows(false).unwrap();
        assert!(p.startup.join("Monet.lnk").exists() && !p.starts_with_windows());
        fs::remove_dir_all(&base).unwrap();
    }
}
