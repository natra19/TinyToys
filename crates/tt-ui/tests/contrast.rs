//! WCAG contrast of the pairs the widgets use, parsed from `ui/tokens.slint`.

use std::collections::HashMap;

const TOKENS: &str = include_str!("../ui/tokens.slint");
const TEXT: f64 = 4.5;
const CONTROL: f64 = 3.0;

/// name -> the hex colours of its definition, in source order (light, dark, light, dark, ...).
fn parse() -> HashMap<String, Vec<u32>> {
    let mut found = HashMap::new();
    let mut current: Option<String> = None;
    for line in TOKENS.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("out property <") {
            current = rest
                .split_once("> ")
                .and_then(|(_, tail)| tail.split_once(':'))
                .map(|(name, _)| name.to_owned());
        }
        let Some(name) = current.clone() else {
            continue;
        };
        for part in line.split('#').skip(1) {
            if let Some(value) = part.get(..6).and_then(|h| u32::from_str_radix(h, 16).ok()) {
                found
                    .entry(name.clone())
                    .or_insert_with(Vec::new)
                    .push(value);
            }
        }
        if line.ends_with(';') && (line.starts_with('}') || line.starts_with("out property")) {
            current = None;
        }
    }
    found
}

fn luminance(rgb: u32) -> f64 {
    let channel = |shift: u32| {
        let c = f64::from((rgb >> shift) & 0xFF) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(16) + 0.7152 * channel(8) + 0.0722 * channel(0)
}

fn ratio(a: u32, b: u32) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

struct Theme<'a> {
    colors: &'a HashMap<String, Vec<u32>>,
    dark: usize,
    failures: Vec<String>,
}

impl Theme<'_> {
    /// `name` or `name.n` for the n-th light/dark pair of a tool.
    fn get(&self, key: &str) -> u32 {
        let (name, pair) = key.split_once('.').unwrap_or((key, "0"));
        let pair: usize = pair.parse().expect("pair index");
        self.colors[name][pair * 2 + self.dark]
    }

    fn check(&mut self, front: &str, back: &str, minimum: f64) {
        let got = ratio(self.get(front), self.get(back));
        if got < minimum {
            let theme = ["light", "dark"][self.dark];
            self.failures
                .push(format!("{theme}: {front} on {back} = {got:.2} < {minimum}"));
        }
    }
}

#[test]
fn every_used_pair_has_enough_contrast() {
    let colors = parse();
    let tools = [
        "copy",
        "pin",
        "color-picker",
        "awake",
        "notes",
        "converter",
        "compare",
        "performance",
        "screen-capture",
        "http-client",
    ];
    let notes = ["straw", "clay", "sage", "mist", "lilac", "paper"];
    let surfaces = ["bg", "surface", "raised"];
    let mut failures = Vec::new();

    for dark in 0..2 {
        let mut theme = Theme {
            colors: &colors,
            dark,
            failures: Vec::new(),
        };
        for back in surfaces {
            for front in ["text", "text2", "danger", "warning"] {
                theme.check(front, back, TEXT);
            }
            theme.check("control-border", back, CONTROL);
        }
        theme.check("off-text", "off", TEXT);
        theme.check("text", "hover", TEXT);
        // button fills, heat cells, the warning badge and message
        for back in ["quiet", "hover"] {
            theme.check("text2", back, TEXT);
            theme.check("danger", back, TEXT);
        }
        theme.check("danger", "warning-fill", TEXT);
        // the tooltip is inverted
        theme.check("surface", "text", TEXT);
        for back in ["quiet", "heat1", "heat2", "heat3", "heat4"] {
            theme.check("text", back, TEXT);
        }
        theme.check("warning", "warning-fill", TEXT);
        for tool in tools {
            let (tint, mid, on_mid, ink) = (
                format!("{tool}.0"),
                format!("{tool}.2"),
                format!("{tool}.3"),
                format!("{tool}.4"),
            );
            theme.check("text", &tint, TEXT);
            theme.check("text2", &tint, TEXT);
            theme.check("danger", &tint, TEXT);
            theme.check(&on_mid, &mid, TEXT);
            theme.check("control-border", &tint, CONTROL);
            // the dot of a marked button
            for back in ["quiet", "hover"] {
                theme.check(&mid, back, CONTROL);
            }
            for back in ["bg", "surface", "raised", tint.as_str()] {
                theme.check(&ink, back, TEXT);
                theme.check(&mid, back, CONTROL);
            }
        }
        // the hour cells of the Time zones grid and the clock-change banner
        theme.check("text", "zone-work", TEXT);
        for back in ["zone-night", "zone-awake"] {
            theme.check("text", back, TEXT);
            // the light theme writes every cell in `text`
            if dark == 1 {
                theme.check("text2", back, TEXT);
            }
        }
        theme.check("text", "warning-fill", TEXT);
        theme.check("warning", "warning-fill", CONTROL);
        // the text viewer: syntax on the three line backgrounds, ink on words and selection
        for back in ["raised", "viewer-removed", "viewer-added"] {
            for part in ["key", "string", "number", "literal", "comment"] {
                theme.check(&format!("syntax-{part}"), back, TEXT);
            }
            theme.check("text", back, TEXT);
            theme.check("text2", back, TEXT);
        }
        for back in [
            "viewer-removed-word",
            "viewer-added-word",
            "viewer-selection",
        ] {
            theme.check("text", back, TEXT);
        }
        failures.append(&mut theme.failures);
    }
    // a note is the same light paper in both themes, with the light theme's text on it
    for note in notes {
        for &back in &colors[note] {
            for front in ["text", "text2", "danger"] {
                let got = ratio(colors[front][0], back);
                if got < TEXT {
                    failures.push(format!("{front} on {note} = {got:.2} < {TEXT}"));
                }
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
fn every_token_group_is_parsed() {
    let colors = parse();
    assert_eq!(colors["text"].len(), 2);
    assert_eq!(colors["notes"].len(), 10);
    assert_eq!(colors["paper"].len(), 2);
}
