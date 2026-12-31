use std::fs;
use std::time::UNIX_EPOCH;

use tempfile::TempDir;

use super::*;
use crate::settings::{SettingsStore, SettingsWarning};

fn load(text: &str) -> (TempDir, SettingsStore, crate::settings::Loaded) {
    let folder = TempDir::new().expect("temp dir");
    let store = SettingsStore::new(folder.path().join("settings.toml"));
    fs::write(store.path(), text).expect("write");
    let loaded = store.load(UNIX_EPOCH).expect("loads");
    (folder, store, loaded)
}

fn keys(warnings: &[SettingsWarning]) -> Vec<&str> {
    let mut keys: Vec<&str> = warnings
        .iter()
        .filter_map(|warning| match warning {
            SettingsWarning::InvalidValue { key } => Some(key.as_str()),
            SettingsWarning::InvalidFile { .. } | SettingsWarning::ShiftInSwitcherHotkey => None,
        })
        .collect();
    keys.sort_unstable();
    keys
}

#[test]
fn a_file_without_the_table_loads_with_defaults() {
    let (_folder, _, loaded) = load("[general]\ntheme = \"dark\"\n");
    assert_eq!(loaded.settings.converter, Converter::default());
    assert!(loaded.warnings.is_empty());
}

#[test]
fn saved_values_load_again() {
    let (_folder, store, loaded) = load("");
    let mut settings = loaded.settings;
    settings.converter = Converter {
        last_tab: ConverterTab::Zones,
        time_mode: TimeMode::Add,
        category: Category::DataSize,
        units: BTreeMap::from([("data_size".to_owned(), ["MB".to_owned(), "GiB".to_owned()])]),
        places: vec![
            Place {
                name: "London".to_owned(),
                zone: "Europe/London".to_owned(),
            },
            Place {
                name: "Tokyo".to_owned(),
                zone: "Asia/Tokyo".to_owned(),
            },
        ],
        home: 1,
        work_start: 0,
        work_end: 24,
        ..Converter::default()
    };
    store.save(&settings).expect("saves");
    let again = store.load(UNIX_EPOCH).expect("loads");
    assert_eq!(again.settings.converter, settings.converter);
    assert!(again.warnings.is_empty());
}

#[test]
fn a_bad_value_costs_only_its_key() {
    let (_folder, _, loaded) = load(
        "[converter]\nenabled = false\nlast_tab = \"money\"\ncategory = \"currency\"\n\
         work_start = 30\nwork_end = 12\nhome = 12\nplaces = [{ name = \"x\" }]\n",
    );
    let converter = loaded.settings.converter;
    assert!(!converter.enabled);
    assert_eq!((converter.work_start, converter.work_end), (9, 12));
    assert_eq!(
        keys(&loaded.warnings),
        [
            "converter.category",
            "converter.home",
            "converter.last_tab",
            "converter.places",
            "converter.work_start",
        ]
    );
}

#[test]
fn values_wrong_together_fall_back() {
    let (_folder, _, loaded) = load(
        "[converter]\nhome = 2\nwork_start = 18\nwork_end = 8\n\
         places = [{ name = \"a\", zone = \"UTC\" }]\n\
         [converter.units]\nlength = [\"m\", \"kg\"]\nmass = [\"kg\", \"lb\"]\n\
         money = [\"m\", \"m\"]\n",
    );
    let converter = loaded.settings.converter;
    assert_eq!(converter.home, 0);
    assert_eq!((converter.work_start, converter.work_end), (9, 17));
    assert_eq!(converter.units.keys().collect::<Vec<_>>(), ["mass"]);
    assert_eq!(converter.places.len(), 1);
    assert_eq!(
        keys(&loaded.warnings),
        [
            "converter.home",
            "converter.units.length",
            "converter.units.money",
            "converter.work_end",
            "converter.work_start",
        ]
    );
}

#[test]
fn more_than_twelve_places_are_refused() {
    let place = "{ name = \"a\", zone = \"UTC\" },";
    let (_folder, _, loaded) = load(&format!("[converter]\nplaces = [{}]\n", place.repeat(13)));
    assert!(loaded.settings.converter.places.is_empty());
    assert_eq!(keys(&loaded.warnings), ["converter.places"]);
}
