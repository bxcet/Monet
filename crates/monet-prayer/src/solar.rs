//! Sun position after Meeus, Astronomical Algorithms ch. 25 and 28 (the NOAA calculator's formulae).

use crate::{Asr, Date, HighLatitude, Method, Place, Settings, hijri};

/// Refraction plus the sun's semidiameter.
const HORIZON: f64 = 0.8333;

enum Isha {
    Angle(f64),
    /// Minutes after maghrib.
    After(f64),
}

struct Params {
    fajr: f64,
    isha: Isha,
    /// Sun depression at maghrib; `HORIZON` is plain sunset.
    maghrib: f64,
    /// Minutes the authority itself adds to its published timetable.
    offset: [i32; 6],
}

fn params(method: Method) -> Params {
    use Method::*;
    let (fajr, isha) = match method {
        MuslimWorldLeague => (18.0, Isha::Angle(17.0)),
        Egyptian => (19.5, Isha::Angle(17.5)),
        Karachi => (18.0, Isha::Angle(18.0)),
        UmmAlQura => (18.5, Isha::After(90.0)),
        Isna => (15.0, Isha::Angle(15.0)),
        Dubai => (18.2, Isha::Angle(18.2)),
        Kuwait => (18.0, Isha::Angle(17.5)),
        Qatar => (18.0, Isha::After(90.0)),
        Singapore => (20.0, Isha::Angle(18.0)),
        Tehran => (17.7, Isha::Angle(14.0)),
        Turkey => (18.0, Isha::Angle(17.0)),
        France => (12.0, Isha::Angle(12.0)),
        Russia => (16.0, Isha::Angle(15.0)),
    };
    let offset = match method {
        MuslimWorldLeague | Egyptian | Karachi | Isna | Singapore => [0, 0, 1, 0, 0, 0],
        Dubai => [0, -3, 3, 1, 3, 0],
        // Diyanet's "temkin" margins.
        Turkey => [0, -7, 5, 4, 7, 0],
        _ => [0; 6],
    };
    Params { fajr, isha, maghrib: if method == Tehran { 4.5 } else { HORIZON }, offset }
}

/// Declination (radians) and equation of time (minutes) at a Julian day.
fn sun(julian_day: f64) -> (f64, f64) {
    let t = (julian_day - 2451545.0) / 36525.0;
    let l0 = (280.46646 + t * (36000.76983 + t * 0.0003032)).rem_euclid(360.0).to_radians();
    let m = (357.52911 + t * (35999.05029 - t * 0.0001537)).to_radians();
    let e = 0.016708634 - t * (0.000042037 + t * 0.0000001267);
    let center =
        (1.914602 - t * (0.004817 + t * 0.000014)) * m.sin() + (0.019993 - t * 0.000101) * (2.0 * m).sin() + 0.000289 * (3.0 * m).sin();
    let node = (125.04 - 1934.136 * t).to_radians();
    let lambda = l0 + (center - 0.00569 - 0.00478 * node.sin()).to_radians();
    let obliquity = 23.0 + (26.0 + (21.448 - t * (46.815 + t * (0.00059 - t * 0.001813))) / 60.0) / 60.0;
    let eps = (obliquity + 0.00256 * node.cos()).to_radians();
    let y = (eps / 2.0).tan().powi(2);
    let eot = y * (2.0 * l0).sin() - 2.0 * e * m.sin() + 4.0 * e * y * m.sin() * (2.0 * l0).cos()
        - 0.5 * y * y * (4.0 * l0).sin()
        - 1.25 * e * e * (2.0 * m).sin();
    ((eps.sin() * lambda.sin()).asin(), 4.0 * eot.to_degrees())
}

/// One local calendar day at one place. All times are minutes after its local midnight.
struct Day {
    /// Julian day of local midnight.
    midnight: f64,
    latitude: f64,
    /// Mean solar noon.
    mean_noon: f64,
}

impl Day {
    fn new(date: Date, place: Place, utc_offset_minutes: i32) -> Self {
        let offset = f64::from(utc_offset_minutes);
        Self {
            midnight: 2_440_587.5 + date.days() as f64 - offset / 1440.0,
            latitude: place.latitude.to_radians(),
            // Wrapped so that the transit used is the one on this local date, also across the date line.
            mean_noon: (720.0 - 4.0 * place.longitude + offset).rem_euclid(1440.0),
        }
    }

    fn noon(&self) -> f64 {
        (0..3).fold(self.mean_noon, |t, _| self.mean_noon - sun(self.midnight + t / 1440.0).1)
    }

    /// When the sun is at `altitude(declination)` degrees, before (`side` -1) or after (+1) noon.
    fn at(&self, side: f64, altitude: impl Fn(f64) -> f64) -> Option<f64> {
        let mut t = self.mean_noon + side * 360.0;
        for _ in 0..5 {
            let (dec, eot) = sun(self.midnight + t / 1440.0);
            let cos = (altitude(dec).to_radians().sin() - self.latitude.sin() * dec.sin()) / (self.latitude.cos() * dec.cos());
            if !(-1.0..=1.0).contains(&cos) {
                return None;
            }
            t = self.mean_noon - eot + side * 4.0 * cos.acos().to_degrees();
        }
        Some(t)
    }
}

/// Minutes after local midnight of `date` in the order of `Prayer::ALL`. Isha may be 1440 or more.
/// None where the sun does not rise or set.
pub fn times(date: Date, place: Place, settings: &Settings, utc_offset_minutes: i32) -> Option<[i32; 6]> {
    if !(place.latitude.abs() <= 90.0 && place.longitude.is_finite()) {
        return None;
    }
    let p = params(settings.method);
    let day = Day::new(date, place, utc_offset_minutes);
    let noon = day.noon();
    let sunrise = day.at(-1.0, |_| -HORIZON)?;
    let sunset = day.at(1.0, |_| -HORIZON)?;
    let tomorrow = Day::new(date.next(), place, utc_offset_minutes).at(-1.0, |_| -HORIZON);
    let night = tomorrow.unwrap_or(sunrise) + 1440.0 - sunset;
    let portion = |angle: f64| {
        night
            * match settings.high_latitude {
                HighLatitude::MiddleOfNight => 0.5,
                HighLatitude::SeventhOfNight => 1.0 / 7.0,
                HighLatitude::AngleBased => angle / 60.0,
            }
    };

    let earliest = sunrise - portion(p.fajr);
    let fajr = day.at(-1.0, |_| -p.fajr).map_or(earliest, |t| t.max(earliest));

    let factor = if settings.asr == Asr::Hanafi { 2.0 } else { 1.0 };
    let latitude = day.latitude;
    let asr = day.at(1.0, |dec| (1.0 / (factor + (latitude - dec).abs().tan())).atan().to_degrees())?;

    let after_sunset = |angle: f64| {
        let latest = sunset + portion(angle);
        day.at(1.0, |_| -angle).map_or(latest, |t| t.min(latest))
    };
    let maghrib = if p.maghrib > HORIZON { after_sunset(p.maghrib) } else { sunset };
    let isha = match p.isha {
        Isha::Angle(angle) => after_sunset(angle),
        Isha::After(minutes) => {
            let ramadan = settings.method == Method::UmmAlQura && hijri(date, 0).1 == 9;
            maghrib + if ramadan { 120.0 } else { minutes }
        }
    };

    let mut out = [fajr, sunrise, noon, asr, maghrib, isha].map(|t| {
        // MUIS publishes rounded up; the others to the nearest minute.
        (if settings.method == Method::Singapore { t.ceil() } else { t.round() }) as i32
    });
    for (t, offset) in out.iter_mut().zip(p.offset) {
        *t += offset;
    }
    // At the polar edges a method's margins can exceed the gap between two events.
    out[0] = out[0].min(out[1]);
    for i in 2..6 {
        out[i] = out[i].max(out[i - 1]);
    }
    for (t, adjust) in out.iter_mut().zip(settings.adjust) {
        *t = t.saturating_add(adjust);
    }
    Some(out)
}

/// Great-circle bearing to the Kaaba, degrees clockwise from true north.
pub fn qibla(place: Place) -> f64 {
    let (lat, kaaba) = (place.latitude.to_radians(), 21.422_487_f64.to_radians());
    let dl = (39.826_206 - place.longitude).to_radians();
    dl.sin().atan2(lat.cos() * kaaba.tan() - lat.sin() * dl.cos()).to_degrees().rem_euclid(360.0)
}
