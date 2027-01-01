//! Turns a TOML document into [`Settings`] key by key, and back.

use serde::Serialize;
use serde::de::DeserializeOwned;
use toml::{Table, Value};

use super::{Performance, Settings, SettingsWarning, WindowSwitcher, migrate};
use crate::Hotkey;

const GENERAL: &str = "general";
const ADVANCED_COPY: &str = "advanced_copy";
const DESK_NOTES: &str = "desk_notes";
const ALWAYS_ON_TOP: &str = "always_on_top";
const COLOR_PICKER: &str = "color_picker";
const AWAKE: &str = "awake";
const CONVERTER: &str = "converter";
const COMPARE_FORMAT: &str = "compare_format";
const PERFORMANCE: &str = "performance";
const QUICK_ACCESS: &str = "quick_access";
const WINDOW_SWITCHER: &str = "window_switcher";
const SCREEN_CAPTURE: &str = "screen_capture";
const HTTP_CLIENT: &str = "http_client";
/// The one table inside a table.
const OVERLAY: &str = "overlay";

pub(super) fn from_document(
    document: Table,
) -> Result<(Settings, Vec<SettingsWarning>), toml::de::Error> {
    let mut warnings = Vec::new();
    let w = &mut warnings;
    let mut settings = Settings {
        general: read_table(&document, GENERAL, w)?,
        advanced_copy: read_table(&document, ADVANCED_COPY, w)?,
        desk_notes: read_table(&document, DESK_NOTES, w)?,
        always_on_top: read_table(&document, ALWAYS_ON_TOP, w)?,
        color_picker: read_table(&document, COLOR_PICKER, w)?,
        awake: read_table(&document, AWAKE, w)?,
        converter: read_table(&document, CONVERTER, w)?,
        compare_format: read_table(&document, COMPARE_FORMAT, w)?,
        performance: read_performance(&document, w)?,
        quick_access: read_table(&document, QUICK_ACCESS, w)?,
        window_switcher: read_table(&document, WINDOW_SWITCHER, w)?,
        screen_capture: read_table(&document, SCREEN_CAPTURE, w)?,
        http_client: read_table(&document, HTTP_CLIENT, w)?,
        document,
    };
    let dropped = settings.converter.drop_inconsistent();
    warnings.extend(
        dropped
            .into_iter()
            .map(|key| SettingsWarning::InvalidValue {
                key: format!("{CONVERTER}.{key}"),
            }),
    );
    let loaded = settings.document.clone();
    migrate::run(&mut settings, &loaded);
    migrate::windows_keys(&mut settings, &loaded);
    if shifted_switcher(&settings.document) {
        warnings.push(SettingsWarning::ShiftInSwitcherHotkey);
    }
    Ok((settings, warnings))
}

fn shifted_switcher(document: &Table) -> bool {
    document
        .get(WINDOW_SWITCHER)
        .and_then(|table| table.get("open_hotkey"))
        .and_then(Value::as_str)
        .and_then(|text| text.parse::<Hotkey>().ok())
        .is_some_and(WindowSwitcher::refuses)
}

/// `[performance]` with `[performance.overlay]`, each read key by key.
fn read_performance(
    document: &Table,
    warnings: &mut Vec<SettingsWarning>,
) -> Result<Performance, toml::de::Error> {
    let mut outer = document.clone();
    let inner = match outer.get_mut(PERFORMANCE) {
        Some(Value::Table(table)) => table.remove(OVERLAY),
        _ => None,
    };
    let mut performance: Performance = read_table(&outer, PERFORMANCE, warnings)?;
    if let Some(value) = inner {
        let missing_order = value
            .as_table()
            .is_some_and(|table| !table.contains_key("order"));
        let mut inner = Table::new();
        inner.insert(OVERLAY.to_owned(), value);
        let mut found = Vec::new();
        performance.overlay = read_table(&inner, OVERLAY, &mut found)?;
        if missing_order {
            performance.overlay.order = super::Overlay::legacy_order();
        }
        warnings.extend(found.into_iter().map(|warning| match warning {
            SettingsWarning::InvalidValue { key } => SettingsWarning::InvalidValue {
                key: format!("{PERFORMANCE}.{key}"),
            },
            other => other,
        }));
    }
    Ok(performance)
}

/// Takes the user's keys one at a time over the defaults, so that a bad value costs only its
/// own key. Fails only if the defaults themselves do not round-trip.
fn read_table<T>(
    document: &Table,
    name: &str,
    warnings: &mut Vec<SettingsWarning>,
) -> Result<T, toml::de::Error>
where
    T: Default + Serialize + DeserializeOwned,
{
    let invalid = |key: String| SettingsWarning::InvalidValue { key };
    let user = match document.get(name) {
        None => return Ok(T::default()),
        Some(Value::Table(user)) => user,
        Some(_) => {
            warnings.push(invalid(name.to_owned()));
            return Ok(T::default());
        }
    };
    let mut good =
        Table::try_from(T::default()).map_err(<toml::de::Error as serde::de::Error>::custom)?;
    for (key, value) in user {
        if !good.contains_key(key) {
            continue;
        }
        let mut candidate = good.clone();
        candidate.insert(key.clone(), value.clone());
        if candidate.clone().try_into::<T>().is_ok() {
            good = candidate;
        } else {
            warnings.push(invalid(format!("{name}.{key}")));
        }
    }
    good.try_into()
}

/// The loaded document with every known key replaced by its current value.
pub(super) fn to_document(settings: &Settings) -> Result<Table, toml::ser::Error> {
    let mut document = settings.document.clone();
    document.insert(migrate::MARKER.to_owned(), Value::Integer(migrate::CURRENT));
    write_table(&mut document, GENERAL, &settings.general)?;
    write_table(&mut document, ADVANCED_COPY, &settings.advanced_copy)?;
    write_table(&mut document, DESK_NOTES, &settings.desk_notes)?;
    write_table(&mut document, ALWAYS_ON_TOP, &settings.always_on_top)?;
    write_table(&mut document, COLOR_PICKER, &settings.color_picker)?;
    write_table(&mut document, AWAKE, &settings.awake)?;
    write_table(&mut document, CONVERTER, &settings.converter)?;
    write_table(&mut document, COMPARE_FORMAT, &settings.compare_format)?;
    write_table(&mut document, QUICK_ACCESS, &settings.quick_access)?;
    write_table(&mut document, WINDOW_SWITCHER, &settings.window_switcher)?;
    write_table(&mut document, SCREEN_CAPTURE, &settings.screen_capture)?;
    write_table(&mut document, HTTP_CLIENT, &settings.http_client)?;
    // keys of the inner table that this version does not know are kept, as everywhere
    let loaded = document
        .get(PERFORMANCE)
        .and_then(|table| table.get(OVERLAY))
        .and_then(Value::as_table)
        .cloned();
    write_table(&mut document, PERFORMANCE, &settings.performance)?;
    if let Some(mut overlay) = loaded {
        overlay.extend(Table::try_from(&settings.performance.overlay)?);
        if let Some(Value::Table(table)) = document.get_mut(PERFORMANCE) {
            table.insert(OVERLAY.to_owned(), Value::Table(overlay));
        }
    }
    Ok(document)
}

fn write_table<T: Serialize>(
    document: &mut Table,
    name: &str,
    values: &T,
) -> Result<(), toml::ser::Error> {
    let known = Table::try_from(values)?;
    match document.get_mut(name) {
        Some(Value::Table(table)) => table.extend(known),
        _ => {
            document.insert(name.to_owned(), Value::Table(known));
        }
    }
    Ok(())
}
