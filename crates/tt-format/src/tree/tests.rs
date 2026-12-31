use std::sync::atomic::AtomicBool;

use super::*;
use crate::Indent;

fn build(format: Format, text: &str) -> Tree {
    Tree::build(format, text, &AtomicBool::new(false)).expect("valid")
}

fn rows(tree: &Tree) -> Vec<String> {
    (0..tree.len())
        .filter_map(|i| tree.row(i))
        .map(|r| format!("{}{}={}", "  ".repeat(r.depth), r.name, r.value))
        .collect()
}

fn hits(tree: &mut Tree, query: &str) -> Vec<String> {
    let found = tree
        .search(query, &AtomicBool::new(false))
        .expect("not cancelled");
    found
        .into_iter()
        .map(|id| {
            let row = tree.reveal(id).expect("revealed");
            tree.path(row).expect("row")
        })
        .collect()
}

const JSON: &str = r#"{"items":[{"first name":"Ann\u0041","n":1.50}],"a\"b":null,"d":1,"d":{}}"#;

/// AC-05.
#[test]
fn json_rows_start_with_the_first_level_open() {
    let mut tree = build(Format::Json, JSON);
    assert_eq!(
        rows(&tree),
        ["$=", "  items=", "    0=", "  a\"b=null", "  d=1", "  d="]
    );
    let items = tree.row(1).expect("row");
    assert_eq!((items.children, items.expanded), (Some(1), true));
    assert!(!items.duplicate);
    assert!(tree.row(4).expect("row").duplicate && tree.row(5).expect("row").duplicate);
    assert_eq!(tree.row(5).expect("row").children, Some(0));
    tree.expand(2);
    assert_eq!(tree.row(3).expect("row").value, "\"Ann\\u0041\"");
    assert_eq!(tree.parent_row(3), Some(2));
    tree.collapse(0);
    assert_eq!(tree.len(), 1);
}

/// AC-05.
#[test]
fn json_paths_and_values_follow_the_rules() {
    let mut tree = build(Format::Json, JSON);
    assert_eq!(hits(&mut tree, "ANNA"), ["$.items[0][\"first name\"]"]);
    assert_eq!(hits(&mut tree, "1.5"), ["$.items[0].n"]);
    assert_eq!(hits(&mut tree, "a\"b"), ["$[\"a\\\"b\"]"]);
    assert_eq!(hits(&mut tree, "d"), ["$.d", "$.d"]);
    // The index of `items[0]` is not a name.
    assert_eq!(hits(&mut tree, "0"), ["$.items[0].n"]);
    let value = |tree: &Tree, row| tree.copy_value(row, Indent::Two).expect("copies");
    assert_eq!(value(&tree, 3), "AnnA");
    assert_eq!(value(&tree, 4), "1.50");
    assert_eq!(
        value(&tree, 2),
        "{\r\n  \"first name\": \"Ann\\u0041\",\r\n  \"n\": 1.50\r\n}"
    );
}

#[test]
fn a_copied_container_keeps_comments_and_numbers() {
    let tree = build(Format::Jsonc, "{\"a\":[1.0,// x\n2,],}");
    assert_eq!(
        tree.copy_value(1, Indent::Tab).expect("copies"),
        "[\n\t1.0, // x\n\t2,\n]"
    );
}

/// AC-05.
#[test]
fn xml_paths_values_and_rows() {
    let source = "  <o:order xmlns:o='u' id=\"A&amp;1\"><item/><item k='2'>x &lt; y<![CDATA[!]]></item><note>a<b/>c</note><!-- n --></o:order>";
    let mut tree = build(Format::Xml, source);
    assert_eq!(
        rows(&tree),
        [
            "o:order=",
            "  @id=A&1",
            "  item=",
            "  item=x < y!",
            "    @k=2",
            "  note=",
            "    #text=a",
            "    b=",
            "    #text=c"
        ]
    );
    assert_eq!(tree.path(3).as_deref(), Some("/o:order/item[2]"));
    assert_eq!(tree.path(1).as_deref(), Some("/o:order/@id"));
    assert_eq!(hits(&mut tree, "K"), ["/o:order/item[2]/@k"]);
    assert_eq!(hits(&mut tree, "c"), ["/o:order/note/text()[2]"]);
    let value = |row| tree.copy_value(row, Indent::Two).expect("copies");
    assert_eq!(value(0), source.trim_start());
    assert_eq!(value(1), "A&1");
}

#[test]
fn a_doctype_has_no_tree_and_other_formats_have_none() {
    let cancel = AtomicBool::new(false);
    let failed = |format, text| Tree::build(format, text, &cancel).err();
    assert_eq!(
        failed(Format::Xml, "<!DOCTYPE a><a/>"),
        Some(Error::Doctype)
    );
    assert_eq!(failed(Format::Yaml, "a: 1"), Some(Error::NoTree));
}

#[test]
fn long_values_are_cut_at_two_hundred_characters() {
    let tree = build(Format::Json, &format!("\"{}\"", "中".repeat(300)));
    assert_eq!(
        tree.row(0).expect("row").value.chars().count(),
        MAX_VALUE_CHARS
    );
}

/// AC-09.
#[test]
fn node_and_row_limits() {
    let text = format!("[{}1]", "1,".repeat(MAX_TREE_NODES - 2));
    let mut tree = build(Format::Json, &text);
    assert_eq!(tree.node_count(), MAX_TREE_NODES);
    assert_eq!(tree.len(), MAX_TREE_NODES);
    assert_eq!(tree.expand_all(), Err(Error::TooManyRows));
    assert_eq!(tree.row(999_999).expect("last").name, "999998");
    let over = format!("[{}1]", "1,".repeat(MAX_TREE_NODES - 1));
    let cancel = AtomicBool::new(false);
    assert_eq!(
        Tree::build(Format::Json, &over, &cancel).err(),
        Some(Error::TooManyItems)
    );
    let mut small = build(Format::Json, "[[[1]]]");
    small.expand_all().expect("small");
    assert_eq!(small.len(), 4);
}

/// AC-09.
#[test]
fn deep_documents_are_refused() {
    let cancel = AtomicBool::new(false);
    let failed = |format, text: String| Tree::build(format, &text, &cancel).err();
    assert_eq!(
        failed(Format::Json, "[".repeat(10_000)),
        Some(Error::TooDeep(500))
    );
    assert_eq!(
        failed(Format::Xml, "<a>".repeat(10_000)),
        Some(Error::TooDeep(100))
    );
}

#[test]
fn the_hit_set_is_made_with_the_hits() {
    let tree =
        Tree::build(Format::Json, "[\"x\",\"y\",\"x\"]", &AtomicBool::new(false)).expect("a tree");
    let hits = tree.hits("x", &AtomicBool::new(false)).expect("hits");
    assert_eq!(hits.list.len(), 2);
    assert!(hits.list.iter().all(|id| hits.set.contains(id)));
}
