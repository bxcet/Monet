//! "When this happens, do that." Only what is listed here can happen: no programs and no scripts are started.
//!
//! A rule fires at the moment something becomes true, and not again while it stays true. So it never fights with the user.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum When {
    Time {
        hour: u32,
        minute: u32,
    },
    Sunrise,
    Sunset,
    BatteryBelow {
        percent: u32,
    },
    Unplugged,
    PluggedIn,
    /// The first window of a program, by its file name.
    AppOpens {
        app: String,
    },
    AppCloses {
        app: String,
    },
    /// Something to hear with, by a part of its name.
    SoundDevice {
        name: String,
    },
    Displays {
        count: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Then {
    Dark,
    Light,
    Profile {
        name: String,
    },
    Notice {
        text: String,
    },
    Volume {
        percent: u32,
    },
    Mute,
    /// The first device with this in its name.
    Output {
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Auto {
    #[serde(default)]
    pub off: bool,
    pub when: When,
    pub then: Then,
}

impl Auto {
    /// Brings what somebody has written into the file into range.
    pub fn repair(&mut self) {
        match &mut self.when {
            When::Time { hour, minute } => (*hour, *minute) = ((*hour).min(23), (*minute).min(59)),
            When::BatteryBelow { percent } => *percent = (*percent).min(100),
            _ => {}
        }
        if let Then::Volume { percent } = &mut self.then {
            *percent = (*percent).min(100);
        }
    }
}

/// What rules look at.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// Minutes since some midnight long ago, in local time.
    pub minute: i64,
    /// Minutes of the day.
    pub sunrise: Option<i64>,
    pub sunset: Option<i64>,
    /// Unknown without a battery.
    pub battery: Option<u8>,
    pub unplugged: bool,
    /// File names in small letters.
    pub apps: HashSet<String>,
    pub outputs: Vec<String>,
    pub displays: usize,
}

/// A computer that slept through an hour still gets its evening theme. After longer the moment is gone.
const LATE: i64 = 3 * 60;

fn has(all: &[String], part: &str) -> bool {
    let part = part.trim().to_lowercase();
    !part.is_empty() && all.iter().any(|o| o.to_lowercase().contains(&part))
}

impl When {
    /// Whether it has become true between the two.
    pub fn happened(&self, old: &Facts, new: &Facts) -> bool {
        let passed = |minute: i64| {
            // The last time at which it was this late.
            let last = new.minute - (new.minute - minute).rem_euclid(1440);
            last > old.minute && new.minute - last <= LATE
        };
        let app = |facts: &Facts, app: &str| facts.apps.contains(&app.trim().to_lowercase());
        match self {
            When::Time { hour, minute } => passed(i64::from(hour * 60 + minute)),
            When::Sunrise => new.sunrise.is_some_and(passed),
            When::Sunset => new.sunset.is_some_and(passed),
            When::BatteryBelow { percent } => {
                let low = |f: &Facts| f.unplugged && f.battery.is_some_and(|b| u32::from(b) < *percent);
                low(new) && !low(old)
            }
            When::Unplugged => new.unplugged && !old.unplugged,
            When::PluggedIn => !new.unplugged && old.unplugged,
            When::AppOpens { app: name } => app(new, name) && !app(old, name),
            When::AppCloses { app: name } => !app(new, name) && app(old, name),
            When::SoundDevice { name } => has(&new.outputs, name) && !has(&old.outputs, name),
            When::Displays { count } => new.displays == *count && old.displays != *count,
        }
    }

    /// Minute of the day at which it is to be looked at again.
    fn minute(&self, facts: &Facts) -> Option<i64> {
        match self {
            When::Time { hour, minute } => Some(i64::from(hour * 60 + minute)),
            When::Sunrise => facts.sunrise,
            When::Sunset => facts.sunset,
            _ => None,
        }
    }

    pub fn words(&self) -> String {
        match self {
            When::Time { hour, minute } => format!("At {hour}:{minute:02}"),
            When::Sunrise => "At sunrise".into(),
            When::Sunset => "At sunset".into(),
            When::BatteryBelow { percent } => format!("When the battery falls below {percent}%"),
            When::Unplugged => "When unplugged".into(),
            When::PluggedIn => "When plugged in".into(),
            When::AppOpens { app } => format!("When {app} opens"),
            When::AppCloses { app } => format!("When {app} closes"),
            When::SoundDevice { name } => format!("When the sound device “{name}” appears"),
            When::Displays { count: 1 } => "When there is only one display".into(),
            When::Displays { count } => format!("When there are {count} displays"),
        }
    }
}

impl Then {
    pub fn words(&self) -> String {
        match self {
            Then::Dark => "dark theme".into(),
            Then::Light => "light theme".into(),
            Then::Profile { name } => format!("profile “{name}”"),
            Then::Notice { text } => format!("show “{text}”"),
            Then::Volume { percent } => format!("volume to {percent}%"),
            Then::Mute => "mute the sound".into(),
            Then::Output { name } => format!("play through “{name}”"),
        }
    }
}

/// Minutes until a rule has to be looked at because of the time. An hour at most, because the sun moves and clocks change.
pub fn wait(all: &[Auto], facts: &Facts) -> i64 {
    let left = |minute: i64| (minute - facts.minute - 1).rem_euclid(1440) + 1;
    all.iter().filter(|a| !a.off).filter_map(|a| a.when.minute(facts)).map(left).min().unwrap_or(60).min(60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: i64, hour: i64, minute: i64) -> Facts {
        Facts { minute: day * 1440 + hour * 60 + minute, sunset: Some(18 * 60), displays: 1, ..Default::default() }
    }

    #[test]
    fn moments_pass_once() {
        let t = When::Time { hour: 0, minute: 5 };
        assert!(t.happened(&at(1, 23, 59), &at(2, 0, 5)) && !t.happened(&at(2, 0, 5), &at(2, 0, 6)));
        assert!(!t.happened(&at(1, 23, 58), &at(1, 23, 59)));
        assert!(When::Sunset.happened(&at(1, 10, 0), &at(1, 19, 30)), "slept through it");
        assert!(!When::Sunset.happened(&at(1, 10, 0), &at(2, 9, 0)), "that was yesterday");
        assert!(!When::Sunset.happened(&at(1, 18, 0), &at(1, 18, 0)));
        let all = |when| [Auto { off: false, when, then: Then::Dark }];
        assert_eq!(
            (wait(&all(When::Sunset), &at(1, 17, 50)), wait(&all(When::Sunset), &at(1, 18, 0)), wait(&[], &at(1, 1, 0))),
            (10, 60, 60)
        );
    }

    #[test]
    fn things_that_come_and_go() {
        let none = at(1, 1, 1);
        let mut some = none.clone();
        some.apps.insert("game.exe".into());
        some.outputs.push("Headphones (WH-1000)".into());
        (some.battery, some.unplugged, some.displays) = (Some(19), true, 2);
        let game = || "Game.exe ".to_owned();
        let all = [
            When::AppOpens { app: game() },
            When::SoundDevice { name: "headphones".into() },
            When::BatteryBelow { percent: 20 },
            When::Unplugged,
            When::Displays { count: 2 },
        ];
        for w in &all {
            assert!(w.happened(&none, &some) && !w.happened(&some, &some) && !w.happened(&some, &none), "{w:?}");
        }
        assert!(When::AppCloses { app: game() }.happened(&some, &none) && When::PluggedIn.happened(&some, &none));
        assert!(!When::SoundDevice { name: "  ".into() }.happened(&none, &some), "nothing typed is not everything");
        for w in all {
            let rule = Auto { off: false, when: w, then: Then::Volume { percent: 30 } };
            #[derive(Serialize, Deserialize)]
            struct File {
                a: Vec<Auto>,
            }
            let text = toml::to_string(&File { a: vec![rule.clone()] }).unwrap();
            assert_eq!(toml::from_str::<File>(&text).unwrap().a, [rule]);
        }
    }
}
