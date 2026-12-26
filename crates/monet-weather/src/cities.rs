//! Offline search of the embedded city list (GeoNames, CC BY 4.0).

use std::sync::OnceLock;

const LIST: &str = include_str!("../../../assets/cities.tsv");

#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub name: String,
    /// Country, preceded by the admin area where the name alone is ambiguous.
    pub region: String,
    pub latitude: f64,
    pub longitude: f64,
    /// Windows time zone key name, as `EnumDynamicTimeZoneInformation` reports it.
    pub timezone: String,
}

/// Lower case without accents or apostrophes, words separated by one space.
fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars().flat_map(char::to_lowercase) {
        let plain = match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' | 'ạ' | 'ả' | 'ấ'..='ặ' => "a",
            'æ' => "ae",
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => "c",
            'ð' | 'ď' | 'đ' | 'ḍ' => "d",
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ə' | 'ẹ'..='ệ' => "e",
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => "g",
            'ĥ' | 'ħ' | 'ḥ' => "h",
            'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ỉ' | 'ị' => "i",
            'ĵ' => "j",
            'ķ' => "k",
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => "l",
            'ñ' | 'ń' | 'ņ' | 'ň' | 'ŋ' => "n",
            'ò'..='ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ọ'..='ợ' => "o",
            'œ' => "oe",
            'ŕ' | 'ŗ' | 'ř' => "r",
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' | 'ṣ' => "s",
            'ß' => "ss",
            'ţ' | 'ť' | 'ŧ' | 'ț' | 'ṭ' => "t",
            'þ' => "th",
            'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ụ'..='ự' => "u",
            'ŵ' => "w",
            'ý' | 'ÿ' | 'ŷ' | 'ỳ'..='ỹ' => "y",
            'ź' | 'ż' | 'ž' | 'ẓ' => "z",
            // Apostrophes and combining accents.
            '\'' | '’' | 'ʼ' | 'ʻ' | 'ʿ' | 'ʾ' | '`' | '\u{300}'..='\u{36f}' => "",
            c if c.is_alphanumeric() => {
                out.push(c);
                continue;
            }
            _ => " ",
        };
        if plain != " " {
            out.push_str(plain);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Every city with its search keys, each key between newlines. File order is by population.
fn index() -> &'static [(String, &'static str)] {
    static INDEX: OnceLock<Vec<(String, &'static str)>> = OnceLock::new();
    INDEX.get_or_init(|| {
        LIST.lines()
            .skip(1)
            .map(|line| {
                let mut fields = line.split('\t');
                let name = fields.next().unwrap_or_default();
                let others = fields.nth(4).unwrap_or_default();
                let mut keys = String::from("\n");
                for key in std::iter::once(name).chain(others.split('|')) {
                    if !key.is_empty() {
                        keys.push_str(&fold(key));
                        keys.push('\n');
                    }
                }
                (keys, line)
            })
            .collect()
    })
}

fn city(line: &str) -> Option<City> {
    let mut fields = line.split('\t');
    Some(City {
        name: fields.next()?.to_owned(),
        region: fields.next()?.to_owned(),
        latitude: fields.next()?.parse().ok()?,
        longitude: fields.next()?.parse().ok()?,
        timezone: LIST.lines().next()?.split('\t').nth(fields.next()?.parse().ok()?)?.to_owned(),
    })
}

/// Exact names first, then names or words in them that start with the query; larger cities first
/// within each.
pub fn cities(query: &str, limit: usize) -> Vec<City> {
    let query = fold(query);
    if query.is_empty() {
        return Vec::new();
    }
    let exact = format!("\n{query}\n");
    let start = format!("\n{query}");
    let word = format!(" {query}");
    let mut found: [Vec<&str>; 2] = Default::default();
    for (keys, line) in index() {
        let rank = if keys.contains(&exact) {
            0
        } else if keys.contains(&start) || keys.contains(&word) {
            1
        } else {
            continue;
        };
        found[rank].push(line);
    }
    found.into_iter().flatten().filter_map(city).take(limit).collect()
}
