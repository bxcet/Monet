# Third-party licences

From `cargo metadata` (normal and build dependencies, `x86_64-pc-windows-msvc`). This lists licence
identifiers. It does not contain the licence texts.

| Licence | Crates |
|---|---|
| MIT OR Apache-2.0 | accesskit 0.25.2, accesskit_consumer 0.39.3, accesskit_windows 0.35.3, ahash 0.8.17, cfg-if 1.0.5, crc32fast 1.5.6, flate2 1.1.11, getrandom 0.4.4, hashbrown 0.17.2, itoa 1.0.19, material-colors 0.5.0, once_cell 1.21.4, proc-macro2 1.0.112, quote 1.0.47, serde 1.0.230, serde_core 1.0.230, serde_derive 1.0.230, serde_json 1.0.157, serde_spanned 1.1.3, static_assertions 1.1.0, syn 2.0.119, syn 3.0.10, toml 1.2.3, toml_datetime 1.1.3, toml_parser 1.1.7, toml_writer 1.2.0, typed-path 0.13.0, unicode-segmentation 1.14.0, windows 0.62.2, windows-collections 0.3.2, windows-core 0.62.2, windows-future 0.3.2, windows-implement 0.60.2, windows-interface 0.59.3, windows-link 0.2.1, windows-numerics 0.3.1, windows-result 0.4.1, windows-strings 0.5.1, windows-link 0.101.0, windows-sys 0.101.0, windows-threading 0.2.1 |
| MIT/Apache-2.0 | version_check 0.9.5 |
| Apache-2.0 OR MIT | equivalent 1.0.3, indexmap 2.15.0, uuid 1.30.0, zeroize 1.9.2, zeroize_derive 1.5.0 |
| CC0-1.0 OR MIT-0 OR Apache-2.0 | constant_time_eq 0.6.2 |
| (MIT OR Apache-2.0) AND Unicode-3.0 | unicode-ident 1.0.27 |
| BSD-2-Clause OR Apache-2.0 OR MIT | zerocopy 0.8.66 |
| Unlicense OR MIT | memchr 2.8.4 |
| MIT | winnow 1.0.5, zip 9.10.1, zmij 1.0.23 |
| Zlib | foldhash 0.2.0, zlib-rs 0.6.10 |
| MPL-2.0 | nucleo-matcher 0.3.1 |

`nucleo-matcher` is used unmodified. MPL-2.0 requires that recipients of a binary can get its source.

## Fonts

Compiled into `monet.exe` as subsets made by `tools/fonts.py`.

| Font | Licence | Text |
|---|---|---|
| Google Sans Flex | SIL OFL 1.1 | `assets/fonts/GoogleSansFlex-OFL.txt` |
| Material Symbols Rounded | Apache 2.0 | `assets/fonts/MaterialSymbols-LICENSE.txt` |

`assets/icons` holds window icons drawn from Material Symbols by `tools/window_icons.py`.

## Model

| Model | Licence | Use |
|---|---|---|
| U²-Net, the small version `u2netp`, by Xuebin Qin and others (<https://github.com/xuebinqin/U-2-Net>), in the ONNX form of rembg | Apache 2.0, text in `assets/models/U2Net-LICENSE.txt` | Finds people and things in a wallpaper. Compiled into `monet.exe`, unmodified |

SHA-256 of `assets/models/u2netp.onnx`: `309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8`.

## Data

| Data | Licence | Use |
|---|---|---|
| GeoNames `cities15000` | CC BY 4.0 | City list in `assets/cities.tsv`, filtered and shortened |
| Unicode CLDR `windowsZones.xml` | Unicode-3.0 | Time zone of each city |
| Unicode `emoji-test.txt` 15.1 and CLDR annotations | Unicode-3.0 | Emoji with their names and words in `assets/emoji.txt`, made by `tools/emoji.py` |
| Open-Meteo forecast | CC BY 4.0, free service for non-commercial use | Fetched at run time |
| CAMS ENSEMBLE air quality through Open-Meteo | Attribution to CAMS and Open-Meteo required, see `docs/weather.md` | Fetched at run time |
| Umm al-Qura month lengths | From the .NET runtime, MIT | Hijri dates 1440 to 1500 |

Credits appear in the weather panel and in Settings. A commercial product needs a paid Open-Meteo plan.
