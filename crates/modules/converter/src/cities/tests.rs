use super::*;
use crate::clock;

#[test]
fn the_time_zone_database_knows_every_zone_of_the_table() {
    let unknown: Vec<_> = CITIES
        .iter()
        .filter(|city| clock::zone(city.zone).is_none())
        .map(|city| city.zone)
        .collect();
    assert!(unknown.is_empty(), "{unknown:?}");
}

#[test]
fn the_table_parses_completely_and_is_sorted_by_size() {
    let rows = TABLE.lines().skip_while(|line| *line != "@cities").count() - 1;
    assert_eq!(CITIES.len(), rows);
    let zones: std::collections::HashSet<_> = CITIES.iter().map(|c| c.zone).collect();
    assert_eq!((CITIES.len(), zones.len()), (6401, 356));
    assert_eq!(CITIES[0].name, "Shanghai");
    assert_eq!(data_date(), "2026-12-27");
}
