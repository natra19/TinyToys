//! What the render tests show.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crate::viewer::{
    Cell, Content, Document, Entry, Language, Layout, ListSource, Mark, Node, Row, RowSource, Side,
};

#[derive(Clone, Copy)]
pub(super) enum Sample<'a> {
    Text(&'a str),
    Lines(usize),
    Json,
    Xml,
    Cjk,
    Long,
    Diff(Layout),
    Tree,
    Capped,
}

const JSON: &str = "{\n  // a comment\n  \"name\": \"Ada Lovelace\",\n  \"born\": 1815,\n  \"active\": true,\n  \"notes\": null,\n  \"tags\": [\"math\", \"first program\"],\n  /* block\n     comment */\n  \"bio\": \"Wrote the first algorithm intended to be carried out by a machine, in 1843.\"\n}\n";

const XML: &str = "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE order>\n<order id=\"17\" currency='EUR'>\n\t<!-- first item -->\n\t<item sku=\"A-1\">Tea &amp; cups</item>\n\t<note><![CDATA[<keep> this ]]></note>\n</order>\n";

const CJK: &str = "English, Tiếng Việt có dấu, é e\u{301}\n漢字かな混じりの文章です。これは長い行なので折り返されます。漢字かな混じりの文章です。\n한글 텍스트도 여기에 있습니다\nemoji 😀 ✅ 🎉 👨\u{200d}👩\u{200d}👧 🇻🇳 then text |\n\tTab\tstops\there\ncontrol \u{1}\u{7} and reorder \u{202e} marks\n    leading and trailing    \n|end";

const OLD: &str = "{\n  \"name\": \"tinytoys\",\n  \"version\": \"0.1.0\",\n  \"edition\": 2021,\n  \"a\": 1,\n  \"b\": 2,\n  \"c\": 3,\n  \"d\": 4,\n  \"e\": 5,\n  \"f\": 6,\n  \"license\": \"MIT\",\n  \"old\": true\n}\n";

const NEW: &str = "{\n  \"name\": \"tinytoys\",\n  \"version\": \"0.2.0\",\n  \"edition\": 2024,\n  \"a\": 1,\n  \"b\": 2,\n  \"c\": 3,\n  \"d\": 4,\n  \"e\": 5,\n  \"f\": 6,\n  \"license\": \"MIT\",\n  \"authors\": [\"Ada\", \"Grace\", \"a list long enough to wrap onto a second row here\"],\n}\n";

fn document(text: &str, language: Language) -> Document {
    Document::new(Arc::from(text), language, &AtomicBool::new(false)).expect("document")
}

fn plain(text: &str, language: Language) -> Content {
    Content::plain(document(text, language))
}

fn cell(side: Side, line: u32, mark: Mark, words: &[(u32, u32)]) -> Option<Cell> {
    Some(Cell {
        side,
        line,
        mark,
        words: words.iter().map(|&(a, b)| a..b).collect(),
        cr: false,
    })
}

fn context(left: u32, right: u32) -> Row {
    Row::Text {
        left: cell(Side::Left, left, Mark::Context, &[]),
        right: cell(Side::Right, right, Mark::Context, &[]),
    }
}

fn diff(layout: Layout) -> Content {
    let changed = |line, words: &[(u32, u32)], side| cell(side, line, Mark::Changed, words);
    let mut rows: Vec<Row> = vec![context(0, 0), context(1, 1)];
    let pairs = [(2, [(14, 19)]), (3, [(13, 17)])];
    let removed = Row::Text {
        left: cell(Side::Left, 11, Mark::Removed, &[]),
        right: None,
    };
    let added = Row::Text {
        left: None,
        right: cell(Side::Right, 11, Mark::Added, &[]),
    };
    if layout == Layout::Unified {
        for (side, pick) in [(Side::Left, true), (Side::Right, false)] {
            for (line, words) in &pairs {
                let found = changed(*line, words, side);
                rows.push(Row::Text {
                    left: found.clone().filter(|_| pick),
                    right: found.filter(|_| !pick),
                });
            }
        }
    } else {
        for (line, words) in &pairs {
            rows.push(Row::Text {
                left: changed(*line, words, Side::Left),
                right: changed(*line, words, Side::Right),
            });
        }
    }
    let mut entries: Vec<Entry> = rows.into_iter().map(Entry::Row).collect();
    let hidden: Vec<Row> = (4..9).map(|i| context(i, i)).collect();
    entries.push(Entry::Gap(Arc::from(hidden)));
    entries.push(Entry::Row(context(9, 9)));
    entries.push(Entry::Row(context(10, 10)));
    entries.extend([added, removed].into_iter().map(Entry::Row));
    entries.push(Entry::Row(context(12, 12)));
    Content {
        documents: [
            Some(document(OLD, Language::Json)),
            Some(document(NEW, Language::Json)),
        ],
        rows: Arc::new(ListSource::new(layout, entries)),
    }
}

fn tree() -> Content {
    let node = |depth, open: Option<bool>, name: &str, value: &str| {
        Entry::Row(Row::Node(Node {
            depth,
            open,
            name: name.into(),
            value: value.into(),
            duplicate: name == "name" && depth == 1 && value.contains("Grace"),
            hit: value.contains("Lovelace"),
            ..Node::default()
        }))
    };
    let entries = vec![
        node(0, Some(true), "$", "4 items"),
        node(1, None, "name", "\"Ada Lovelace\""),
        node(1, None, "name", "\"Grace\""),
        node(1, Some(true), "tags", "2 items"),
        node(2, None, "0", "\"math\""),
        node(2, None, "1", "\"first program\""),
        node(1, Some(false), "address", "3 items"),
    ];
    Content {
        documents: [None, None],
        rows: Arc::new(ListSource::new(Layout::Tree, entries)) as Arc<dyn RowSource>,
    }
}

pub(super) fn sample(which: Sample<'_>) -> Content {
    match which {
        Sample::Text(text) => plain(text, Language::Plain),
        Sample::Lines(count) => {
            let text: String = (1..=count).map(|i| format!("line {i}\n")).collect();
            plain(&text, Language::Plain)
        }
        Sample::Json => plain(JSON, Language::Json),
        Sample::Xml => plain(XML, Language::Xml),
        Sample::Cjk => plain(CJK, Language::Plain),
        Sample::Long => {
            let line = "{\"id\":1,\"value\":\"abcdefghij\",\"ok\":false},".repeat(12);
            plain(&format!("short\n[{line}]\nshort again"), Language::Json)
        }
        Sample::Diff(layout) => diff(layout),
        Sample::Tree => tree(),
        Sample::Capped => plain(&"0\n".repeat(500_001), Language::Plain),
    }
}

/// The name, content and size of each picture.
pub(super) fn pictures() -> Vec<(&'static str, Sample<'static>, u32, u32)> {
    vec![
        (
            "plain",
            Sample::Text("Plain text,\nthree lines,\nnothing else."),
            560,
            120,
        ),
        ("json", Sample::Json, 560, 300),
        ("xml", Sample::Xml, 560, 220),
        ("cjk-emoji", Sample::Cjk, 440, 260),
        ("long-lines", Sample::Long, 560, 280),
        ("side-by-side", Sample::Diff(Layout::SideBySide), 900, 300),
        ("unified", Sample::Diff(Layout::Unified), 600, 360),
        ("tree", Sample::Tree, 440, 160),
        ("capped", Sample::Capped, 560, 80),
    ]
}
