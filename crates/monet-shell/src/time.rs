//! Local time and the user's regional formats.

use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_RETURN_NUMBER},
        System::{
            SystemInformation::{GetLocalTime, GetSystemTime},
            Time::{DYNAMIC_TIME_ZONE_INFORMATION, EnumDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx},
        },
    },
    core::{HSTRING, PCWSTR},
};

use crate::config::Clock;

pub fn now() -> SYSTEMTIME {
    // SAFETY: no arguments.
    unsafe { GetLocalTime() }
}

pub fn time_text(t: &SYSTEMTIME, c: &Clock) -> String {
    let hour = if c.hours_24 { t.wHour } else { (t.wHour + 11) % 12 + 1 };
    let mut text = if c.hours_24 { format!("{hour:02}:{:02}", t.wMinute) } else { format!("{hour}:{:02}", t.wMinute) };
    if c.seconds {
        text += &format!(":{:02}", t.wSecond);
    }
    if !c.hours_24 {
        text += if t.wHour < 12 { " AM" } else { " PM" };
    }
    text
}

/// Formats a date with a Windows picture such as `ddd, d MMM`, in the user's language.
pub fn date_text(t: &SYSTEMTIME, picture: &str) -> String {
    let mut buffer = [0u16; 96];
    // SAFETY: the picture is null-terminated and the buffer length is passed by the slice.
    let len = unsafe {
        GetDateFormatEx(PCWSTR::null(), ENUM_DATE_FORMATS_FLAGS(0), Some(t), &HSTRING::from(picture), Some(&mut buffer), PCWSTR::null())
    };
    String::from_utf16_lossy(&buffer[..(len.max(1) - 1) as usize])
}

/// A time zone with the daylight saving rules of each year.
#[derive(Clone, Default)]
pub struct Zone(Option<DYNAMIC_TIME_ZONE_INFORMATION>);

impl Zone {
    /// The zone with a Windows key name such as `Romance Standard Time`. The computer's own zone for
    /// an empty or unknown name.
    pub fn named(name: &str) -> Self {
        let mut zone = DYNAMIC_TIME_ZONE_INFORMATION::default();
        let mut index = 0;
        // SAFETY: the structure lives through the call. The enumeration ends with an error code.
        while !name.is_empty() && unsafe { EnumDynamicTimeZoneInformation(index, &mut zone) } == 0 {
            let key = &zone.TimeZoneKeyName;
            let end = key.iter().position(|u| *u == 0).unwrap_or(key.len());
            if String::from_utf16_lossy(&key[..end]) == name {
                return Self(Some(zone));
            }
            index += 1;
        }
        Self(None)
    }

    fn local(&self, utc: &SYSTEMTIME) -> Option<SYSTEMTIME> {
        let mut local = SYSTEMTIME::default();
        // SAFETY: all structures live through the call. Null means the computer's zone.
        unsafe { SystemTimeToTzSpecificLocalTimeEx(self.0.as_ref().map(|z| &raw const *z), utc, &mut local) }.ok()?;
        Some(local)
    }

    pub fn now(&self) -> SYSTEMTIME {
        // SAFETY: no arguments.
        let utc = unsafe { GetSystemTime() };
        self.local(&utc).unwrap_or_else(now)
    }

    /// Difference to UTC on a date, in minutes.
    pub fn utc_offset(&self, year: i32, month: u32, day: u32) -> i32 {
        // At noon, because the clocks change at night.
        let noon = SYSTEMTIME { wYear: year as u16, wMonth: month as u16, wDay: day as u16, wHour: 12, ..Default::default() };
        let Some(local) = self.local(&noon) else { return 0 };
        let days = i32::from(local.wDay) - i32::from(noon.wDay);
        // On the last or first day of a month the difference jumps by about a month.
        let days = if days.abs() > 1 { -days.signum() } else { days };
        days * 1440 + (i32::from(local.wHour) - 12) * 60 + i32::from(local.wMinute)
    }

    /// Difference to UTC at this moment, in minutes.
    pub fn offset_now(&self) -> i32 {
        // SAFETY: no arguments.
        let utc = unsafe { GetSystemTime() };
        let Some(local) = self.local(&utc) else { return 0 };
        let days = i32::from(local.wDay) - i32::from(utc.wDay);
        let days = if days.abs() > 1 { -days.signum() } else { days };
        days * 1440 + (i32::from(local.wHour) - i32::from(utc.wHour)) * 60 + i32::from(local.wMinute) - i32::from(utc.wMinute)
    }

    /// Whether the clocks at the place show something else than the computer.
    pub fn is_elsewhere(&self) -> bool {
        let (here, there) = (now(), self.now());
        (here.wDay, here.wHour, here.wMinute / 15) != (there.wDay, there.wHour, there.wMinute / 15)
    }
}

/// Seconds since 1970, UTC.
/// Minutes since some midnight long ago, on the clock that this time is from.
pub fn minutes_ever(t: &SYSTEMTIME) -> i64 {
    // Days of the civil calendar, after Howard Hinnant.
    let (y, m, d) = (i64::from(t.wYear), i64::from(t.wMonth), i64::from(t.wDay));
    let y = if m <= 2 { y - 1 } else { y };
    let day = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d;
    day * 1440 + i64::from(t.wHour) * 60 + i64::from(t.wMinute)
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// The clock of this computer at a moment, with the daylight saving time that was in force then.
pub fn local(unix: i64) -> SYSTEMTIME {
    let utc = at_place(unix, 0);
    Zone::default().local(&utc).unwrap_or(utc)
}

/// The clock at a place whose local time is `offset` seconds ahead of UTC.
pub fn at_place(unix: i64, offset: i32) -> SYSTEMTIME {
    let local = unix + i64::from(offset);
    let (days, seconds) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    let (year, month, day) = civil(days);
    SYSTEMTIME {
        wYear: year as u16,
        wMonth: month as u16,
        wDay: day as u16,
        wHour: (seconds / 3600) as u16,
        wMinute: (seconds / 60 % 60) as u16,
        wSecond: (seconds % 60) as u16,
        ..Default::default()
    }
}

/// Date of a day number since 1 January 1970 (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, doy - (153 * mp + 2) / 5 + 1)
}

/// First day of the week in the user's region, 0 = Sunday.
pub fn first_weekday() -> u32 {
    let mut value = 0u32;
    // SAFETY: with LOCALE_RETURN_NUMBER the call writes one u32, which is two UTF-16 units.
    unsafe {
        let out = std::slice::from_raw_parts_mut((&raw mut value).cast::<u16>(), 2);
        GetLocaleInfoEx(PCWSTR::null(), LOCALE_IFIRSTDAYOFWEEK | LOCALE_RETURN_NUMBER, Some(out));
    }
    // Windows counts from Monday.
    (value + 1) % 7
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Day of the week, 0 = Sunday (Sakamoto's method).
pub fn weekday(year: i32, month: u32, day: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    ((y + y / 4 - y / 100 + y / 400 + T[month as usize - 1] + day as i32) % 7) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minutes_go_on_over_months_and_leap_days() {
        let at = |y, m, d, h, i| minutes_ever(&SYSTEMTIME { wYear: y, wMonth: m, wDay: d, wHour: h, wMinute: i, ..Default::default() });
        for (a, b) in
            [((2026, 12, 31), (2027, 1, 1)), ((2028, 2, 28), (2028, 2, 29)), ((2028, 2, 29), (2028, 3, 1)), ((2027, 2, 28), (2027, 3, 1))]
        {
            assert_eq!(at(b.0, b.1, b.2, 0, 1) - at(a.0, a.1, a.2, 23, 59), 2);
        }
    }

    #[test]
    fn calendar_maths() {
        assert_eq!(weekday(2026, 12, 26), 6);
        assert_eq!(weekday(2000, 2, 29), 2);
        assert_eq!((days_in_month(2024, 2), days_in_month(1900, 2), days_in_month(2026, 12)), (29, 28, 31));
    }

    #[test]
    fn zones_follow_their_daylight_saving_rules() {
        let offsets = |name: &str| {
            [(2026, 1, 15), (2026, 7, 15), (2026, 3, 31), (2026, 12, 1)].map(|(y, m, d)| Zone::named(name).utc_offset(y, m, d))
        };
        assert_eq!(offsets("Romance Standard Time"), [60, 120, 120, 60]);
        assert_eq!(offsets("GMT Standard Time"), [0, 60, 60, 0]);
        assert_eq!(offsets("Arab Standard Time"), [180; 4]);
        assert_eq!(offsets("Nepal Standard Time"), [345; 4]);
        assert_eq!(offsets("AUS Eastern Standard Time"), [660, 600, 660, 660]);
        assert_eq!(offsets("Dateline Standard Time"), [-720; 4]);
        assert_eq!(offsets("Line Islands Standard Time"), [840; 4]);
    }

    #[test]
    fn times_at_another_place() {
        let t = at_place(1_798_329_600, 3 * 3600 + 1800);
        assert_eq!((t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute), (2026, 12, 27, 3, 30));
        let t = at_place(951_782_400, -3600);
        assert_eq!((t.wYear, t.wMonth, t.wDay, t.wHour), (2000, 2, 28, 23));
    }

    #[test]
    fn midnight_and_noon_in_both_formats() {
        let at = |h| SYSTEMTIME { wHour: h, wMinute: 5, ..Default::default() };
        let c = |hours_24| Clock { hours_24, seconds: false, date: true };
        assert_eq!(time_text(&at(0), &c(false)), "12:05 AM");
        assert_eq!(time_text(&at(12), &c(false)), "12:05 PM");
        assert_eq!(time_text(&at(0), &c(true)), "00:05");
    }
}
