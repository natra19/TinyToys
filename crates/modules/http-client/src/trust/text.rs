//! Text someone else wrote, made safe to show in a dialog of the app: one line, no control or
//! bidirectional characters, and short enough that it cannot push the app's own words away.

use unicode_segmentation::UnicodeSegmentation;

/// Names of secrets, collections, requests and files.
pub(crate) const NAME: usize = 60;
/// A host is never cut at its end, where the real domain is.
const HOST: usize = 260;
const PATH: usize = 260;

fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{00AD}'
                | '\u{034F}'
                | '\u{061C}'
                | '\u{115F}'
                | '\u{1160}'
                | '\u{180E}'
                | '\u{200B}'..='\u{200F}'
                | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}'
                | '\u{3164}'
                | '\u{FEFF}'
                | '\u{FFA0}'
                | '\u{FFF9}'..='\u{FFFB}'
                | '\u{E0000}'..='\u{E007F}'
        )
}

fn one_line(text: &str) -> String {
    let spaced: String = text
        .chars()
        .filter_map(|c| {
            if c.is_whitespace() {
                Some(' ')
            } else {
                (!is_hidden(c)).then_some(c)
            }
        })
        .collect();
    spaced
        .split(' ')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` as one line of at most `most` graphemes, and at most four code points for each.
pub(crate) fn shown(text: &str, most: usize) -> String {
    let line = one_line(text);
    let mut out = String::new();
    let mut points = 0;
    for (at, grapheme) in line.graphemes(true).enumerate() {
        points += grapheme.chars().count();
        if at == most || points > 4 * most {
            out.push('…');
            break;
        }
        out.push_str(grapheme);
    }
    out
}

pub(crate) fn name(text: &str) -> String {
    shown(text, NAME)
}

/// Cut in the middle, keeping the end.
fn middle(text: &str, most: usize) -> String {
    let line = one_line(text);
    let all: Vec<&str> = line.graphemes(true).collect();
    if all.len() <= most {
        return line;
    }
    let head = most / 3;
    let tail = most - head;
    format!(
        "{}…{}",
        all[..head].concat(),
        all[all.len() - tail..].concat()
    )
}

pub(crate) fn host(text: &str) -> String {
    let shown = middle(text, HOST);
    // judged on the host as written: the cut adds a mark of its own
    let english = text.replace(tt_http::mask::MASK, "").is_ascii();
    if english {
        shown
    } else {
        format!("{shown} (has non-English letters)")
    }
}

/// One line, all of it: for a list that scrolls, where nothing may be left out.
pub(crate) fn full(text: &str) -> String {
    one_line(text)
}

pub(crate) fn path(text: &str) -> String {
    middle(text, PATH)
}
