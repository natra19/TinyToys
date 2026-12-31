//! What a typed unit word can mean: the ambiguity table and the case rules.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::table::{Category, Unit};

/// The longest unit word looked up, in bytes.
pub(super) const LONGEST: usize = 48;

/// The readings of one word, the default first.
pub(super) struct Word {
    pub candidates: Vec<&'static Unit>,
    /// The spec lists the word as ambiguous: "Read as" then shows full names.
    pub chosen: bool,
}

/// Words with more than one reading.
const AMBIGUOUS: &[(&[&str], &[&str])] = &[
    (&["oz", "ounce", "ounces"], &["oz", "floz", "uk_floz"]),
    (&["ton", "tons"], &["short_ton", "t", "long_ton"]),
    (&["gal", "gallon", "gallons"], &["gal", "uk_gal"]),
    (&["pt", "pint", "pints"], &["pt", "uk_pt"]),
    (&["qt", "quart", "quarts"], &["qt", "uk_qt"]),
    (&["tsp", "teaspoon", "teaspoons"], &["tsp", "uk_tsp"]),
    (&["tbsp", "tablespoon", "tablespoons"], &["tbsp", "uk_tbsp"]),
    (
        &["floz", "fl oz", "fluid ounce", "fluid ounces"],
        &["floz", "uk_floz"],
    ),
    (&["mpg"], &["mpg_us", "mpg_uk"]),
    (&["cal", "calorie", "calories"], &["cal", "kcal"]),
    (&["hp", "horsepower"], &["hp", "ps"]),
];

/// Single readings that "Read as" still spells out.
const SPELLED_OUT: &[&str] = &[
    "m", "min", "cup", "c", "f", "k", "°c", "°f", "°k", "kcal", "ps", "nm", "nmi",
];

/// One spelling for `m^2`, `m²` and `m2`, and for both micro signs.
fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend(word.chars().filter_map(|c| match c {
            '^' => None,
            '²' => Some('2'),
            '³' => Some('3'),
            'μ' => Some('µ'),
            other => Some(other),
        }));
    }
    out
}

/// Every word that means one unit, lower case. Data symbols are not here: they are case
/// sensitive.
static WORDS: LazyLock<HashMap<String, &'static Unit>> = LazyLock::new(|| {
    let mut words = HashMap::new();
    for unit in Unit::all() {
        let data = matches!(unit.category, Category::DataSize | Category::DataRate);
        let symbol = (!data).then_some(unit.symbol);
        let names = [unit.name, unit.plural];
        // `imp` stands for `UK` in every name.
        let imperial = names.iter().filter(|name| name.contains("UK "));
        let imperial: Vec<String> = imperial.map(|name| name.replace("UK ", "imp ")).collect();
        let others = symbol.into_iter().chain(names);
        let others = others.chain(unit.aliases.iter().copied());
        for word in others.chain(imperial.iter().map(String::as_str)) {
            words.insert(normalize(word).to_lowercase(), unit);
        }
    }
    words
});

/// `MB`, `Mb/s`, `mbps`, `kbit`, `MiByte`: prefixes and `bit`/`byte` in any case, a lone last
/// `b` or `B` case sensitive.
fn data_word(word: &str) -> Option<Word> {
    let lower = word.to_ascii_lowercase();
    if lower.len() != word.len() || !word.is_ascii() {
        return None;
    }
    let (stem, rate) = match lower
        .strip_suffix("/s")
        .or_else(|| lower.strip_suffix("ps"))
    {
        Some(stem) => (stem, "/s"),
        None => (lower.as_str(), ""),
    };
    let spelled = ["bits", "bit", "bytes", "byte"]
        .into_iter()
        .find_map(|end| Some((stem.strip_suffix(end)?, end.starts_with("bi"))));
    let (prefix, bit, symbol) = match spelled {
        Some((prefix, bit)) => (prefix, bit, false),
        None => {
            let prefix = stem.strip_suffix('b')?;
            (prefix, word.as_bytes()[prefix.len()] == b'b', true)
        }
    };
    let prefix = match prefix {
        "" => "",
        "k" => "k",
        "m" => "M",
        "g" => "G",
        "t" => "T",
        "p" => "P",
        "ki" => "Ki",
        "mi" => "Mi",
        "gi" => "Gi",
        "ti" => "Ti",
        "pi" => "Pi",
        _ => return None,
    };
    let unit = |bit: bool| {
        let base = if bit { "bit" } else { "B" };
        Unit::by_id(&format!("{prefix}{base}{rate}"))
    };
    let mut candidates = vec![unit(bit)?];
    if bit && symbol {
        candidates.extend(unit(false));
    }
    Some(Word {
        candidates,
        chosen: symbol,
    })
}

pub(super) fn lookup(text: &str) -> Option<Word> {
    if text.len() > LONGEST {
        return None;
    }
    let word = normalize(text);
    if let Some(data) = data_word(&word) {
        return Some(data);
    }
    let lower = word.to_lowercase();
    let chosen = SPELLED_OUT.contains(&lower.as_str());
    if let Some((_, ids)) = AMBIGUOUS
        .iter()
        .find(|(words, _)| words.contains(&lower.as_str()))
    {
        return Some(Word {
            candidates: ids.iter().filter_map(|id| Unit::by_id(id)).collect(),
            chosen: true,
        });
    }
    // `°c`, `°f` and `°k` are the temperature letters with an optional sign.
    let bare = match lower.strip_prefix('°') {
        Some(rest @ ("c" | "f" | "k")) => rest,
        _ => lower.as_str(),
    };
    let unit = WORDS.get(bare)?;
    Some(Word {
        candidates: vec![unit],
        chosen,
    })
}
