//! The programs that are all in `monet.exe`. Each has a name, an icon and an identity of its own, so that taskbars keep them apart.

use monet_platform::identity;
use monet_ui::Window;
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

#[derive(Debug)]
pub struct Program {
    /// AppUserModelID of its windows and of its shortcut.
    pub id: &'static str,
    pub name: &'static str,
    pub arguments: &'static str,
    pub about: &'static str,
    /// Number of the icon in the program file, see `build.rs`.
    pub icon: i32,
    pictures: [&'static [u8]; 2],
}

macro_rules! pictures {
    ($name:literal) => {
        [
            include_bytes!(concat!("../../../assets/icons/", $name, "-64.png")),
            include_bytes!(concat!("../../../assets/icons/", $name, "-24.png")),
        ]
    };
}

pub const SHELL: Program =
    Program { id: "Monet.Shell", name: "Monet", arguments: "", about: "Material You desktop shell", icon: 1, pictures: pictures!("monet") };
pub const FILES: Program =
    Program { id: "Monet.Files", name: "Monet Files", arguments: "--files", about: "File manager", icon: 2, pictures: pictures!("files") };
pub const SETTINGS: Program = Program {
    id: "Monet.Settings",
    name: "Monet Settings",
    arguments: "--settings",
    about: "Settings of Monet",
    icon: 3,
    pictures: pictures!("settings"),
};
pub const MUSIC: Program = Program {
    id: "Monet.Music",
    name: "Monet Music",
    arguments: "--music",
    about: "Spotify and YouTube Music in one place",
    icon: 4,
    pictures: pictures!("music"),
};
pub const TASKS: Program = Program {
    id: "Monet.Tasks",
    name: "Monet Task Manager",
    arguments: "--tasks",
    about: "Programs, processes and load",
    icon: 5,
    pictures: pictures!("tasks"),
};
pub const SNIP: Program = Program {
    id: "Monet.Snip",
    name: "Monet Snip",
    arguments: "--snip",
    about: "Pictures of the screen",
    icon: 6,
    pictures: pictures!("snip"),
};

pub const REMOVE: Program = Program {
    id: "Monet.Remove",
    name: "Remove Monet",
    arguments: "--uninstall",
    about: "Removes Monet from this computer",
    icon: 1,
    pictures: pictures!("monet"),
};

/// Everything with an entry in the Start menu.
pub const ALL: [&Program; 6] = [&SHELL, &FILES, &SETTINGS, &MUSIC, &TASKS, &SNIP];

impl Program {
    /// Starts it as a process of its own.
    pub fn start(&self) {
        // SAFETY: plain call. The new window may come to the front.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        let result =
            std::env::current_exe().and_then(|exe| std::process::Command::new(exe).args(self.arguments.split_whitespace()).spawn());
        if let Err(error) = result {
            monet_recovery::log(&format!("{}: {error}", self.name));
        }
    }

    /// Gives a window the icon and the identity. Before it is shown, or the taskbar would keep the old one.
    pub fn dress(&self, window: &mut Window) {
        window.set_icon(self.pictures[0], self.pictures[1]);
        if let Err(error) = identity::set_window(window.id(), self.id, self.name, self.arguments, self.icon) {
            monet_recovery::log(&format!("identity of {}: {error}", self.name));
        }
    }
}
