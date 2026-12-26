use crate::Date;

pub const HIJRI_MONTHS: [&str; 12] = [
    "Muharram",
    "Safar",
    "Rabi al-Awwal",
    "Rabi al-Thani",
    "Jumada al-Ula",
    "Jumada al-Akhirah",
    "Rajab",
    "Shaban",
    "Ramadan",
    "Shawwal",
    "Dhu al-Qadah",
    "Dhu al-Hijjah",
];

const FIRST_YEAR: i32 = 1440;

/// Umm al-Qura month lengths for 1440-1500 AH: bit `m - 1` set means month `m` has 30 days.
/// Generated from .NET's `System.Globalization.UmAlQuraCalendar`.
#[rustfmt::skip]
const UMM_AL_QURA: [u16; 61] = [
    0x2ba, 0x5b5, 0x5aa, 0xd55, 0xa9a, 0x92e, 0x26e, 0x55d, 0xada, 0x6d4, 0x6a5, 0x54b, 0xa97, 0x54e, 0xaae, 0x5ac,
    0xba9, 0xd92, 0xb25, 0x64b, 0xcab, 0x55a, 0xb55, 0x6d2, 0xea5, 0xe4a, 0xa95, 0x52d, 0xaad, 0x36c, 0x759, 0x6d2,
    0x695, 0x52d, 0xa5b, 0x4ba, 0x9ba, 0x3b4, 0xb69, 0xb52, 0xaa6, 0x4b6, 0x96d, 0x2ec, 0x6d9, 0xeb2, 0xd54, 0xd2a,
    0xa56, 0x4ae, 0x96d, 0xd6a, 0xb54, 0xb29, 0xa93, 0x52b, 0xa57, 0x536, 0xab5, 0x6aa, 0xe93,
];

/// (year, month, day). `adjust_days` shifts the result to match a local moon sighting.
/// Umm al-Qura for 1440-1500 AH (2018-09-11 to 2077-11-16), the tabular calendar outside it.
pub fn hijri(date: Date, adjust_days: i32) -> (i32, u32, u32) {
    let days = date.days() + i64::from(adjust_days);
    // 2018-09-11 is 1 Muharram 1440.
    let mut rest = days - Date { year: 2018, month: 9, day: 11 }.days();
    if rest >= 0 {
        for (year, mask) in (FIRST_YEAR..).zip(UMM_AL_QURA) {
            for month in 1..=12 {
                let length = 29 + i64::from((mask >> (month - 1)) & 1);
                if rest < length {
                    return (year, month, rest as u32 + 1);
                }
                rest -= length;
            }
        }
    }
    tabular(days)
}

/// Arithmetic (civil epoch) calendar with a 30-year cycle.
fn tabular(days: i64) -> (i32, u32, u32) {
    // 1 Muharram 1 is 622-07-19 proleptic Gregorian.
    let d = days - Date { year: 622, month: 7, day: 19 }.days();
    let year_start = |y: i64| (y - 1) * 354 + (3 + 11 * y).div_euclid(30);
    let year = (30 * d + 10_646).div_euclid(10_631);
    let in_year = d - year_start(year);
    let month = (2 * in_year / 59 + 1).min(12);
    let day = in_year - (59 * (month - 1) + 1) / 2 + 1;
    (year as i32, month as u32, day as u32)
}
