//! Local time and the user's regional formats.

use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Globalization::{ENUM_DATE_FORMATS_FLAGS, GetDateFormatEx, GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_RETURN_NUMBER},
        System::SystemInformation::GetLocalTime,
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
    fn calendar_maths() {
        assert_eq!(weekday(2026, 12, 26), 6);
        assert_eq!(weekday(2000, 2, 29), 2);
        assert_eq!((days_in_month(2024, 2), days_in_month(1900, 2), days_in_month(2026, 12)), (29, 28, 31));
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
