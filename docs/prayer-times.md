# Prayer times

`crates/monet-prayer` computes the times locally. It can also read a mosque's own timetable from CSV.

## Calculation

The sun's declination and the equation of time follow Meeus, *Astronomical Algorithms*, chapters 25
and 28 (the NOAA calculator's formulae). They are evaluated at the time of each event. Sunrise and
sunset are at 0.8333 degrees below the horizon. Elevation above sea level is ignored. Asr is when a
shadow is the noon shadow plus one object length (Standard) or two (Hanafi).

| Method | Fajr | Isha | Minutes added |
|---|---|---|---|
| Muslim World League | 18° | 17° | Dhuhr +1 |
| Egyptian | 19.5° | 17.5° | Dhuhr +1 |
| Karachi | 18° | 18° | Dhuhr +1 |
| Umm al-Qura | 18.5° | 90 min after Maghrib, 120 in Ramadan | |
| ISNA | 15° | 15° | Dhuhr +1 |
| Dubai | 18.2° | 18.2° | Sunrise -3, Dhuhr +3, Asr +1, Maghrib +3 |
| Kuwait | 18° | 17.5° | |
| Qatar | 18° | 90 min after Maghrib | |
| Singapore | 20° | 18° | Dhuhr +1 |
| Tehran (Maghrib at 4.5°) | 17.7° | 14° | |
| Turkey | 18° | 17° | Sunrise -7, Dhuhr +5, Asr +4, Maghrib +7 |
| France (UOIF) | 12° | 12° | |
| Russia | 16° | 15° | |

Parameters and added minutes are those of the Adhan libraries
([adhan-swift](https://github.com/batoulapps/adhan-swift), `CalculationMethod`). France and Russia
are not in Adhan; their angles come only from the [Aladhan method list](https://api.aladhan.com/v1/methods).

## Rounding

Times are rounded to the nearest minute, as most published timetables are. Singapore rounds up,
which matches the MUIS timetable.

## High latitudes

The night runs from sunset to the next sunrise. Fajr is never earlier than sunrise minus a part of
the night, and Isha never later than sunset plus that part. The part is one half (middle of the
night, the default), one seventh, or angle / 60 (angle based). This also applies where the sun does
reach the angle. Intervals after Maghrib are not limited. Where the sun does not rise or set there
are no times.

## Hijri date

Umm al-Qura for 1440 to 1500 AH (11 September 2018 to 16 November 2077), from a table generated from
.NET's `UmAlQuraCalendar`. Outside that range the arithmetic (tabular) calendar is used. Either can
be a day or two away from a local moon sighting, which the day adjustment corrects. ICU's
`islamic-umalqura`, used by web browsers, differs from this table by one day in some months from
1451 AH.

## Measured deviations

Largest difference in minutes, compared on 26 December 2026.

Against published timetables:

| Method | Source | Days | Largest difference |
|---|---|---|---|
| Turkey | [Diyanet, Istanbul](https://namazvakitleri.diyanet.gov.tr/en-US/9541), 2026-27 | 370 | 1; Maghrib and Isha 2 |
| Turkey | Ankara, 2019 | 24 | 1; Isha 2 |
| Singapore | MUIS, 2020 | 366 | 1 |
| Dubai | UAE Awqaf, 2026 | 150 | 1 |
| Umm al-Qura | ummulqura.org.sa, Makkah, 2016 | 12 | 1 |
| Qatar | islam.gov.qa, Doha, 2016 | 12 | 1 |
| Kuwait | Kuwait Prayer Times app, 2016 | 12 | Fajr and Sunrise 2; others 1 |
| Tehran | praytimes.org (computed), 2018 | 12 | 1 |

Except for the Istanbul page, the data is from
[adhan-js](https://github.com/batoulapps/adhan-js/tree/master/Shared/Times) (MIT licence, Batoul Apps).

Muslim World League, Egyptian, Karachi, ISNA, France and Russia were **not** compared with an
official timetable, only with [Aladhan](https://aladhan.com/prayer-times-api), another calculator
(four months of 2025; Oslo, London, Cairo, Karachi, New York, Sydney, Ushuaia, Apia, Paris, Moscow).
After allowing for the added Dhuhr minute, all times agree within 1 except Asr, which differs by up
to 4 in Oslo and 3 in Moscow. In the Oslo case checked against
[JPL Horizons](https://ssd.jpl.nasa.gov/horizons/), the sun's altitude matched this crate's time.

Sunrise, noon and sunset agree within 1 minute with the
[US Naval Observatory](https://aa.usno.navy.mil/data/RS_OneDay) on seven sampled days.

## Why a mosque's timetable can differ

- Another method or another Asr school.
- Added safety minutes, or one table for a whole city or region.
- Elevation, or a different point for the same city.
- Its own high-latitude rule, or fixed times in summer.

Use the per-prayer adjustment, or import the mosque's timetable.

## Timetable CSV

A header row, then one row per day, separated by commas, semicolons or tabs.

- Date: a `date` column (`YYYY-MM-DD` or `DD/MM/YYYY`), or `month` and `day` columns for a table
  that repeats every year.
- Times: `fajr`, `sunrise` (optional), `dhuhr`, `asr`, `maghrib`, `isha`, in any order. Also
  accepted: `shuruq`, `zuhr`, `zohr`, `magrib`, `ishaa`, `esha`.
- 24-hour or am/pm. Times in a row must increase; an Isha before 06:00 counts as after midnight.
- Other columns are ignored.
