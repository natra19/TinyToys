//! One linear pass with `quick-xml`: the parts of the document as source ranges, how deep it
//! is, and which elements must stay as written. Nothing is expanded or fetched.

use std::sync::atomic::{AtomicBool, Ordering};

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::json::error_at;
use crate::{Error, MAX_DEPTH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemKind {
    Start,
    End,
    /// Empty element, comment, processing instruction, declaration or DOCTYPE.
    Markup,
    /// Text of whitespace only.
    Space,
    /// Other text, CDATA or an entity reference.
    Text,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Item {
    pub(crate) kind: ItemKind,
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// For a start tag: the index of its end tag.
    pub(crate) close: usize,
    markup_child: bool,
    text_child: bool,
    preserve: bool,
}

impl Item {
    /// Mixed content, `xml:space="preserve"`, or nothing to indent.
    pub(crate) fn as_written(&self) -> bool {
        self.preserve || self.text_child || !self.markup_child
    }
}

pub(crate) struct Scanned {
    pub(crate) items: Vec<Item>,
    pub(crate) doctype: bool,
}

#[derive(Default)]
struct Scanner {
    items: Vec<Item>,
    /// Indices of the open start tags.
    open: Vec<usize>,
    roots: usize,
    doctype: bool,
}

/// Fails on XML that is not well-formed, as far as `quick-xml` and the top level show it,
/// and on the limits of `tt_core::xml_guard`.
pub(crate) fn scan(text: &str, cancel: &AtomicBool) -> Result<Scanned, Error> {
    if tt_core::xml_guard::exceeds_limits(text) {
        return Err(Error::TooComplexXml);
    }
    let mut reader = Reader::from_str(text);
    let mut scanner = Scanner::default();
    loop {
        if scanner.items.len().is_multiple_of(4096) && cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        let start = offset(reader.buffer_position());
        let event = reader.read_event().map_err(|error| {
            let at = offset(reader.error_position());
            error_at(text, at, &error.to_string())
        })?;
        let end = offset(reader.buffer_position());
        if matches!(event, Event::Eof) {
            break;
        }
        scanner.accept(text, &event, start, end)?;
    }
    if let Some(&open) = scanner.open.last() {
        let at = scanner.items[open].start;
        return Err(error_at(text, at, "element is never closed"));
    }
    if scanner.roots == 0 {
        return Err(error_at(text, text.len(), "no root element"));
    }
    Ok(Scanned {
        items: scanner.items,
        doctype: scanner.doctype,
    })
}

fn offset(position: u64) -> usize {
    usize::try_from(position).unwrap_or(usize::MAX)
}

impl Scanner {
    fn accept(
        &mut self,
        text: &str,
        event: &Event<'_>,
        start: usize,
        end: usize,
    ) -> Result<(), Error> {
        let mut preserve = false;
        let kind = match event {
            Event::Start(tag) => {
                preserve = preserves(tag);
                ItemKind::Start
            }
            Event::End(_) => ItemKind::End,
            Event::Text(part) if part.iter().all(|b| b" \t\r\n".contains(b)) => ItemKind::Space,
            Event::Text(_) | Event::CData(_) | Event::GeneralRef(_) => ItemKind::Text,
            Event::DocType(_) => {
                self.doctype = true;
                ItemKind::Markup
            }
            _ => ItemKind::Markup,
        };
        let element = matches!(event, Event::Start(_) | Event::Empty(_));
        if self.open.is_empty() {
            self.roots += usize::from(element);
            if self.roots > 1 && element {
                return Err(error_at(text, start, "more than one root element"));
            }
            if kind == ItemKind::Text {
                return Err(error_at(text, start, "text outside the root element"));
            }
        }
        self.add(Item {
            kind,
            start,
            end,
            close: 0,
            markup_child: false,
            text_child: false,
            preserve,
        })
    }

    fn add(&mut self, item: Item) -> Result<(), Error> {
        let index = self.items.len();
        if item.kind == ItemKind::End {
            if let Some(open) = self.open.pop() {
                self.items[open].close = index;
            }
        } else if let Some(&parent) = self.open.last() {
            let parent = &mut self.items[parent];
            parent.markup_child |= matches!(item.kind, ItemKind::Start | ItemKind::Markup);
            parent.text_child |= item.kind == ItemKind::Text;
        }
        if item.kind == ItemKind::Start {
            if self.open.len() >= MAX_DEPTH {
                return Err(Error::TooDeep(MAX_DEPTH));
            }
            self.open.push(index);
        }
        self.items.push(item);
        Ok(())
    }
}

fn preserves(tag: &BytesStart<'_>) -> bool {
    matches!(
        tag.try_get_attribute("xml:space"),
        Ok(Some(attribute)) if attribute.value.as_ref() == b"preserve"
    )
}
