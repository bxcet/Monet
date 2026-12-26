"""Builds assets/cities.tsv from GeoNames (CC BY 4.0, https://www.geonames.org/)
and Unicode CLDR time zone data (Unicode License v3). Needs Windows: zone keys are checked in the registry.

Run by hand: python tools/cities.py
First line: the Windows time zone keys. Then one city per line, largest first:
name, region, latitude, longitude, index into that line, other names (|).
"""

import collections
import io
import pathlib
import unicodedata
import urllib.request
import winreg
import xml.etree.ElementTree
import zipfile

BASE = "https://download.geonames.org/export/dump/"
OUT = pathlib.Path(__file__).resolve().parent.parent / "assets" / "cities.tsv"
CLDR = "https://raw.githubusercontent.com/unicode-org/cldr/main/common/"
ZONES_KEY = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Time Zones"
MIN_POPULATION = 50_000
# Keys that Windows installs without a recent update lack. These zones stopped changing clocks in
# 2026 (IANA tzdata), so an older fixed-offset key tells the same time everywhere.
OLDER_KEYS = {
    "British Columbia Standard Time": "US Mountain Standard Time",  # UTC-7
    "Alberta Standard Time": "Central America Standard Time",  # UTC-6
    "Manitoba Standard Time": "SA Pacific Standard Time",  # UTC-5
}
# Names people type that differ from the GeoNames main name. Each is added to a city only if
# GeoNames lists it among that city's alternate names.
ALIASES = """
Mecca Makkah Medina Madinah Jeddah Jiddah Riyadh Cologne Köln Munich München Nuremberg Nürnberg
Vienna Wien Geneva Genève Genf Zurich Zürich Lucerne Luzern Brussels Bruxelles Brussel Antwerp
Antwerpen Ghent Gent Bruges Brugge The_Hague Den_Haag Copenhagen København Gothenburg Göteborg
Warsaw Warszawa Krakow Kraków Cracow Prague Praha Bucharest București Belgrade Beograd Athens Athina
Moscow Moskva Saint_Petersburg Kyiv Kiev Odesa Odessa Lviv Lisbon Lisboa Porto Oporto Seville Sevilla
Rome Roma Milan Milano Naples Napoli Turin Torino Florence Firenze Venice Venezia Genoa Genova
Hanover Hannover Frankfurt Istanbul Izmir Cairo Alexandria Marrakech Marrakesh Fez Fès Algiers Alger
Tunis Damascus Aleppo Halab Beirut Beyrouth Jerusalem Al-Quds Sanaa Aden Muscat Kuwait Doha
Tehran Teheran Isfahan Esfahan Baghdad Basra Mosul Kabul Karachi Lahore Mumbai Bombay Kolkata Calcutta
Chennai Madras Bengaluru Bangalore Pune Poona Varanasi Benares Kochi Cochin Dhaka Dacca Yangon
Rangoon Bangkok Ho_Chi_Minh_City Saigon Hanoi Beijing Peking Guangzhou Canton Xiamen Amoy Seoul Busan
Pusan Tokyo Kyoto Osaka Mexico_City New_York New_York_City Montreal Montréal Quebec Québec
Ulaanbaatar Ulan_Bator Astana Almaty Tashkent Samarkand Bukhara Tbilisi Yerevan Baku
""".split()
ALIASES = {a.replace("_", " ") for a in ALIASES}


def fetch(name, base=BASE):
    request = urllib.request.Request(base + name, headers={"User-Agent": "Monet"})
    with urllib.request.urlopen(request, timeout=60) as reply:
        return reply.read()


def rows(data):
    for line in data.decode("utf-8").splitlines():
        if line and not line.startswith("#"):
            yield line.split("\t")


def plain(text):
    return "".join(c for c in unicodedata.normalize("NFKD", text) if not unicodedata.combining(c))


def windows_zones():
    """IANA name to Windows key. CLDR still lists some zones by an old name, so aliases count too."""

    def parse(name):
        return xml.etree.ElementTree.fromstring(fetch(name, CLDR))

    zones = {}
    for element in parse("supplemental/windowsZones.xml").iter("mapZone"):
        for iana in element.get("type").split():
            zones[iana] = OLDER_KEYS.get(element.get("other"), element.get("other"))
    for element in parse("bcp47/timezone.xml").iter("type"):
        aliases = (element.get("alias") or "").split()
        key = next((zones[a] for a in aliases if a in zones), None)
        if key:
            for alias in aliases:
                zones.setdefault(alias, key)
    return zones


def installed(key):
    try:
        winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE, f"{ZONES_KEY}\\{key}").Close()
        return True
    except FileNotFoundError:
        return False


def main():
    countries = {r[0]: r[4] for r in rows(fetch("countryInfo.txt"))}
    areas = {r[0]: r[1] for r in rows(fetch("admin1CodesASCII.txt"))}
    archive = zipfile.ZipFile(io.BytesIO(fetch("cities15000.zip")))
    cities = []
    for r in rows(archive.read("cities15000.txt")):
        population, code = int(r[14] or 0), r[7]
        # PPLX is a district of a city; H, Q and W are historical or destroyed places.
        if code in ("PPLX", "PPLH", "PPLQ", "PPLW"):
            continue
        if population >= MIN_POPULATION or code == "PPLC":
            cities.append((population, r))
    cities.sort(key=lambda c: (-c[0], c[1][1]))

    zones = windows_zones()
    missing = sorted({r[17] for _, r in cities if r[17] not in zones})
    if missing:
        raise SystemExit(f"no Windows zone for: {missing}")
    keys = sorted({zones[r[17]] for _, r in cities})
    unknown = [k for k in keys if not installed(k)]
    if unknown:
        raise SystemExit(f"not a time zone on this Windows: {unknown}")

    shared = collections.Counter((r[1], r[8]) for _, r in cities)
    lines = ["\t".join(keys)]
    for _, r in cities:
        name, ascii_name, cc = r[1], r[2], r[8]
        region = countries.get(cc, cc)
        area = areas.get(f"{cc}.{r[10]}")
        if shared[name, cc] > 1 and area:
            region = f"{area}, {region}"
        others = {a for a in r[3].split(",") if a in ALIASES}
        if plain(ascii_name).lower() != plain(name).lower():
            others.add(ascii_name)
        others.discard(name)
        fields = [name, region, f"{float(r[4]):.2f}", f"{float(r[5]):.2f}"]
        fields += [str(keys.index(zones[r[17]])), "|".join(sorted(others))]
        lines.append("\t".join(fields).rstrip("\t"))

    OUT.write_bytes(("\n".join(lines) + "\n").encode("utf-8"))
    print(f"{len(cities)} cities, {len(keys)} zones, {OUT.stat().st_size} bytes -> {OUT}")


if __name__ == "__main__":
    main()
