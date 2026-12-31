//! Regenerates `data/cities.tsv` from the GeoNames downloads. Run by hand, never by the build:
//!
//! `cargo run -p converter --example gen_cities -- cities15000.txt countryInfo.txt YYYY-MM-DD`
//!
//! `cities15000.txt` is the file inside `cities15000.zip`; the date is the download date.

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fmt::Write as _;

const MIN_POPULATION: u64 = 100_000;
const MAX_FIELD_CHARS: usize = 100;

struct City {
    name: String,
    ascii: String,
    country: String,
    zone: String,
    capital: bool,
    population: u64,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [cities_path, countries_path, date] = args.as_slice() else {
        return Err("usage: gen_cities <cities15000.txt> <countryInfo.txt> <YYYY-MM-DD>".into());
    };
    let mut cities = read_cities(&std::fs::read_to_string(cities_path)?);
    cities.sort_by(|a, b| {
        (b.population, &a.name, &a.country).cmp(&(a.population, &b.name, &b.country))
    });
    let countries = read_countries(&std::fs::read_to_string(countries_path)?);

    let mut zones_seen = BTreeSet::new();
    cities.retain(|city| {
        let largest_of_zone = zones_seen.insert(city.zone.clone());
        largest_of_zone || city.capital || city.population >= MIN_POPULATION
    });

    let text = render(&cities, &countries, date)?;
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/data/cities.tsv");
    std::fs::write(path, &text)?;
    let used: BTreeSet<&str> = cities.iter().map(|c| c.country.as_str()).collect();
    println!(
        "{} cities, {} zones, {} countries, {} bytes",
        cities.len(),
        zones_seen.len(),
        used.len(),
        text.len()
    );
    Ok(())
}

/// A downloaded field is untrusted: it must be short and free of control characters.
fn clean(field: &str) -> Option<&str> {
    let ok = !field.is_empty()
        && field.chars().count() <= MAX_FIELD_CHARS
        && !field.chars().any(char::is_control);
    ok.then_some(field)
}

fn read_cities(text: &str) -> Vec<City> {
    text.lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            let zone = clean(fields.get(17)?)?;
            let zone_ok = zone
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c));
            zone_ok.then_some(())?;
            Some(City {
                name: clean(fields.get(1)?)?.to_owned(),
                ascii: clean(fields.get(2)?).unwrap_or_default().to_owned(),
                country: clean(fields.get(8)?)?.to_owned(),
                zone: zone.to_owned(),
                capital: *fields.get(7)? == "PPLC",
                population: fields.get(14)?.parse().unwrap_or(0),
            })
        })
        .collect()
}

fn read_countries(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('\t').collect();
            Some((
                clean(fields.first()?)?.to_owned(),
                clean(fields.get(4)?)?.to_owned(),
            ))
        })
        .collect()
}

fn render(
    cities: &[City],
    countries: &BTreeMap<String, String>,
    date: &str,
) -> Result<String, Box<dyn Error>> {
    let zones: BTreeSet<&str> = cities.iter().map(|c| c.zone.as_str()).collect();
    let zones: Vec<&str> = zones.into_iter().collect();
    let used: BTreeSet<&str> = cities.iter().map(|c| c.country.as_str()).collect();

    let mut out = String::new();
    writeln!(
        out,
        "# Source: GeoNames cities15000 and countryInfo (https://download.geonames.org/export/dump/)"
    )?;
    writeln!(out, "# Date: {date}")?;
    writeln!(
        out,
        "# Licence: CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/), filtered"
    )?;
    writeln!(out, "@zones")?;
    for zone in &zones {
        writeln!(out, "{zone}")?;
    }
    writeln!(out, "@countries")?;
    for code in &used {
        let name = countries.get(*code).map_or(*code, String::as_str);
        writeln!(out, "{code}\t{name}")?;
    }
    writeln!(out, "@cities")?;
    for city in cities {
        let ascii = if city.ascii == city.name {
            ""
        } else {
            &city.ascii
        };
        let zone = zones
            .binary_search(&city.zone.as_str())
            .map_err(|_| "zone")?;
        writeln!(
            out,
            "{}\t{ascii}\t{}\t{zone}\t{}",
            city.name,
            city.country,
            city.population / 1000
        )?;
    }
    Ok(out)
}
