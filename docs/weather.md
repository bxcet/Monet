# Weather

Crate: `monet-weather`. Off until a place is chosen; while off, no request is made.

## Data source and terms

Forecasts come from the [Open-Meteo](https://open-meteo.com/) free API, air quality from its Air
Quality API (CAMS data). No key or account. Terms and licence read on 2026-12-26:
<https://open-meteo.com/en/terms>, <https://open-meteo.com/en/licence>.

- **Non-commercial use only**, under 10,000 calls a day, 5,000 an hour and 600 a minute, counted per
  IP address and application. Each installation calls Open-Meteo itself and makes two calls per
  refresh (about 96 a day at 30 minutes).
- Open-Meteo counts apps with subscriptions or advertising and commercial products as commercial.
  Whoever redistributes Monet that way, or uses it as part of a commercial product, needs a paid
  Open-Meteo plan (or must turn weather off). Monet's source licence does not grant use of the API.
- Open-Meteo gives no warranty of accuracy or availability.

### Attribution the UI must show

The data is CC BY 4.0. Open-Meteo's licence page says: "You must include a link next to any location
Open-Meteo data are displayed", for example:

> [Weather data by Open-Meteo.com](https://open-meteo.com/)

It also requires a link to the licence (<https://creativecommons.org/licenses/by/4.0/>) and saying
whether the data was changed. Monet rounds and converts units; an About or licences page can say so.

The Air Quality API page says: "All users of Open-Meteo data must provide a clear attribution to
CAMS ENSEMBLE data provider as well as a reference to Open-Meteo." Where the index is shown:

> Air quality: CAMS ENSEMBLE data via Open-Meteo.com

The city list needs, in the About or licences page:

> City data from [GeoNames](https://www.geonames.org/), [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), filtered and shortened.

## What is sent, and when

Only after `set_request` gets a place: at once, then every `every_minutes` (10 minutes to 24 hours),
on `refresh()` (ignored within a minute of a success), and after a failure in 1, 2, 5, 15, 30, then
every 60 minutes. `set_request(None)` stops this; a request already on the wire finishes and its
reply is thrown away.

Two HTTPS `GET`s, to `api.open-meteo.com` and `air-quality-api.open-meteo.com`, holding:

- latitude and longitude rounded to 2 decimals (about 1 km),
- the names of the wanted values, unit of time and forecast length,
- `User-Agent: Monet`, and what HTTPS itself shows (your IP address).

No cookies, credentials, identifiers or redirects. The system proxy is used and certificates are
checked. A reply over 1 MB is rejected. Open-Meteo states that it keeps server logs, which may
contain coordinates and IP addresses, for 90 days.

City search is offline: what you type is never sent.

## Caching

The last replies and the rounded coordinates are kept in `weather.json` in the cache folder, written
atomically. At the next start they are shown while new data loads. A cache for other coordinates is
discarded, and turning weather off deletes it.

## Units

Always metric: °C, km/h, hPa (sea level), km (visibility), mm (rain), cm (snow). Humidity and rain
chance are 0 to 1. Times are Unix seconds; `utc_offset` gives the place's clock. Air quality is the
European AQI (lower is better). The UI converts.

## City list

`assets/cities.tsv`: GeoNames `cities15000`, `countryInfo` and `admin1Codes`, fetched 2026-12-26 from
<https://download.geonames.org/export/dump/>, CC BY 4.0. Places of 50,000 people or more plus national
capitals, city districts left out, with a few other spellings (Mecca, Cologne, Kiev). Rebuild with
`python tools/cities.py`.

Each city carries its Windows time zone key. The build maps GeoNames' IANA zone with
`windowsZones.xml` and the aliases in `bcp47/timezone.xml` from
[Unicode CLDR](https://github.com/unicode-org/cldr) (fetched 2026-12-26,
[Unicode License v3](https://www.unicode.org/license.txt): its copyright and permission notice must
accompany copies of the data), and checks each key against the building machine's registry. British Columbia, Alberta and Manitoba use
older fixed-offset keys (UTC-7, -6, -5), since unupdated Windows has no key of their own.

## Limits

- No severe weather alerts and no radar.
- Smaller towns are not in the list; pick the nearest city.
- `current` values are model output, not a station reading.
- While offline the last forecast stays, ageing; `fetched` says how old it is. Past hours and days are
  dropped when the cache is read, not while running.
- Sunrise and sunset are 0 if unknown; near the poles the API's values may mean little.
