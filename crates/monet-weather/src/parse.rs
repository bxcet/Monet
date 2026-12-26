//! Open-Meteo replies. The text is untrusted: anything may be missing, null or out of range.

use serde_json::Value;

use crate::{Current, Day, Hour, Sky, Weather};

/// WMO weather interpretation codes.
pub fn sky(code: i64) -> Sky {
    match code {
        0 => Sky::Clear,
        1 => Sky::MostlyClear,
        2 => Sky::PartlyCloudy,
        45 | 48 => Sky::Fog,
        51 | 53 | 55 => Sky::Drizzle,
        56 | 57 | 66 | 67 => Sky::FreezingRain,
        61 | 63 => Sky::Rain,
        65 | 82 => Sky::HeavyRain,
        71 | 73 | 77 | 85 => Sky::Snow,
        75 | 86 => Sky::HeavySnow,
        80 | 81 => Sky::Showers,
        95 | 96 | 99 => Sky::Thunderstorm,
        _ => Sky::Cloudy,
    }
}

fn num(value: &Value, low: f32, high: f32) -> Option<f32> {
    let n = value.as_f64()? as f32;
    n.is_finite().then(|| n.clamp(low, high))
}

fn temperature(value: &Value) -> Option<f32> {
    num(value, -100.0, 70.0)
}

fn percent(value: &Value) -> f32 {
    num(value, 0.0, 100.0).unwrap_or(0.0) / 100.0
}

fn amount(value: &Value, high: f32) -> f32 {
    num(value, 0.0, high).unwrap_or(0.0)
}

fn time(value: &Value) -> Option<i64> {
    value.as_i64().filter(|t| (0..=10_000_000_000).contains(t))
}

fn code(value: &Value) -> Sky {
    sky(value.as_f64().map_or(-1, |c| c as i64))
}

fn day_flag(value: &Value) -> bool {
    value.as_f64() != Some(0.0)
}

/// Days since 1970-01-01 to year, month, day (Howard Hinnant's `civil_from_days`).
fn date(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year as i32, month, day)
}

/// `None` if the reply holds no current temperature. Hours and days before `now` are dropped, which
/// matters for a cached reply.
pub fn weather(forecast: &str, air: Option<&str>, fetched: i64, now: i64) -> Option<Weather> {
    let root: Value = serde_json::from_str(forecast).ok()?;
    let c = &root["current"];
    let degrees = temperature(&c["temperature_2m"])?;
    let utc_offset = root["utc_offset_seconds"].as_i64().unwrap_or(0).clamp(-64_800, 64_800);
    let current = Current {
        temperature: degrees,
        feels_like: temperature(&c["apparent_temperature"]).unwrap_or(degrees),
        humidity: percent(&c["relative_humidity_2m"]),
        wind_speed: amount(&c["wind_speed_10m"], 500.0),
        wind_direction: num(&c["wind_direction_10m"], 0.0, 360.0).unwrap_or(0.0) % 360.0,
        pressure: num(&c["pressure_msl"], 850.0, 1100.0).unwrap_or(1013.25),
        visibility: num(&c["visibility"], 0.0, 1_000_000.0).map(|metres| metres / 1000.0),
        dew_point: temperature(&c["dew_point_2m"]).unwrap_or(degrees),
        sky: code(&c["weather_code"]),
        is_day: day_flag(&c["is_day"]),
    };

    let h = &root["hourly"];
    let count = h["time"].as_array().map_or(0, Vec::len);
    let hours = (0..count)
        .filter_map(|i| {
            Some(Hour {
                time: time(&h["time"][i]).filter(|t| *t > now - 3600)?,
                temperature: temperature(&h["temperature_2m"][i])?,
                rain_chance: percent(&h["precipitation_probability"][i]),
                sky: code(&h["weather_code"][i]),
                is_day: day_flag(&h["is_day"][i]),
            })
        })
        .take(48)
        .collect();

    // Noon rather than midnight, so a clock change inside the week cannot move a date.
    let local_day = |t: i64| (t + utc_offset).div_euclid(86_400);
    let today = local_day(now);
    let d = &root["daily"];
    let count = d["time"].as_array().map_or(0, Vec::len);
    let days = (0..count)
        .filter_map(|i| {
            let day = local_day(time(&d["time"][i])? + 43_200);
            if day < today {
                return None;
            }
            Some(Day {
                date: date(day),
                high: temperature(&d["temperature_2m_max"][i])?,
                low: temperature(&d["temperature_2m_min"][i])?,
                rain_chance: percent(&d["precipitation_probability_max"][i]),
                rain: amount(&d["precipitation_sum"][i], 3000.0),
                snow: amount(&d["snowfall_sum"][i], 1000.0),
                sky: code(&d["weather_code"][i]),
                sunrise: time(&d["sunrise"][i]).unwrap_or(0),
                sunset: time(&d["sunset"][i]).unwrap_or(0),
                uv_index: amount(&d["uv_index_max"][i], 25.0),
            })
        })
        .take(7)
        .collect();

    let air_quality = air.and_then(|a| serde_json::from_str::<Value>(a).ok()).and_then(|a| num(&a["current"]["european_aqi"], 0.0, 1000.0));

    Some(Weather { fetched, utc_offset: utc_offset as i32, current, hours, days, air_quality })
}
