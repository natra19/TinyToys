//! Puts the source's single quotes back where the formatter wrote double quotes.

use std::ops::Range;

use granit_parser::{Event, Parser, ScalarStyle};

/// The quoted scalars in order: whether single-quoted, and where.
fn quoted(text: &str) -> impl Iterator<Item = (bool, Range<usize>)> {
    Parser::new_from_str(text)
        .map_while(Result::ok)
        .filter_map(|(event, span)| {
            let single = match event {
                Event::Scalar { style, .. } => match style {
                    ScalarStyle::SingleQuoted { .. } => true,
                    ScalarStyle::DoubleQuoted { .. } => false,
                    _ => return None,
                },
                _ => return None,
            };
            Some((single, span.start.byte_offset()?..span.end.byte_offset()?))
        })
}

pub(super) fn restore(source: &str, formatted: String) -> String {
    let mut out = String::with_capacity(formatted.len());
    let mut copied = 0;
    for ((single, from), (now_single, to)) in quoted(source).zip(quoted(&formatted)) {
        let Some(original) = source.get(from) else {
            break;
        };
        // A quoted scalar over several lines may be indented differently.
        if !single || now_single || original.contains('\n') || to.start < copied {
            continue;
        }
        if let Some(before) = formatted.get(copied..to.start) {
            out.push_str(before);
            out.push_str(original);
            copied = to.end;
        }
    }
    out.push_str(&formatted[copied..]);
    out
}
