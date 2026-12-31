//! The committed GeoNames table (`data/cities.tsv`), parsed once on first use.

use std::sync::LazyLock;

use tt_core::fold::fold;

#[cfg(test)]
mod tests;

/// Shown on the About page, the tool page and the third-party notices.
pub const ATTRIBUTION: &str =
    "City and country names: GeoNames (geonames.org), CC BY 4.0, filtered.";

const TABLE: &str = include_str!("../data/cities.tsv");

/// Download date of the GeoNames data.
pub fn data_date() -> &'static str {
    TABLE
        .lines()
        .find_map(|line| line.strip_prefix("# Date: "))
        .unwrap_or("")
}

pub(crate) struct City {
    pub name: &'static str,
    pub country_code: &'static str,
    pub country: &'static str,
    pub zone: &'static str,
    pub folded_name: String,
    /// Empty when the ASCII name is the name.
    pub folded_ascii: String,
    pub folded_country: String,
}

/// All cities, largest first.
pub(crate) static CITIES: LazyLock<Vec<City>> = LazyLock::new(|| parse(TABLE));

fn parse(table: &'static str) -> Vec<City> {
    let mut zones = Vec::new();
    let mut countries = Vec::new();
    let mut cities = Vec::new();
    let mut section = "";
    for line in table.lines().filter(|line| !line.starts_with('#')) {
        if line.starts_with('@') {
            section = line;
            continue;
        }
        let mut fields = line.split('\t');
        let mut next = || fields.next().unwrap_or("");
        match section {
            "@zones" => zones.push(line),
            "@countries" => {
                let (code, name) = (next(), next());
                countries.push((code, name, fold(name)));
            }
            "@cities" => {
                let (name, ascii, code) = (next(), next(), next());
                let zone = next().parse::<usize>().ok().and_then(|i| zones.get(i));
                let country = countries.iter().find(|(c, ..)| *c == code);
                if let (Some(&zone), Some((_, country, folded))) = (zone, country) {
                    cities.push(City {
                        name,
                        country_code: code,
                        country,
                        zone,
                        folded_name: fold(name),
                        folded_ascii: fold(ascii),
                        folded_country: folded.clone(),
                    });
                }
            }
            _ => {}
        }
    }
    cities
}

pub(crate) fn largest_in(zone: &str) -> Option<&'static City> {
    CITIES.iter().find(|city| city.zone == zone)
}

/// The largest city with this name or ASCII name in this country.
pub(crate) fn find(name: &str, country_code: &str) -> Option<&'static City> {
    let folded = fold(name);
    CITIES.iter().find(|city| {
        city.country_code == country_code
            && (city.folded_name == folded || city.folded_ascii == folded)
    })
}
