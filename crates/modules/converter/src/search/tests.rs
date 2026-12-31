use jiff::Timestamp;

use super::*;

fn at(text: &str) -> Timestamp {
    text.parse().unwrap()
}

fn run(query: &str) -> Results {
    let moment = at("2027-01-07T12:00:00Z");
    search(query, moment, moment, &[])
}

fn names(query: &str) -> Vec<String> {
    run(query).entries.into_iter().map(|e| e.name).collect()
}

#[test]
fn offsets_find_every_zone_at_the_selected_moment() {
    assert!(names("+7").contains(&"Hanoi".to_owned()));
    assert!(names("UTC+05:45").contains(&"Kathmandu".to_owned()));
    assert!(names("-3:30").contains(&"St. John's".to_owned()));
    assert!(names("GMT+1").contains(&"Paris".to_owned()));
    assert_eq!(names("+0")[0], "UTC");
    let summer = at("2027-07-07T12:00:00Z");
    let london = search("+1", summer, summer, &[]).entries;
    assert!(london.iter().any(|e| e.name == "London"));
    assert!(run("+99").message.is_some());
}

#[test]
fn every_abbreviation_and_alias_names_a_city_of_the_table() {
    for query in [
        "utc", "gmt", "bst", "wet", "cet", "cest", "eet", "msk", "ist", "pkt", "ict", "wib", "hkt",
        "sgt", "cst", "cdt", "jst", "kst", "awst", "acst", "acdt", "aest", "aedt", "nzst", "nzdt",
        "est", "edt", "mst", "mdt", "pst", "pdt", "akst", "hst", "ast", "brt", "sast", "eat",
        "wat", "gst",
    ] {
        assert!(!names(query).is_empty(), "{query}");
    }
    assert_eq!(names("ist")[..3], ["Kolkata", "Dublin", "Jerusalem"]);
    assert_eq!(
        names("CST")[..4],
        ["Chicago", "Shanghai", "Havana", "Taipei"]
    );
    assert_eq!(names("ict")[..2], ["Ho Chi Minh City", "Bangkok"]);
    assert_eq!(names("est")[..2], ["New York City", "Panama City"]);
    assert_eq!(names("brt")[0], "São Paulo");
    for (alias, city) in [
        ("saigon", "Ho Chi Minh City"),
        ("Bombay", "Mumbai"),
        ("calcutta", "Kolkata"),
        ("kiev", "Kyiv"),
        ("rangoon", "Yangon"),
        ("peking", "Beijing"),
    ] {
        assert_eq!(names(alias)[0], city);
    }
}

#[test]
fn countries_list_their_cities_largest_first() {
    for query in ["vietnam", "Viet Nam"] {
        assert_eq!(names(query)[..2], ["Ho Chi Minh City", "Hanoi"], "{query}");
    }
    assert_eq!(names("uk")[0], "London");
    assert_eq!(names("usa")[0], "New York City");
    assert_eq!(names("korea")[0], "Seoul");
    assert_eq!(names("russia")[0], "Moscow");
    assert_eq!(names("japan")[0], "Tokyo");
    assert_eq!(names("japan").len(), MAX_RESULTS);
}

#[test]
fn names_ignore_case_and_diacritics_and_say_what_matched() {
    let results = run("sao p");
    let first = &results.entries[0];
    assert_eq!(first.name, "São Paulo");
    let parts = &first.name_parts;
    assert_eq!(
        (
            parts.before.as_str(),
            parts.matched.as_str(),
            parts.after.as_str()
        ),
        ("", "São P", "aulo")
    );
    assert_eq!(names("HÀ NỘI").first(), None);
    assert_eq!(names("hanoi")[0], "Hanoi");
    let country = run("japan");
    assert_eq!(country.entries[0].country_parts.matched, "Japan");
    let partial = run("viet");
    let hanoi = partial.entries.iter().find(|e| e.name == "Hanoi").unwrap();
    assert_eq!(hanoi.country_parts.matched, "Viet");
    assert_eq!(hanoi.country_parts.after, "nam");
}

#[test]
fn zone_ids_are_searched_when_few_names_match() {
    let results = run("america/argentina");
    assert!(results.entries.iter().any(|e| e.zone.contains("Argentina")));
    assert!(names("new_york").contains(&"New York City".to_owned()));
}

#[test]
fn rows_carry_offset_time_and_the_added_mark() {
    let places = [Place {
        name: "Tokyo".to_owned(),
        zone: "Asia/Tokyo".to_owned(),
    }];
    let now = at("2027-01-07T12:00:00Z");
    let entry = &search("tokyo", now, now, &places).entries[0];
    assert_eq!(
        (entry.offset.as_str(), entry.time.as_str()),
        ("UTC+09:00", "21:00")
    );
    assert_eq!((entry.added, entry.country.as_str()), (Some(0), "Japan"));
}

#[test]
fn the_browse_list_is_popular_then_all_zones_west_to_east() {
    let entries = run("  ").entries;
    assert_eq!(entries[0].heading, Some("Popular"));
    assert_eq!(entries[10].heading, Some("All time zones"));
    assert_eq!(entries.iter().filter(|e| e.heading.is_some()).count(), 2);
    // 356 zones of the table, plus UTC.
    assert_eq!(entries.len(), 10 + 357);
    assert!(entries[10].offset.starts_with("UTC−1"));
    assert!(
        entries
            .last()
            .is_some_and(|e| e.offset.starts_with("UTC+1"))
    );
}

#[test]
fn hostile_queries_find_nothing_and_do_not_panic() {
    let long = "a".repeat(100_000);
    for query in [
        long.as_str(),
        "zzzzqqq",
        "١٢",
        "+١",
        "utc+",
        "++1",
        "\u{301}",
        "\0",
    ] {
        let _ = run(query);
    }
    assert_eq!(
        run("zzzzqqq").message.as_deref(),
        Some("No place found for “zzzzqqq”.")
    );
    assert!(run(&long).message.is_some_and(|m| m.chars().count() < 150));
}

#[test]
fn country_prefixes_come_after_city_names() {
    // Panama City is a city name match; Pakistan's cities match by country only.
    let entries = run("pan").entries;
    let city = entries.iter().position(|e| e.name.starts_with("Pan"));
    let country = entries
        .iter()
        .position(|e| e.country == "Panama" && !e.name.starts_with("Pan"));
    assert!(city < country || country.is_none(), "{city:?} {country:?}");
}

#[test]
fn says_how_a_row_matched_and_what_to_highlight() {
    let cet = run("cet");
    assert_eq!(cet.entries[0].abbreviation.as_deref(), Some("CET"));
    assert_eq!(cet.highlight, Some(0));
    assert!(run("+7").entries.iter().all(|e| e.offset_matched));
    assert_eq!(run("zzzzqqq").highlight, None);
    let places = [Place {
        name: "London".to_owned(),
        zone: "Europe/London".to_owned(),
    }];
    let now = at("2027-01-07T12:00:00Z");
    assert_eq!(search("", now, now, &places).highlight, Some(1));
    assert_eq!(search("london", now, now, &places).highlight, Some(0));
}

#[test]
fn no_listed_name_is_missing_from_the_table() {
    let abbreviated = rules::ABBREVIATIONS
        .iter()
        .flat_map(|(_, list)| list.iter());
    let aliased = rules::CITY_ALIASES.iter().map(|(_, city)| city);
    for candidate in abbreviated.chain(aliased) {
        assert!(rules::lookup(candidate).is_some(), "{candidate}");
    }
    for (name, country) in POPULAR {
        assert!(cities::find(name, country).is_some(), "{name}");
    }
}
