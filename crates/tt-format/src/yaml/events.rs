//! The event stream of `granit-parser`: depth, and whether two texts say the same.

use std::sync::atomic::{AtomicBool, Ordering};

use granit_parser::{Event, Parser};

use crate::guard::Estimate;
use crate::{Error, MAX_DEPTH};

/// Refuses deep nesting. A syntax error ends the check: the validator reports it.
pub(super) fn check_depth(text: &str, cancel: &AtomicBool) -> Result<(), Error> {
    let mut depth = 0_usize;
    for (index, item) in Parser::new_from_str(text).enumerate() {
        if index.is_multiple_of(4096) && cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let event = match item {
            Ok((event, _)) => event,
            // The scanner reads ahead, so it can hit its own limit before ours shows.
            Err(error) if error.to_string().contains("recursion limit") => {
                return Err(Error::TooDeep(MAX_DEPTH));
            }
            Err(_) => break,
        };
        match event {
            Event::MappingStart { .. } | Event::SequenceStart { .. } => {
                depth += 1;
                if depth > MAX_DEPTH {
                    return Err(Error::TooDeep(MAX_DEPTH));
                }
            }
            Event::MappingEnd { .. } | Event::SequenceEnd { .. } => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }
    Ok(())
}

/// The formatter gives every item of a flow collection its own indented line.
pub(super) fn check_output(text: &str, width: usize, cancel: &AtomicBool) -> Result<(), Error> {
    let mut depth = 0_usize;
    let mut estimate = Estimate::default();
    for (index, item) in Parser::new_from_str(text).enumerate() {
        if index.is_multiple_of(4096) && cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        match item.map(|(event, _)| event) {
            Ok(Event::MappingStart { .. } | Event::SequenceStart { .. }) => depth += 1,
            Ok(Event::MappingEnd { .. } | Event::SequenceEnd { .. }) => {
                depth = depth.saturating_sub(1);
            }
            Ok(Event::Scalar { .. } | Event::Alias { .. }) => {}
            Ok(_) => continue,
            Err(_) => break,
        }
        estimate.boundary(depth, width)?;
    }
    Ok(())
}

pub(super) fn starts_with_collection(text: &str) -> bool {
    Parser::new_from_str(text)
        .map_while(Result::ok)
        .map(|(event, _)| event)
        .find(|event| {
            !matches!(
                event,
                Event::StreamStart { .. }
                    | Event::DocumentStart { .. }
                    | Event::Comment { .. }
                    | Event::Anchor { .. }
            )
        })
        .is_some_and(|event| {
            matches!(
                event,
                Event::MappingStart { .. } | Event::SequenceStart { .. }
            )
        })
}

/// Same data (values, styles, tags, anchors, documents) and the same comments, in order.
pub(super) fn same_content(left: &str, right: &str) -> bool {
    // `Event` has no `PartialEq`; its debug text holds everything it says.
    fn data(text: &str) -> impl Iterator<Item = Option<String>> {
        Parser::new_from_str(text)
            .map(|item| item.ok().map(|(event, _)| event))
            .filter(|event| !matches!(event, Some(Event::Comment { .. })))
            .map(|event| event.map(|event| format!("{event:?}")))
    }
    fn comments(text: &str) -> impl Iterator<Item = String> {
        Parser::new_from_str(text).filter_map(|item| match item {
            Ok((Event::Comment { value, .. }, _)) => Some(value.trim_end().to_owned()),
            _ => None,
        })
    }
    data(left).eq(data(right)) && comments(left).eq(comments(right))
}
