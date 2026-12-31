//! The pins of the Windows 11 Start menu, as `Export-StartLayout` writes them:
//! `{"pinnedList": [{"packagedAppId": …}, {"desktopAppId": …}, {"desktopAppLink": …}]}`.
//! Web links (`secondaryTile`, `.url` shortcuts) and unknown entries are dropped.

use std::collections::HashSet;

use serde_json::Value;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pin {
    /// An `shell:AppsFolder` id, of a packaged or a desktop app.
    App(String),
    /// A shortcut file, possibly starting with a `%VAR%`.
    Link(String),
}

/// The pins in Start's order, each once. Empty for anything that is not this format, such as
/// the XML of Windows 10.
pub fn parse_pins(bytes: &[u8]) -> Vec<Pin> {
    let text = decode(bytes);
    let Ok(document) = serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let Some(list) = document.get("pinnedList").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    list.iter()
        .filter_map(pin)
        .filter(|pin| match pin {
            Pin::App(id) => seen.insert(("app", id.to_lowercase())),
            Pin::Link(path) => seen.insert(("link", path.to_lowercase())),
        })
        .collect()
}

/// UTF-8, or UTF-16 with a byte order mark.
fn decode(bytes: &[u8]) -> String {
    let units = |from: fn([u8; 2]) -> u16, rest: &[u8]| {
        let units: Vec<u16> = rest.as_chunks::<2>().0.iter().map(|c| from(*c)).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => units(u16::from_le_bytes, rest),
        [0xFE, 0xFF, rest @ ..] => units(u16::from_be_bytes, rest),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

fn pin(entry: &Value) -> Option<Pin> {
    if entry.get("secondaryTile").is_some() {
        return None;
    }
    let text = |key: &str| {
        let value = entry.get(key)?.as_str()?.trim();
        (!value.is_empty()).then(|| value.to_owned())
    };
    if let Some(id) = text("packagedAppId").or_else(|| text("desktopAppId")) {
        return Some(Pin::App(id));
    }
    let link = text("desktopAppLink")?;
    link.to_lowercase()
        .ends_with(".lnk")
        .then_some(Pin::Link(link))
}
