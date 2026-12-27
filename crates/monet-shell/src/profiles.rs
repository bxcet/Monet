//! Profiles: how Monet looks and what is where, kept under a name. They can come and go by themselves.
//!
//! A profile holds nothing that changes how Windows works, gives consent, or belongs to the user, such as tasks.

use serde::{Deserialize, Serialize};

use crate::config::{Appearance, CardKind, Config, Desktop, Parked, Taskbar, Wallpaper, Widget, write_atomic};

const FILE: &str = "profiles.toml";

/// The part of the settings that a profile holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Look {
    appearance: Appearance,
    taskbar: Taskbar,
    wallpaper: Wallpaper,
    desktop: Desktop,
}

/// Widgets that record something. A profile neither brings nor removes them, or it would switch recording on or throw a history away.
const RECORDING: [Widget; 2] = [Widget::Clipboard, Widget::Notifications];

impl Look {
    /// What belongs to a profile. Everything that is the choice of the user for good, or changes Windows, is left out.
    fn of(config: &Config) -> Self {
        let mut look = Self {
            appearance: config.appearance.clone(),
            taskbar: config.taskbar.clone(),
            wallpaper: config.wallpaper.clone(),
            desktop: config.desktop.clone(),
        };
        look.appearance.own_icons.clear();
        look.taskbar.replace_windows_taskbar = false;
        (look.taskbar.pinned, look.taskbar.tray_pinned) = (None, vec![]);
        look.wallpaper.enabled = false;
        look.desktop.icons.enabled = false;
        look.desktop.kept_tasks.clear();
        look.desktop.parked.clear();
        look.desktop.cards.iter_mut().for_each(|c| c.tasks.clear());
        look
    }

    /// As if it had been made by Monet, whatever somebody has written into the file.
    fn repaired(self) -> Self {
        let mut config = Config { version: crate::config::VERSION, ..Default::default() };
        (config.appearance, config.taskbar, config.wallpaper, config.desktop) =
            (self.appearance, self.taskbar, self.wallpaper, self.desktop);
        Self::of(&Config::repaired(config))
    }

    fn apply(&self, config: &mut Config) {
        let old = config.clone();
        let new = self.clone();
        (config.appearance, config.taskbar, config.wallpaper, config.desktop) = (new.appearance, new.taskbar, new.wallpaper, new.desktop);
        config.appearance.own_icons = old.appearance.own_icons;
        config.taskbar.replace_windows_taskbar = old.taskbar.replace_windows_taskbar;
        for widget in RECORDING {
            config.taskbar.set_shown(widget, old.taskbar.shows(widget));
        }
        (config.taskbar.pinned, config.taskbar.tray_pinned) = (old.taskbar.pinned, old.taskbar.tray_pinned);
        config.wallpaper.enabled = old.wallpaper.enabled;
        config.desktop.icons.enabled = old.desktop.icons.enabled;
        config.desktop.kept_tasks = old.desktop.kept_tasks;
        // Tasks wait under the number of their widget until that is there again.
        let mut parked = old.desktop.parked;
        for card in old.desktop.cards.into_iter().filter(|c| !c.tasks.is_empty()) {
            match parked.iter_mut().find(|p| p.card == card.id) {
                Some(p) => p.tasks.extend(card.tasks),
                None => parked.push(Parked { card: card.id, tasks: card.tasks }),
            }
        }
        for card in config.desktop.cards.iter_mut().filter(|c| c.kind == CardKind::Tasks) {
            if let Some(i) = parked.iter().position(|p| p.card == card.id) {
                card.tasks = parked.remove(i).tasks;
            }
        }
        config.desktop.parked = parked;
    }

    /// How everything would be with this look.
    fn shown(&self, config: &Config) -> Self {
        let mut config = config.clone();
        self.apply(&mut config);
        Self::of(&config)
    }

    /// `self`, with what the user or a rule has changed since `expected` was shown.
    fn with_changes(mut self, now: Self, expected: &Self) -> Self {
        let mode = now.appearance.mode;
        if mode != expected.appearance.mode {
            self.appearance.mode = mode;
        }
        // The theme often changes by itself, which is no reason to keep the other colours.
        if (Appearance { mode: expected.appearance.mode, ..now.appearance.clone() }) != expected.appearance {
            self.appearance = now.appearance;
        }
        if now.taskbar != expected.taskbar {
            self.taskbar = now.taskbar;
        }
        if now.wallpaper != expected.wallpaper {
            self.wallpaper = now.wallpaper;
        }
        if now.desktop != expected.desktop {
            self.desktop = now.desktop;
        }
        self
    }
}

/// When a profile comes by itself. All that is set has to be true.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Rule {
    /// Hours of the day, from and to. The second can be on the next day.
    pub hours: Option<(u32, u32)>,
    pub on_battery: bool,
    /// File name of the program in front.
    pub app: String,
}

/// What rules look at.
#[derive(Clone, Debug, Default)]
pub struct Now {
    pub hour: u32,
    pub on_battery: bool,
    pub app: String,
}

impl Rule {
    pub fn is_empty(&self) -> bool {
        self.hours.is_none() && !self.on_battery && self.app.trim().is_empty()
    }

    fn fits(&self, now: &Now) -> bool {
        let hours = self.hours.is_none_or(|(from, to)| {
            if from == to {
                true
            } else if from < to {
                (from..to).contains(&now.hour)
            } else {
                now.hour >= from || now.hour < to
            }
        });
        let app = self.app.trim();
        !self.is_empty() && hours && (!self.on_battery || now.on_battery) && (app.is_empty() || app.eq_ignore_ascii_case(&now.app))
    }

    pub fn words(&self) -> String {
        let mut all = vec![];
        if let Some((from, to)) = self.hours {
            all.push(if from == to { "at all hours".into() } else { format!("from {from}:00 to {to}:00") });
        }
        if self.on_battery {
            all.push("on battery".into());
        }
        if !self.app.trim().is_empty() {
            all.push(format!("while {} is in front", self.app.trim()));
        }
        if all.is_empty() { "Only when you choose it".into() } else { format!("By itself {}", all.join(", ")) }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Profile {
    pub name: String,
    pub rule: Rule,
    look: Look,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Profiles {
    /// The profile that came by itself.
    auto: Option<String>,
    /// This rule is ignored until it does not fit any more, because the user chose something else meanwhile.
    held: Option<String>,
    /// How it was before.
    back: Option<Look>,
    /// How it was before the user, or automation, chose a profile.
    before: Option<Look>,
    /// The rules may be others now, so they are to be looked at.
    #[serde(skip)]
    pub changed: bool,
    pub all: Vec<Profile>,
}

impl Profiles {
    pub fn load() -> Self {
        let file = monet_recovery::state_dir().join(FILE);
        let text = match std::fs::read_to_string(&file) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            text => text.map_err(|e| e.to_string()),
        };
        let mut all: Self = text.and_then(|t| toml::from_str(&t).map_err(|e| e.to_string())).unwrap_or_else(|error| {
            monet_recovery::log(&format!("{FILE} is damaged, a copy is in profiles.broken.toml: {error}"));
            let _ = std::fs::copy(&file, file.with_file_name("profiles.broken.toml"));
            Self::default()
        });
        for p in &mut all.all {
            p.look = std::mem::take(&mut p.look).repaired();
            if let Some((from, to)) = &mut p.rule.hours {
                (*from, *to) = ((*from).min(23), (*to).min(23));
            }
        }
        all.back = all.back.map(Look::repaired);
        all.before = all.before.map(Look::repaired);
        all
    }

    pub fn save(&mut self) {
        self.changed = true;
        if let Err(error) = toml::to_string(self).map_err(std::io::Error::other).and_then(|t| write_atomic(FILE, &t)) {
            monet_recovery::log(&format!("could not save {FILE}: {error}"));
        }
    }

    pub fn has_rules(&self) -> bool {
        self.auto.is_some() || self.all.iter().any(|p| !p.rule.is_empty())
    }

    /// Everything is as this profile says.
    pub fn is_shown(&self, i: usize, config: &Config) -> bool {
        self.all.get(i).is_some_and(|p| p.look.shown(config) == Look::of(config))
    }

    pub fn add(&mut self, name: &str, config: &Config) {
        self.all.push(Profile { name: name.trim().to_owned(), rule: Rule::default(), look: Look::of(config) });
    }

    pub fn is_free(&self, name: &str) -> bool {
        !name.trim().is_empty() && !self.all.iter().any(|p| p.name.eq_ignore_ascii_case(name.trim()))
    }

    /// Takes over how everything is now.
    pub fn update(&mut self, i: usize, config: &Config) {
        self.all[i].look = Look::of(config);
    }

    pub fn remove(&mut self, i: usize, config: &mut Config) {
        if self.auto.as_ref() == Some(&self.all[i].name) {
            // It is there by itself, so what was before comes back.
            if let Some(look) = self.without_auto(config) {
                look.apply(config);
            }
            (self.auto, self.back) = (None, None);
        }
        let gone = self.all.remove(i).name;
        self.held.take_if(|n| *n == gone);
    }

    fn fitting(&self, now: &Now) -> Option<&Profile> {
        self.all.iter().find(|p| p.rule.fits(now))
    }

    fn look_of(&self, name: Option<&String>) -> Option<&Look> {
        self.all.iter().find(|p| Some(&p.name) == name).map(|p| &p.look)
    }

    /// How everything would be if no profile had come by itself, with what was changed since.
    fn without_auto(&self, config: &Config) -> Option<Look> {
        let expected = self.look_of(self.auto.as_ref())?.shown(config);
        Some(self.back.clone()?.with_changes(Look::of(config), &expected))
    }

    /// The user wants this one, whatever the rules say.
    pub fn choose(&mut self, i: usize, config: &mut Config, now: &Now) {
        let old = self.without_auto(config).unwrap_or_else(|| Look::of(config));
        // What no profile holds would be lost.
        if !self.all.iter().any(|p| p.look.shown(config) == old) {
            self.before = Some(old);
        }
        self.held = self.fitting(now).map(|p| p.name.clone());
        (self.auto, self.back) = (None, None);
        self.all[i].look.apply(config);
    }

    pub fn has_before(&self) -> bool {
        self.before.is_some()
    }

    /// Brings back what was there before a profile was chosen.
    pub fn go_back(&mut self, config: &mut Config, now: &Now) {
        if let Some(look) = self.before.take() {
            self.held = self.fitting(now).map(|p| p.name.clone());
            (self.auto, self.back) = (None, None);
            look.apply(config);
        }
    }

    /// Follows the rules. Returns whether something was changed.
    pub fn follow(&mut self, config: &mut Config, now: &Now) -> bool {
        let wanted = self.fitting(now).map(|p| p.name.clone());
        if self.held.is_some() {
            if self.held == wanted {
                return false;
            }
            self.held = None;
        }
        if self.auto == wanted {
            return false;
        }
        let base = if self.auto.is_some() { self.without_auto(config) } else { Some(Look::of(config)) };
        match self.look_of(wanted.as_ref()).cloned() {
            Some(look) => {
                self.back = base;
                look.apply(config);
            }
            None => {
                if let Some(look) = base {
                    look.apply(config);
                }
                self.back = None;
            }
        }
        self.auto = wanted;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Card, Task};

    fn at(hour: u32, app: &str) -> Now {
        Now { hour, on_battery: false, app: app.into() }
    }

    fn card(id: u32, tasks: &[&str]) -> Card {
        let tasks = tasks.iter().map(|t| Task { text: (*t).into(), done: false }).collect();
        Card { id, kind: CardKind::Tasks, display: String::new(), x: 0.0, y: 0.0, w: 3, h: 4, tasks }
    }

    #[test]
    fn rules() {
        let night = Rule { hours: Some((22, 6)), ..Default::default() };
        assert!(night.fits(&at(23, "")) && night.fits(&at(5, "")) && !night.fits(&at(6, "")) && !night.fits(&at(12, "")));
        let game = Rule { app: "Game.exe".into(), on_battery: true, ..Default::default() };
        assert!(!game.fits(&at(1, "game.exe")) && game.fits(&Now { on_battery: true, ..at(1, "game.exe") }));
        assert!(!Rule::default().fits(&at(1, "")), "without a rule it never comes by itself");
    }

    #[test]
    fn it_comes_goes_and_gives_way_to_the_user() {
        let mut config = Config::default();
        let mut p = Profiles::default();
        config.taskbar.height = 44.0;
        p.add("game", &config);
        p.all[0].rule.app = "game.exe".into();
        config.taskbar.height = 60.0;
        config.taskbar.replace_windows_taskbar = true;
        assert!(!p.follow(&mut config, &at(1, "x.exe")) && p.follow(&mut config, &at(1, "game.exe")));
        assert!(config.taskbar.height == 44.0 && config.taskbar.replace_windows_taskbar, "how Windows works stays");
        assert!(!p.follow(&mut config, &at(1, "game.exe")) && p.follow(&mut config, &at(1, "x.exe")));
        assert_eq!(config.taskbar.height, 60.0);
        // Changed while it was there: that stays, and everything else goes back.
        config.appearance.oled_black = true;
        p.follow(&mut config, &at(1, "game.exe"));
        config.appearance.mode = crate::config::Mode::Dark;
        assert!(!config.appearance.oled_black);
        p.follow(&mut config, &at(1, "x.exe"));
        assert!(config.taskbar.height == 60.0 && config.appearance.oled_black && config.appearance.mode == crate::config::Mode::Dark);
        p.follow(&mut config, &at(1, "game.exe"));
        config.taskbar.height = 70.0;
        p.follow(&mut config, &at(1, "x.exe"));
        assert!(config.taskbar.height == 70.0 && config.appearance.oled_black);
        // Chosen by hand although a rule fits: it stays until that rule has ended once.
        p.add("mine", &config);
        p.follow(&mut config, &at(1, "game.exe"));
        p.choose(1, &mut config, &at(1, "game.exe"));
        assert!(!p.follow(&mut config, &at(1, "game.exe")) && config.taskbar.height == 70.0);
        p.follow(&mut config, &at(1, "x.exe"));
        assert!(p.follow(&mut config, &at(1, "game.exe")) && config.taskbar.height == 44.0);
        assert_eq!(toml::from_str::<Profiles>(&toml::to_string(&p).unwrap()).unwrap(), p);
    }

    #[test]
    fn nothing_that_is_not_in_a_profile_gets_lost() {
        let mut config = Config::default();
        let mut p = Profiles::default();
        config.wallpaper.enabled = true;
        config.taskbar.set_shown(Widget::Clipboard, true);
        p.add("a", &config);
        config.wallpaper.enabled = false;
        config.taskbar.set_shown(Widget::Clipboard, false);
        config.taskbar.set_shown(Widget::Notifications, true);
        config.taskbar.pinned = Some(vec!["x".into()]);
        config.taskbar.height = 66.0;
        let was = config.clone();
        p.choose(0, &mut config, &Now::default());
        assert!(!config.wallpaper.enabled && !config.taskbar.shows(Widget::Clipboard) && config.taskbar.shows(Widget::Notifications));
        assert!(config.taskbar.pinned == was.taskbar.pinned && config.taskbar.height != 66.0 && p.is_shown(0, &config));
        assert!(p.has_before());
        p.go_back(&mut config, &Now::default());
        assert_eq!(config.taskbar.height, 66.0);
        // Removed while it is there by itself.
        p.all[0].rule.app = "g.exe".into();
        p.follow(&mut config, &at(1, "g.exe"));
        assert!(config.taskbar.height != 66.0);
        p.remove(0, &mut config);
        assert!(config.taskbar.height == 66.0 && !p.has_rules());
        // Whatever stands in the file.
        let mut look = Look::of(&config);
        look.taskbar.height = f32::NAN;
        look.taskbar.replace_windows_taskbar = true;
        let look = look.repaired();
        assert!(look.taskbar.height == 56.0 && !look.taskbar.replace_windows_taskbar);
    }

    #[test]
    fn tasks_are_never_lost_and_never_in_a_profile() {
        let mut config = Config::default();
        let mut p = Profiles::default();
        p.add("empty", &config);
        config.desktop.cards = vec![card(1, &["work"]), card(2, &["shopping"])];
        p.add("two", &config);
        assert!(!toml::to_string(&p).unwrap().contains("shopping"));
        let was = config.desktop.clone();
        p.choose(0, &mut config, &Now::default());
        assert_eq!((config.desktop.cards.len(), config.desktop.parked.len()), (0, 2));
        p.choose(1, &mut config, &Now::default());
        assert_eq!(config.desktop, was, "each list is where it was");
    }
}
