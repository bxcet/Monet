//! Profiles: how Monet looks and what is where, kept under a name. They can come and go by themselves.
//!
//! A profile holds nothing that changes how Windows works, gives consent, or belongs to the user, such as tasks.

use serde::{Deserialize, Serialize};

use crate::config::{Appearance, CardKind, Config, Desktop, Task, Taskbar, Wallpaper, write_atomic};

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

impl Look {
    fn of(config: &Config) -> Self {
        let mut look = Self {
            appearance: config.appearance.clone(),
            taskbar: config.taskbar.clone(),
            wallpaper: config.wallpaper.clone(),
            desktop: config.desktop.clone(),
        };
        look.taskbar.replace_windows_taskbar = false;
        look.desktop.icons.enabled = false;
        look.desktop.kept_tasks.clear();
        look.desktop.cards.iter_mut().for_each(|c| c.tasks.clear());
        look
    }

    fn apply(&self, config: &mut Config) {
        let (hide, icons) = (config.taskbar.replace_windows_taskbar, config.desktop.icons.enabled);
        // Tasks stay with their widget when it is still there. The others go to another one, or wait for the next.
        let mut tasks: Vec<(u32, Vec<Task>)> = config.desktop.cards.iter_mut().map(|c| (c.id, std::mem::take(&mut c.tasks))).collect();
        let mut rest = std::mem::take(&mut config.desktop.kept_tasks);
        let new = self.clone();
        (config.appearance, config.taskbar, config.wallpaper, config.desktop) = (new.appearance, new.taskbar, new.wallpaper, new.desktop);
        (config.taskbar.replace_windows_taskbar, config.desktop.icons.enabled) = (hide, icons);
        for card in config.desktop.cards.iter_mut().filter(|c| c.kind == CardKind::Tasks) {
            if let Some(t) = tasks.iter_mut().find(|t| t.0 == card.id) {
                card.tasks = std::mem::take(&mut t.1);
            }
        }
        tasks.into_iter().for_each(|mut t| rest.append(&mut t.1));
        match config.desktop.cards.iter_mut().find(|c| c.kind == CardKind::Tasks) {
            Some(card) => card.tasks.append(&mut rest),
            None => config.desktop.kept_tasks = rest,
        }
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
        let hours =
            self.hours.is_none_or(|(from, to)| if from <= to { (from..to).contains(&now.hour) } else { now.hour >= from || now.hour < to });
        let app = self.app.trim();
        !self.is_empty() && hours && (!self.on_battery || now.on_battery) && (app.is_empty() || app.eq_ignore_ascii_case(&now.app))
    }

    pub fn words(&self) -> String {
        let mut all = vec![];
        if let Some((from, to)) = self.hours {
            all.push(format!("from {from}:00 to {to}:00"));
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
    pub all: Vec<Profile>,
}

impl Profiles {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(monet_recovery::state_dir().join(FILE)).unwrap_or_default();
        toml::from_str(&text).unwrap_or_else(|error| {
            monet_recovery::log(&format!("{FILE} is damaged, a copy is in profiles.broken.toml: {error}"));
            let _ = write_atomic("profiles.broken.toml", &text);
            Self::default()
        })
    }

    pub fn save(&self) {
        if let Err(error) = toml::to_string(self).map_err(std::io::Error::other).and_then(|t| write_atomic(FILE, &t)) {
            monet_recovery::log(&format!("could not save {FILE}: {error}"));
        }
    }

    pub fn has_rules(&self) -> bool {
        self.auto.is_some() || self.all.iter().any(|p| !p.rule.is_empty())
    }

    /// Everything is as this profile says.
    pub fn is_shown(&self, i: usize, config: &Config) -> bool {
        self.all.get(i).is_some_and(|p| p.look == Look::of(config))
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

    pub fn remove(&mut self, i: usize) {
        let gone = self.all.remove(i).name;
        for name in [&mut self.auto, &mut self.held] {
            name.take_if(|n| *n == gone);
        }
    }

    fn fitting(&self, now: &Now) -> Option<&Profile> {
        self.all.iter().find(|p| p.rule.fits(now))
    }

    /// The user wants this one, whatever the rules say.
    pub fn choose(&mut self, i: usize, config: &mut Config, now: &Now) {
        self.held = self.fitting(now).map(|p| p.name.clone());
        (self.auto, self.back) = (None, None);
        self.all[i].look.apply(config);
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
        let find = |name: &Option<String>| self.all.iter().find(|p| Some(&p.name) == name.as_ref()).map(|p| p.look.clone());
        let is = Look::of(config);
        // The user has changed something since it came. That is worth more than any rule.
        if self.auto.is_some() && find(&self.auto).is_some_and(|look| look != is) {
            (self.auto, self.back, self.held) = (None, None, wanted);
            return true;
        }
        let new = find(&wanted);
        if self.auto.is_none() {
            self.back = Some(is);
        }
        if let Some(look) = new.or_else(|| self.back.take()) {
            look.apply(config);
        }
        self.auto = wanted;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Card;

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
        // Changed while it was there: nothing is taken back.
        p.follow(&mut config, &at(1, "game.exe"));
        config.taskbar.height = 70.0;
        p.follow(&mut config, &at(1, "x.exe"));
        assert_eq!(config.taskbar.height, 70.0);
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
    fn tasks_are_never_lost_and_never_in_a_profile() {
        let mut config = Config::default();
        let mut p = Profiles::default();
        p.add("empty", &config);
        config.desktop.cards = vec![card(1, &["a"]), card(2, &["b"])];
        p.add("two", &config);
        assert!(!toml::to_string(&p).unwrap().contains("text"));
        let words = |c: &Config| {
            let on = c.desktop.cards.iter().flat_map(|c| &c.tasks).chain(&c.desktop.kept_tasks);
            on.map(|t| t.text.clone()).collect::<Vec<_>>()
        };
        p.choose(0, &mut config, &Now::default());
        assert_eq!((config.desktop.cards.len(), words(&config)), (0, vec!["a".to_owned(), "b".to_owned()]));
        p.choose(1, &mut config, &Now::default());
        assert_eq!((config.desktop.cards.len(), words(&config).len(), config.desktop.kept_tasks.len()), (2, 2, 0));
    }
}
