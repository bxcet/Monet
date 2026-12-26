//! Prayer times, Hijri date, qibla and mosque timetables. Pure computation; see `docs/prayer-times.md`.

mod hijri;
mod solar;
mod timetable;

pub use hijri::{HIJRI_MONTHS, hijri};
pub use solar::{qibla, times};
pub use timetable::Timetable;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    pub fn next(self) -> Self {
        Self::from_days(self.days() + 1)
    }

    pub fn previous(self) -> Self {
        Self::from_days(self.days() - 1)
    }

    /// Days since 1970-01-01, proleptic Gregorian (Howard Hinnant's `days_from_civil`).
    fn days(self) -> i64 {
        let (m, d) = (i64::from(self.month), i64::from(self.day));
        let y = i64::from(self.year) - i64::from(m <= 2);
        let yoe = y.rem_euclid(400);
        let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2).div_euclid(5) + d - 1;
        y.div_euclid(400) * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
    }

    fn from_days(days: i64) -> Self {
        let z = days + 719_468;
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + z.div_euclid(146_097) * 400 + i64::from(month <= 2);
        Self { year: year as i32, month: month as u32, day: (doy - (153 * mp + 2) / 5 + 1) as u32 }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Method {
    #[default]
    MuslimWorldLeague,
    Egyptian,
    Karachi,
    UmmAlQura,
    Isna,
    Dubai,
    Kuwait,
    Qatar,
    Singapore,
    Tehran,
    Turkey,
    France,
    Russia,
}

impl Method {
    pub const ALL: [(Method, &'static str); 13] = [
        (Method::MuslimWorldLeague, "Muslim World League"),
        (Method::Egyptian, "Egyptian General Authority of Survey"),
        (Method::Karachi, "University of Islamic Sciences, Karachi"),
        (Method::UmmAlQura, "Umm al-Qura, Makkah"),
        (Method::Isna, "Islamic Society of North America (ISNA)"),
        (Method::Dubai, "Dubai (UAE)"),
        (Method::Kuwait, "Kuwait"),
        (Method::Qatar, "Qatar"),
        (Method::Singapore, "Singapore (MUIS)"),
        (Method::Tehran, "Institute of Geophysics, Tehran"),
        (Method::Turkey, "Turkey (Diyanet)"),
        (Method::France, "Musulmans de France (UOIF), 12 degrees"),
        (Method::Russia, "Spiritual Administration of Muslims of Russia"),
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Asr {
    #[default]
    Standard,
    Hanafi,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HighLatitude {
    #[default]
    MiddleOfNight,
    SeventhOfNight,
    AngleBased,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Settings {
    pub method: Method,
    pub asr: Asr,
    pub high_latitude: HighLatitude,
    /// Minutes added to each time, in the order of `Prayer::ALL`.
    pub adjust: [i32; 6],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prayer {
    Fajr,
    Sunrise,
    Dhuhr,
    Asr,
    Maghrib,
    Isha,
}

impl Prayer {
    pub const ALL: [Prayer; 6] = [Prayer::Fajr, Prayer::Sunrise, Prayer::Dhuhr, Prayer::Asr, Prayer::Maghrib, Prayer::Isha];

    pub fn name(self) -> &'static str {
        ["Fajr", "Sunrise", "Dhuhr", "Asr", "Maghrib", "Isha"][self as usize]
    }
}

#[cfg(test)]
mod tests;
