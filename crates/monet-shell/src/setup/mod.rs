//! The window of the setup program, and of "Remove Monet".

pub mod engine;

use std::{
    path::PathBuf,
    sync::mpsc::{Receiver, channel},
};

use monet_material::{Scheme, shape, text};
use monet_ui::{Align, App, Emphasis, Event, Gfx, Icon, Info, Kind, Motion, Next, Role, Sense, Ui, Window, id, rect};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint},
        UI::{
            HiDpi::GetDpiForSystem,
            WindowsAndMessaging::{PostMessageW, WM_APP},
        },
    },
    core::w,
};

use crate::{app::spec, config::Config};
use engine::Places;

const WM_DONE: u32 = WM_APP + 1;

#[derive(Clone, Copy, PartialEq)]
enum Task {
    Install,
    Remove,
}

enum Step {
    Ask,
    Working,
    Done(Option<PathBuf>),
    Failed(String),
}

struct State {
    task: Task,
    step: Step,
    places: Places,
    had: bool,
    startup: bool,
    /// Monet Files instead of File Explorer.
    folders: bool,
    settings: bool,
    /// What a button asked for.
    go: bool,
    close: bool,
}

struct Setup {
    window: Window,
    gfx: Gfx,
    scheme: Scheme,
    state: State,
    receive: Option<Receiver<Result<Option<PathBuf>, String>>>,
}

/// Shows the window and does what is asked there.
pub fn run(remove: bool) {
    let Some(places) = Places::find() else { return monet_recovery::log("setup: the folders of the user are not known") };
    match Setup::new(if remove { Task::Remove } else { Task::Install }, places) {
        Ok(setup) => monet_ui::run(setup),
        Err(error) => monet_recovery::log(&format!("setup: {error}")),
    }
}

impl Setup {
    fn new(task: Task, places: Places) -> windows::core::Result<Self> {
        let gfx = Gfx::new(false)?;
        // SAFETY: plain queries with live pointers.
        let area = unsafe {
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY), &mut info);
            let scale = GetDpiForSystem() as f32 / 96.0;
            // The least that a window of this kind can have. A smaller one grows when the taskbar of Monet goes away.
            let (w, h) = ((720.0 * scale) as i32, (480.0 * scale) as i32);
            let r = info.rcWork;
            let (x, y) = ((r.left + r.right - w) / 2, (r.top + r.bottom - h) / 2);
            RECT { left: x, top: y, right: x + w, bottom: y + h }
        };
        let title = if task == Task::Install { "Monet Setup" } else { "Remove Monet" };
        let mut window = Window::new(&gfx, Kind::App, w!("MonetSetup"), title, area)?;
        window.set_icon(include_bytes!("../../../../assets/icons/monet-64.png"), include_bytes!("../../../../assets/icons/monet-24.png"));
        let scheme = Scheme::new(spec(&Config::load(), None));
        window.set_frame_color(scheme.outline_variant.to_rgb(), scheme.dark);
        let had = places.is_installed();
        let startup = places.starts_with_windows();
        // On at first. An update keeps what was chosen.
        let folders = !had || places.opens_folders();
        let state = State { task, step: Step::Ask, places, had, startup, folders, settings: false, go: false, close: false };
        let mut setup = Self { window, gfx, scheme, state, receive: None };
        setup.draw();
        setup.window.show(true);
        Ok(setup)
    }

    fn draw(&mut self) {
        let state = &mut self.state;
        let result = self.window.draw(&self.gfx, &self.scheme, Motion { speed: 1.0, reduced: false }, |ui| view(ui, state));
        if result.is_err()
            && self.gfx.is_lost()
            && let Ok(gfx) = Gfx::new(false)
        {
            self.gfx = gfx;
            let _ = self.window.attach(&self.gfx);
        }
        if std::mem::take(&mut self.state.go) {
            self.begin();
        }
    }

    fn begin(&mut self) {
        self.state.step = Step::Working;
        self.window.dirty = true;
        let (send, receive) = channel();
        self.receive = Some(receive);
        let (task, places, window) = (self.state.task, self.state.places.clone(), self.window.id());
        let (startup, folders, settings) = (self.state.startup, self.state.folders, self.state.settings);
        std::thread::spawn(move || {
            use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
            // SAFETY: a thread that is new and ends after this.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            let result = match task {
                Task::Install => std::env::current_exe()
                    .map_err(|e| e.to_string())
                    .and_then(|exe| engine::install(&exe, &places, startup, folders))
                    .map(|()| None),
                Task::Remove => engine::uninstall(&places, settings),
            };
            let _ = send.send(result);
            // SAFETY: posting to a window that is gone fails harmlessly.
            let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_DONE, WPARAM(0), LPARAM(0)) };
        });
    }
}

impl App for Setup {
    fn event(&mut self, _: isize, event: Event) {
        match event {
            // Half an installation would be worse than a moment of waiting.
            Event::Close if matches!(self.state.step, Step::Working) => {}
            Event::Close => self.state.close = true,
            Event::System { msg: WM_DONE, .. } => {
                if let Some(result) = self.receive.take().and_then(|r| r.recv().ok()) {
                    self.state.step = match result {
                        Ok(later) => Step::Done(later),
                        Err(error) => {
                            monet_recovery::log(&format!("setup: {error}"));
                            Step::Failed(error)
                        }
                    };
                    self.window.dirty = true;
                }
            }
            Event::System { .. } => {}
            event => {
                self.window.input(event);
                if self.window.mem.has_action() {
                    self.draw();
                }
            }
        }
    }

    fn frame(&mut self) -> Next {
        if self.state.close {
            self.window.hide();
            if let Step::Done(Some(file)) = &self.state.step {
                engine::delete_later(file);
            }
            return Next::Quit;
        }
        let now = std::time::Instant::now();
        if self.window.is_visible() && (self.window.dirty || self.window.mem.wake.is_some_and(|t| t <= now)) {
            self.draw();
        }
        if self.window.dirty { Next::Animate } else { Next::Wait(self.window.mem.wake) }
    }
}

fn view(ui: &mut Ui, st: &mut State) {
    let s = ui.s;
    ui.fill(ui.bounds, 0.0, s.surface_container_low);
    ui.caption(rect(0.0, 0.0, ui.bounds.w, 40.0));
    let close = rect(ui.bounds.w - 48.0, 6.0, 36.0, 36.0);
    let working = matches!(st.step, Step::Working);
    if !working && ui.icon_button(id("setup-x"), close, Icon::CLOSE, "Close", Emphasis::Plain, None).clicked {
        st.close = true;
    }
    let mut area = ui.bounds.inset(32.0);
    let mut foot = area.cut_bottom(40.0);
    area.cut_bottom(16.0);
    let face = area.cut_top(64.0).centered(64.0, 64.0);
    ui.fill(face, 20.0, s.primary_container);
    let icon = match (&st.step, st.task) {
        (Step::Done(_), _) => Icon::CHECK,
        (Step::Failed(_), _) => Icon::ERROR,
        (_, Task::Install) => Icon::AUTO_AWESOME,
        (_, Task::Remove) => Icon::DELETE,
    };
    ui.icon(face, icon, 34.0, 1.0, s.on_primary_container);
    area.cut_top(16.0);
    let install = st.task == Task::Install;
    let title = match (&st.step, install) {
        (Step::Ask, true) if st.had => "Update Monet",
        (Step::Ask, true) => "Install Monet",
        (Step::Ask, false) => "Remove Monet?",
        (Step::Working, true) => "Installing…",
        (Step::Working, false) => "Removing…",
        (Step::Done(_), true) => "Monet is installed",
        (Step::Done(_), false) => "Monet is removed",
        (Step::Failed(_), _) => "That did not work",
    };
    ui.text(area.cut_top(36.0), title, text::HEADLINE_SMALL, s.on_surface, Align::Center);
    area.cut_top(8.0);
    let folder = st.places.program.to_string_lossy().into_owned();
    let words = match (&st.step, install) {
        (Step::Ask, true) => {
            format!("For you only, without administrator rights. It goes to {folder}.")
        }
        (Step::Ask, false) => "The Windows taskbar and the icons on the desktop come back as they were.".into(),
        (Step::Working, _) => "This takes a moment.".into(),
        (Step::Done(_), true) => "You find it in the Start menu. \u{201c}Remove Monet\u{201d} is there as well.".into(),
        (Step::Done(_), false) => "Thank you for trying it.".into(),
        (Step::Failed(why), _) => why.clone(),
    };
    let h = ui.paragraph_height(area.w, &words, text::BODY_MEDIUM, 5);
    ui.paragraph(area.cut_top(h), &words, text::BODY_MEDIUM, s.on_surface_variant, Align::Center, 5);
    area.cut_top(20.0);
    let ask = matches!(st.step, Step::Ask);
    if ask {
        let start = ("Start with Windows", "Puts a shortcut into your Startup folder", &mut st.startup);
        let files =
            ("Replace File Explorer with Monet Files", "Folders and Win + E. Writes to the registry, and can be undone", &mut st.folders);
        let delete = ("Delete my settings too", "They go to the Recycle Bin", &mut st.settings);
        let options = if install { vec![start, files] } else { vec![delete] };
        for (i, (label, about, on)) in options.into_iter().enumerate() {
            let r = area.cut_top(64.0);
            area.cut_top(8.0);
            let resp = ui.interact(id(("setup-option", i)), r, Sense::CLICK, Info::toggle(Role::Switch, label, *on));
            ui.fill(r, shape::L, s.surface_container_high);
            ui.state_layer(&resp, r, shape::L, s.on_surface);
            let mut inner = r.inset_xy(20.0, 0.0);
            let at = inner.cut_right(52.0).centered(52.0, 32.0);
            let block = inner.centered(inner.w, 42.0);
            ui.text(rect(block.x, block.y, block.w, 24.0), label, text::BODY_LARGE, s.on_surface, Align::Start);
            ui.text(rect(block.x, block.y + 22.0, block.w, 20.0), about, text::BODY_SMALL, s.on_surface_variant, Align::Start);
            *on ^= resp.clicked;
            ui.switch_visual(&resp, at, *on);
        }
    }
    let all: &[(&str, Emphasis)] = match (&st.step, install) {
        (Step::Ask, true) if st.had => &[("Cancel", Emphasis::Plain), ("Update", Emphasis::Filled)],
        (Step::Ask, true) => &[("Cancel", Emphasis::Plain), ("Install", Emphasis::Filled)],
        (Step::Ask, false) => &[("Cancel", Emphasis::Plain), ("Remove", Emphasis::Filled)],
        (Step::Working, _) => &[],
        (Step::Done(_), true) => &[("Close", Emphasis::Plain), ("Start Monet", Emphasis::Filled)],
        _ => &[("Close", Emphasis::Filled)],
    };
    for (i, (label, emphasis)) in all.iter().enumerate().rev() {
        let w = ui.button_width(label, false);
        if ui.button(id(("setup", i)), foot.cut_right(w), label, None, *emphasis).clicked {
            match (ask, i) {
                (true, 1) => st.go = true,
                (false, 1) => {
                    if let Err(error) = std::process::Command::new(st.places.exe()).spawn() {
                        monet_recovery::log(&format!("setup: could not start Monet: {error}"));
                    }
                    st.close = true;
                }
                _ => st.close = true,
            }
            ui.redraw();
        }
        foot.cut_right(8.0);
    }
}
