//! Limits for parsing untrusted XML with `roxmltree`, shared by every XML reader.

/// Deepest element nesting; also bounds recursion over the parsed tree.
pub const MAX_DEPTH: usize = 100;
/// Most nodes `roxmltree` may build.
pub const MAX_NODES: u32 = 1_000_000;
/// The parser compares every attribute of an element with all the others.
pub const MAX_ATTRIBUTES: usize = 1000;
/// Namespaces are searched linearly and their URIs compared as strings.
pub const MAX_NAMESPACES: usize = 100;
/// Longest namespace URI.
pub const MAX_NAMESPACE_BYTES: usize = 2048;

/// Whether the attribute or namespace limits are exceeded. Checked before parsing, because
/// these make the parser quadratic.
#[must_use]
pub fn exceeds_limits(text: &str) -> bool {
    let mut namespaces = 0;
    text.split('<').any(|tag| {
        if tag.starts_with(['!', '?', '/']) {
            return false;
        }
        let mut attributes = 0;
        let (mut quote, mut name_end, mut value_start, mut namespace) = (None, 0, 0, false);
        for (index, byte) in tag.bytes().enumerate() {
            match (quote, byte) {
                (Some(open), _) if byte == open => {
                    quote = None;
                    if namespace && index - value_start > MAX_NAMESPACE_BYTES {
                        return true;
                    }
                    name_end = index + 1;
                }
                (Some(_), _) => {}
                (None, b'"' | b'\'') => (quote, value_start) = (Some(byte), index + 1),
                (None, b'=') => {
                    attributes += 1;
                    // The last word before `=`; the first one also has the element name.
                    let before = tag[name_end..index].trim_ascii_end();
                    let name = before.rsplit(|c: char| c.is_ascii_whitespace()).next();
                    namespace = name.is_some_and(|n| n == "xmlns" || n.starts_with("xmlns:"));
                    namespaces += usize::from(namespace);
                }
                (None, b'>') => break,
                (None, _) => {}
            }
        }
        attributes > MAX_ATTRIBUTES || namespaces > MAX_NAMESPACES
    })
}
