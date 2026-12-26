use super::*;

fn date(year: i32, month: u32, day: u32) -> Date {
    Date { year, month, day }
}

/// `expected` is "H:MM" x 6 on a 24-hour clock, or "-" to skip one.
#[track_caller]
fn check(method: Method, asr: Asr, (lat, lon): (f64, f64), when: (i32, u32, u32), offset_hours: i32, expected: &str, tolerance: i32) {
    let settings = Settings { method, asr, ..Settings::default() };
    let place = Place { latitude: lat, longitude: lon };
    let got = times(date(when.0, when.1, when.2), place, &settings, offset_hours * 60).unwrap();
    for ((time, want), prayer) in got.into_iter().zip(expected.split(' ')).zip(Prayer::ALL) {
        if let Some((h, m)) = want.split_once(':') {
            let want = h.parse::<i32>().unwrap() * 60 + m.parse::<i32>().unwrap();
            assert!(
                (time - want).abs() <= tolerance,
                "{method:?} {when:?} {} got {}:{:02}, want {h}:{m}",
                prayer.name(),
                time / 60,
                time % 60
            );
        }
    }
}

use Asr::{Hanafi, Standard};
use Method::*;

// Official: Turkish Diyanet, Istanbul, https://namazvakitleri.diyanet.gov.tr/en-US/9541 (read 2026-12-26).
#[test]
fn diyanet_istanbul() {
    let p = (41.0082, 28.9784);
    for (when, want) in [
        ((2026, 12, 27), "6:49 8:21 13:10 15:28 17:49 19:16"),
        ((2027, 2, 15), "6:27 7:52 13:23 16:16 18:44 20:04"),
        ((2027, 3, 21), "5:35 7:00 13:17 16:41 19:23 20:43"),
        ((2027, 6, 21), "3:24 5:25 13:11 17:11 20:47 22:38"),
        ((2027, 9, 23), "5:20 6:45 13:02 16:26 19:08 20:28"),
        ((2027, 12, 21), "6:46 8:18 13:07 15:25 17:45 19:12"),
    ] {
        check(Turkey, Standard, p, when, 3, want, 2);
    }
}

// The rows below are from the timetables collected in batoulapps/adhan-js, Shared/Times (MIT licence,
// Copyright (c) 2016 Batoul Apps), each of which names its publisher.
#[test]
fn published_timetables() {
    // ummulqura.org.sa; 2016-07-08 follows Ramadan.
    let makkah = (21.427009, 39.828685);
    check(UmmAlQura, Standard, makkah, (2016, 1, 5), 3, "5:38 7:00 12:26 15:31 17:52 19:22", 1);
    check(UmmAlQura, Standard, makkah, (2016, 7, 8), 3, "4:18 5:45 12:26 15:43 19:07 20:37", 1);
    // muis.gov.sg
    let singapore = (1.370844612058886, 103.80145644060552);
    check(Singapore, Standard, singapore, (2020, 1, 1), 8, "5:44 7:07 13:10 16:34 19:10 20:25", 1);
    check(Singapore, Standard, singapore, (2020, 6, 21), 8, "5:37 7:01 13:08 16:33 19:13 20:28", 1);
    // awqaf.gov.ae
    let dubai = (25.07725, 55.30927);
    check(Dubai, Standard, dubai, (2026, 1, 1), 4, "5:42 7:00 12:25 15:22 17:44 19:03", 1);
    check(Dubai, Standard, dubai, (2026, 4, 12), 4, "4:40 5:56 12:22 15:50 18:43 20:00", 1);
    // Diyanet via yenisafak.com
    let ankara = (39.939382, 32.819713);
    check(Turkey, Standard, ankara, (2019, 1, 1), 3, "6:33 8:03 12:57 15:20 17:40 19:05", 2);
    check(Turkey, Standard, ankara, (2019, 6, 15), 3, "3:17 5:12 12:54 16:51 20:26 22:12", 2);
    // Kuwait Prayer Times app
    let kuwait = (29.370865, 47.979139);
    check(Kuwait, Standard, kuwait, (2016, 1, 1), 3, "5:18 6:42 11:51 14:42 17:01 18:23", 2);
    check(Kuwait, Standard, kuwait, (2016, 7, 1), 3, "3:16 4:52 11:52 15:26 18:52 20:23", 2);
    // islam.gov.qa
    let doha = (25.283897, 51.52877);
    check(Qatar, Standard, doha, (2016, 1, 1), 3, "4:58 6:19 11:37 14:35 16:55 18:25", 1);
    check(Qatar, Standard, doha, (2016, 7, 1), 3, "3:18 4:47 11:38 15:01 18:28 19:58", 1);
    // praytimes.org (computed, not an official table). Iran is UTC+3:30, so no `check` here.
    let settings = Settings { method: Tehran, ..Settings::default() };
    let place = Place { latitude: 35.715298, longitude: 51.404343 };
    assert_eq!(times(date(2018, 3, 1), place, &settings, 210), Some([311, 395, 737, 930, 1097, 1144]));
}

// No official table used here: values from api.aladhan.com, an independent calculator (2025).
// Its Dhuhr lacks the 1 minute added by these methods, hence the tolerance of 1.
#[test]
fn independent_calculator() {
    let (new_york, sydney) = ((40.7128, -74.006), (-33.8688, 151.2093));
    check(Isna, Standard, new_york, (2025, 3, 21), -4, "5:42 6:57 13:03 16:29 19:10 20:25", 1);
    check(Isna, Standard, new_york, (2025, 6, 21), -4, "3:45 5:25 12:58 16:58 20:31 22:11", 1);
    check(MuslimWorldLeague, Standard, sydney, (2025, 6, 21), 10, "5:31 7:00 11:57 14:36 16:54 18:18", 1);
    // Date line: UTC+13 at 171 degrees west.
    check(MuslimWorldLeague, Standard, (-13.8333, -171.7667), (2025, 6, 21), 13, "5:33 6:50 12:29 15:44 18:08 19:20", 1);
    check(France, Standard, (48.8566, 2.3522), (2025, 6, 21), 2, "4:04 5:47 13:52 18:10 21:58 23:41", 1);
    let ushuaia = (-54.8019, -68.303);
    check(MuslimWorldLeague, Standard, ushuaia, (2025, 6, 21), -3, "7:42 9:59 13:35 14:58 17:11 19:21", 1);
}

// Sunrise, solar noon (plus the method's 1 minute) and sunset from the US Naval Observatory,
// https://aa.usno.navy.mil/api/rstt/oneday.
#[test]
fn usno() {
    for (place, when, offset, want) in [
        ((59.9139, 10.7522), (2025, 6, 21), 2, "- 3:54 13:20 - 22:44 -"),
        ((59.9139, 10.7522), (2025, 12, 21), 1, "- 9:18 12:16 - 15:12 -"),
        ((51.5074, -0.1278), (2025, 3, 30), 1, "- 6:40 13:06 - 19:31 -"),
        ((40.7128, -74.006), (2025, 3, 9), -4, "- 7:17 13:07 - 18:57 -"),
        ((-33.8688, 151.2093), (2025, 9, 21), 10, "- 5:46 11:49 - 17:51 -"),
        ((-54.8019, -68.303), (2025, 12, 21), -3, "- 4:52 13:32 - 22:11 -"),
        ((1.87, -157.36), (2025, 1, 15), 14, "- 6:38 12:40 - 18:40 -"),
    ] {
        check(MuslimWorldLeague, Standard, place, when, offset, want, 1);
    }
}

#[test]
fn high_latitude_and_hanafi() {
    // Oslo in June: the sun never reaches 18 degrees, so each rule takes a share of the night (22:44 to 3:54).
    // The values agree with api.aladhan.com to the minute, within 1.
    let oslo = Place { latitude: 59.9139, longitude: 10.7522 };
    for (rule, fajr, isha) in
        [(HighLatitude::MiddleOfNight, 79, 1519), (HighLatitude::SeventhOfNight, 190, 1408), (HighLatitude::AngleBased, 141, 1452)]
    {
        let t = times(date(2025, 6, 21), oslo, &Settings { high_latitude: rule, ..Settings::default() }, 120).unwrap();
        assert!((t[0] - fajr).abs() <= 1 && (t[5] - isha).abs() <= 1, "{rule:?} {t:?}");
    }
    let karachi = Place { latitude: 24.8607, longitude: 67.0011 };
    let asr = |asr| times(date(2025, 6, 21), karachi, &Settings { asr, ..Settings::default() }, 300).unwrap()[3];
    assert!(asr(Hanafi) - asr(Standard) > 45);
    // Polar day, and places off the globe.
    let tromso = Place { latitude: 69.65, longitude: 18.96 };
    assert_eq!(times(date(2025, 6, 21), tromso, &Settings::default(), 120), None);
    assert_eq!(times(date(2025, 6, 21), Place { latitude: f64::NAN, longitude: 0.0 }, &Settings::default(), 0), None);
}

#[test]
fn ramadan_and_adjustments() {
    let makkah = Place { latitude: 21.4225, longitude: 39.8262 };
    let settings = Settings { method: UmmAlQura, ..Settings::default() };
    let gap = |d| times(d, makkah, &settings, 180).map(|t| t[5] - t[4]).unwrap();
    assert_eq!([gap(date(2025, 2, 28)), gap(date(2025, 3, 1)), gap(date(2025, 3, 30))], [90, 120, 90]);

    let base = times(date(2025, 1, 1), makkah, &settings, 180).unwrap();
    let moved = times(date(2025, 1, 1), makkah, &Settings { adjust: [1, 2, 3, 4, 5, -6], ..settings }, 180).unwrap();
    assert_eq!(std::array::from_fn(|i| moved[i] - base[i]), [1, 2, 3, 4, 5, -6]);
}

#[test]
fn ordered_all_year() {
    let latitudes = [-66.0, -54.8, -33.9, -13.8, 0.0, 21.4, 41.0, 55.8, 59.9, 65.0, 66.0, 68.0, 78.0, 89.9];
    let rules = [HighLatitude::MiddleOfNight, HighLatitude::SeventhOfNight, HighLatitude::AngleBased];
    for latitude in latitudes {
        let mut day = date(2024, 1, 1);
        while day.year == 2024 {
            for (method, _) in Method::ALL {
                for high_latitude in rules {
                    let settings = Settings { method, high_latitude, ..Settings::default() };
                    if let Some(t) = times(day, Place { latitude, longitude: 10.0 }, &settings, 60) {
                        assert!(t.is_sorted(), "{method:?} {high_latitude:?} {latitude} {day:?} {t:?}");
                    }
                }
            }
            day = day.next();
        }
    }
}

#[test]
fn no_panic_anywhere() {
    let mut day = date(1900, 1, 1);
    let mut latitude = -90;
    while day.year < 2200 {
        let settings = Settings { method: UmmAlQura, asr: Hanafi, ..Settings::default() };
        times(day, Place { latitude: f64::from(latitude), longitude: 180.0 }, &settings, 840);
        hijri(day, -2);
        latitude = if latitude == 90 { -90 } else { latitude + 1 };
        day = day.next();
    }
    hijri(date(2025, 1, 1), i32::MIN);
    hijri(date(2025, 1, 1), i32::MAX);
}

#[test]
fn calendar_arithmetic() {
    assert_eq!(date(2024, 2, 28).next(), date(2024, 2, 29));
    assert_eq!(date(2100, 2, 28).next(), date(2100, 3, 1));
    assert_eq!(date(2025, 1, 1).previous(), date(2024, 12, 31));
}

// Umm al-Qura dates as announced; the month table also agrees with api.aladhan.com (method UAQ)
// on the sampled months.
#[test]
fn known_hijri_dates() {
    for (when, want) in [
        (date(2018, 9, 11), (1440, 1, 1)),
        (date(2023, 3, 23), (1444, 9, 1)),
        (date(2024, 3, 11), (1445, 9, 1)),
        (date(2024, 6, 16), (1445, 12, 10)),
        (date(2025, 3, 1), (1446, 9, 1)),
        (date(2025, 3, 30), (1446, 10, 1)),
        (date(2025, 6, 26), (1447, 1, 1)),
        (date(2026, 2, 18), (1447, 9, 1)),
        (date(2029, 8, 11), (1451, 4, 1)),
        (date(2030, 5, 3), (1452, 1, 1)),
    ] {
        assert_eq!(hijri(when, 0), want, "{when:?}");
    }
    assert_eq!(hijri(date(2025, 3, 1), -1), (1446, 8, 29));
    // Outside the table (tabular): 1 Muharram 1 and 1 Muharram 1400.
    assert_eq!(hijri(date(622, 7, 19), 0), (1, 1, 1));
    assert_eq!(hijri(date(1979, 11, 21), 0), (1400, 1, 1));
}

#[test]
fn hijri_advances_one_day_at_a_time() {
    let (mut day, mut last) = (date(2018, 9, 1), hijri(date(2018, 8, 31), 0));
    while day.year < 2080 {
        let now = hijri(day, 0);
        let next_day = now == (last.0, last.1, last.2 + 1);
        let next_month = now.2 == 1 && (now.0, now.1) == if last.1 == 12 { (last.0 + 1, 1) } else { (last.0, last.1 + 1) };
        // The two calendars may be a day apart where one hands over to the other.
        let handover = day == date(2018, 9, 11) || day == date(2077, 11, 17);
        assert!(next_day || next_month || handover, "{day:?} {last:?} {now:?}");
        (day, last) = (day.next(), now);
    }
}

// Values from https://api.aladhan.com/v1/qibla.
#[test]
fn qibla_bearings() {
    for ((latitude, longitude), want) in
        [((51.5074, -0.1278), 118.99), ((40.7128, -74.006), 58.48), ((-6.2088, 106.8456), 295.15), ((-33.8688, 151.2093), 277.50)]
    {
        let got = qibla(Place { latitude, longitude });
        assert!((got - want).abs() < 0.1, "{got} {want}");
    }
}

#[test]
fn timetable_with_dates() {
    let csv = "\u{feff}Date;Day;Fajr;Shuruq;Zohr;Asr;Magrib;Esha;Iqama\r\n\
               2025-06-21;Sat;1:19 am;3:54 AM;1:20 p.m.;17:43;22:44;12:19 am;x\r\n\r\n\
               \"22/06/2025\";Sun;01:19;;13:20;17:43:00;22:44;23:59;\r\n";
    let t = Timetable::parse(csv).unwrap();
    assert_eq!(t.len(), 2);
    assert_eq!(t.get(date(2025, 6, 21)), Some([79, 234, 800, 1063, 1364, 1459].map(Some)));
    assert_eq!(t.get(date(2025, 6, 22)).unwrap()[1], None);
    assert_eq!(t.get(date(2026, 6, 21)), None);
}

#[test]
fn timetable_repeating_and_errors() {
    let header = "isha,maghrib,asr,dhuhr,fajr,month,day\n";
    let t = Timetable::parse(&format!("{header}20:00,18:00,15:00,12:00,05:00,2,29\n")).unwrap();
    assert_eq!(t.get(date(2028, 2, 29)), Some([Some(300), None, Some(720), Some(900), Some(1080), Some(1200)]));

    let error = |row: &str| Timetable::parse(&format!("{header}{row}\n")).unwrap_err();
    // Bare 12-hour times must not be read as morning.
    assert!(error("8:00,6:00,3:00,12:00,5:00,1,1").starts_with("Line 2: Asr"));
    assert!(error("20:00,18:00,15:00,12:00,25:00,1,1").contains("not a time for Fajr"));
    assert!(error("20:00,18:00,15:00,12:00,05:00,2,30").contains("date"));
    assert!(error("20:00,18:00,15:00,12:00,05:00,1,1\n20:00,18:00,15:00,12:00,05:00,1,1").starts_with("Line 3"));
    assert!(Timetable::parse("date,fajr\n").unwrap_err().contains("dhuhr"));
    assert!(Timetable::parse(header).is_err());
}

#[test]
fn timetable_never_panics() {
    let pieces = [
        "date",
        "month",
        "day",
        "fajr",
        "dhuhr",
        "asr",
        "maghrib",
        "isha",
        ",",
        ";",
        "\n",
        "\"",
        ":",
        "/",
        "-",
        "am",
        "pm",
        "é",
        "\u{a0}",
        " ",
        "0",
        "1",
        "9",
        "99999999999999999999",
    ];
    let header = "date,fajr,dhuhr,asr,maghrib,isha\n";
    let mut seed = 1u64;
    for _ in 0..20_000 {
        let mut text = String::new();
        for _ in 0..40 {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            text.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
        }
        let _ = Timetable::parse(&text);
        let _ = Timetable::parse(&format!("{header}{text}"));
    }
}
