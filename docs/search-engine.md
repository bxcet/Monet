# Search engine (`monet-search`)

Pure Rust. The caller supplies items (id, name, keywords) and a usage lookup by id.

## Ranking

| Tier | Example |
|---|---|
| Exact name | `paint` → Paint |
| Name prefix | `paint` → Paint 3D |
| Word prefix (also camel case) | `shell` → PowerShell |
| Acronym | `vsc` → Visual Studio Code |
| Substring | `ain` → Paint |
| Keyword word prefix (no highlight) | `wifi` → Wi-Fi |
| Fuzzy subsequence (`nucleo-matcher`) | `vstdco` → Visual Studio Code |
| One typo against the start of a word, 4+ characters | `chorme` → Google Chrome |

Within a tier, shorter names and earlier hits come first. Launch count (capped at 20) and recency can
lift a result past the neighbouring tier, never past two, and never above an exact match.

## Limits

- Case-insensitive. Only the fuzzy tier ignores accents.
- Queries are cut to 64 characters. An empty query returns nothing.
- Words in a multi-word query must appear in the name's order.
- A typo inside a keyword is not matched.

## Calculator

`+ - * / ^ %`, parentheses, unary minus, decimals, `pi`, `e`,
`sqrt sin cos tan ln log abs round` (with parentheses, angles in radians, `log` is base 10) and
`15% of 80`. It answers only when an operator or function is present. No implicit multiplication or
thousands separators. Input over 256 bytes, division by zero and non-finite results give nothing.
Results are rounded to 12 significant digits.

## Windows settings

`WINDOWS_SETTINGS` lists documented `ms-settings:` pages. Some pages are absent on machines without
the matching hardware.

## File search

Not part of this crate. It uses Everything and is implemented in `monet-platform/src/files.rs`.

## Performance

`cargo test -p monet-search --release -- --ignored --nocapture` times 600 queries over 2000
synthetic items.
