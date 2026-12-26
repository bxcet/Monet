use std::collections::BTreeMap;

use crate::{Date, Prayer};

/// A mosque's own timetable, read from CSV.
#[derive(Debug)]
pub struct Timetable {
    /// Keyed by (year, month, day); the year is None for a table that repeats every year.
    rows: BTreeMap<(Option<i32>, u32, u32), [Option<i32>; 6]>,
}

/// Header spellings, in the order of `Prayer::ALL`.
const NAMES: [&[&str]; 6] =
    [&["fajr"], &["sunrise", "shuruq"], &["dhuhr", "zuhr", "zohr"], &["asr"], &["maghrib", "magrib"], &["isha", "ishaa", "esha"]];

impl Timetable {
    /// The error is a message for the user and names the line.
    pub fn parse(csv: &str) -> Result<Self, String> {
        let csv = csv.trim_start_matches('\u{feff}');
        let mut lines = csv.lines().enumerate().filter(|(_, l)| !l.trim().is_empty());
        let (header_line, header) = lines.next().ok_or("Line 1: the file is empty.")?;
        // Spreadsheets in many locales export with semicolons or tabs.
        let separator = [',', ';', '\t'].into_iter().max_by_key(|&c| header.matches(c).count()).unwrap_or(',');
        let cells = |line: &str| -> Vec<String> { line.split(separator).map(|c| c.trim().trim_matches('"').trim().to_owned()).collect() };

        let header: Vec<String> = cells(header).iter().map(|c| c.to_ascii_lowercase()).collect();
        let column = |names: &[&str]| header.iter().position(|h| names.contains(&h.as_str()));
        let date = column(&["date"]);
        let month_day = column(&["month"]).zip(column(&["day"]));
        let columns = NAMES.map(column);
        let missing = |what: &str| format!("Line {}: there is no \"{what}\" column.", header_line + 1);
        if date.is_none() && month_day.is_none() {
            return Err(missing("date"));
        }
        for (i, prayer) in Prayer::ALL.into_iter().enumerate() {
            if columns[i].is_none() && prayer != Prayer::Sunrise {
                return Err(missing(NAMES[i][0]));
            }
        }

        let mut rows = BTreeMap::new();
        for (index, line) in lines {
            let fail = |message: String| format!("Line {}: {message}", index + 1);
            let row = cells(line);
            let cell = |i: usize| row.get(i).map_or("", String::as_str);
            let key = match (date, month_day) {
                (Some(i), _) => parse_date(cell(i)),
                (None, Some((m, d))) => valid(None, number(cell(m)), number(cell(d))),
                (None, None) => None,
            }
            .ok_or_else(|| fail("the date is not valid. Use YYYY-MM-DD or DD/MM/YYYY.".into()))?;

            let mut times = [None; 6];
            let mut previous = None;
            for (i, prayer) in Prayer::ALL.into_iter().enumerate() {
                let text = columns[i].map_or("", cell);
                if text.is_empty() && prayer == Prayer::Sunrise {
                    continue;
                }
                let mut time =
                    parse_time(text).ok_or_else(|| fail(format!("\"{}\" is not a time for {}.", shorten(text), prayer.name())))?;
                // Isha after midnight.
                if prayer == Prayer::Isha && time < 6 * 60 {
                    time += 24 * 60;
                }
                // Catches 12-hour times written without am/pm, which would otherwise be read as morning.
                if previous.is_some_and(|p| time <= p) {
                    return Err(fail(format!(
                        "{} is not after the time before it. Write times as 24-hour (17:30) or with am/pm.",
                        prayer.name()
                    )));
                }
                previous = Some(time);
                times[i] = Some(time);
            }
            if rows.insert(key, times).is_some() {
                return Err(fail("this date appears twice.".into()));
            }
        }
        if rows.is_empty() {
            return Err("The file has a header but no days.".into());
        }
        Ok(Self { rows })
    }

    /// Minutes after local midnight, in the order of `Prayer::ALL`.
    pub fn get(&self, date: Date) -> Option<[Option<i32>; 6]> {
        let row = self.rows.get(&(Some(date.year), date.month, date.day));
        row.or_else(|| self.rows.get(&(None, date.month, date.day))).copied()
    }

    /// Number of days in the table.
    #[allow(clippy::len_without_is_empty)] // A parsed table is never empty.
    pub fn len(&self) -> usize {
        self.rows.len()
    }
}

fn shorten(text: &str) -> String {
    text.chars().take(20).collect()
}

fn number(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

fn valid(year: Option<i32>, month: Option<u32>, day: Option<u32>) -> Option<(Option<i32>, u32, u32)> {
    let (month, day) = (month?, day?);
    let leap = year.is_none_or(|y| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0));
    let length = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 28 + u32::from(leap),
        _ => return None,
    };
    (1..=length).contains(&day).then_some((year, month, day))
}

fn parse_date(text: &str) -> Option<(Option<i32>, u32, u32)> {
    let separator = if text.contains('/') { '/' } else { '-' };
    let parts: Vec<&str> = text.split(separator).collect();
    let [a, b, c] = parts[..] else { return None };
    let (year, month, day) = if separator == '-' { (a, b, c) } else { (c, b, a) };
    if year.len() != 4 {
        return None;
    }
    valid(Some(number(year)? as i32), number(month), number(day))
}

/// "17:30", "17:30:00", "5:30 pm", "5:30p.m.".
fn parse_time(text: &str) -> Option<i32> {
    let text = text.to_ascii_lowercase().replace([' ', '.', '\u{a0}'], "");
    let (clock, pm) = match (text.strip_suffix("am"), text.strip_suffix("pm")) {
        (Some(c), _) => (c, Some(false)),
        (_, Some(c)) => (c, Some(true)),
        _ => (text.as_str(), None),
    };
    let mut parts = clock.split(':');
    let hour = number(parts.next()?)?;
    let minute = parts.next()?;
    if minute.len() != 2 || parts.next().is_some_and(|s| number(s).is_none_or(|s| s > 59)) || parts.next().is_some() {
        return None;
    }
    let minute = number(minute).filter(|&m| m < 60)?;
    let hour = match pm {
        Some(pm) if (1..=12).contains(&hour) => hour % 12 + if pm { 12 } else { 0 },
        None if hour < 24 => hour,
        _ => return None,
    };
    Some((hour * 60 + minute) as i32)
}
