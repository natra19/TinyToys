use super::*;

const TIME: LocalTime = LocalTime {
    year: 2026,
    month: 12,
    day: 26,
    hour: 3,
    minute: 5,
    second: 9,
};

#[test]
fn any_text_is_written_back_byte_for_byte() {
    for text in [
        "",
        "hello",
        "a\r\nb\nc",
        "\u{FEFF}bom\r\n",
        "---\r\ncreated: 2026-12-26T03:05:09\r\ncolor: sage\r\ntext_size: 16\r\n---\r\nbody",
        "---\ntitle: \"x\"\ntags:\n  - a\n# note\ncolor: 'mist'\n---\n\nbody\n",
        "\u{FEFF}---\ncolor: purple\ntext_size: 99\ncreated: yesterday\n---\nx",
        "---\ncolor: clay\ncolor: sage\n---",
        "---\n---\n---\nfoo: 1\n---\n",
        "---\n\nnot front matter\n---\n",
        "---\nunclosed: yes\n",
        "--- \r\ncolor: clay\r\n---\t\r\n---\r\n",
        "----\na: 1\n----\n",
    ] {
        assert_eq!(Document::parse(text).to_text(), text, "{text:?}");
    }
}

#[test]
fn values_are_read() {
    let doc = Document::parse(
        "---\ncreated: 2026-12-26T03:05:09\ncolor: \"sage\"\ntext_size: 40\ndeleted: 2026-12-26 03:05:09\n---\nbody",
    );
    assert_eq!(doc.meta.created, Some(TIME));
    assert_eq!(doc.meta.deleted, Some(TIME));
    assert_eq!(doc.meta.color, NoteColor::Sage);
    assert_eq!(doc.meta.text_size, MAX_TEXT_SIZE);
    assert_eq!(doc.body, "body");
}

#[test]
fn a_body_of_rules_and_prose_is_not_front_matter() {
    for text in ["---\n\nprose\n---\n", "---\nHello there\n---\n"] {
        assert_eq!(Document::parse(text).body, text);
    }
}

#[test]
fn only_changed_lines_are_rewritten() {
    let text = "---\ntitle:  x\ncolor: \"clay\"\ntext_size: 99\n---\nbody\r\n";
    let mut doc = Document::parse(text);
    doc.meta.color = NoteColor::Mist;
    doc.meta.deleted = Some(TIME);
    let written = doc.to_text();
    assert_eq!(
        written,
        "---\ntitle:  x\ncolor: mist\ntext_size: 99\ndeleted: 2026-12-26T03:05:09\n---\nbody\r\n"
    );
    let mut back = Document::parse(&written);
    back.meta.deleted = None;
    assert_eq!(
        back.to_text(),
        "---\ntitle:  x\ncolor: mist\ntext_size: 99\n---\nbody\r\n"
    );
}

#[test]
fn a_new_note_uses_crlf() {
    let doc = Document {
        meta: Meta::new(TIME, NoteColor::Lilac, 14),
        body: "hi".to_owned(),
    };
    let text = doc.to_text();
    assert_eq!(
        text,
        "---\r\ncreated: 2026-12-26T03:05:09\r\ncolor: lilac\r\ntext_size: 14\r\n---\r\nhi"
    );
    let back = Document::parse(&text);
    assert_eq!(back.meta.created, Some(TIME));
    assert_eq!(back.body, "hi");
}

#[test]
fn a_file_without_front_matter_gets_one_only_when_needed() {
    let mut doc = Document::parse("a\nb");
    assert_eq!(doc.to_text(), "a\nb");
    doc.meta.color = NoteColor::Sage;
    assert_eq!(doc.to_text(), "---\ncolor: sage\ntext_size: 14\n---\na\nb");
}

#[test]
fn a_body_that_looks_like_front_matter_stays_body() {
    for body in ["---\nkey: v\n---\n", "---\n---\ntail"] {
        let doc = Document {
            meta: Meta::default(),
            body: body.to_owned(),
        };
        assert_eq!(Document::parse(&doc.to_text()).body, body);
        let doc = Document {
            meta: Meta::new(TIME, NoteColor::Straw, 14),
            body: body.to_owned(),
        };
        assert_eq!(Document::parse(&doc.to_text()).body, body);
    }
}

#[test]
fn debug_shows_no_content() {
    let doc = Document::parse("---\nsecretkey: secretvalue\n---\nsecretbody");
    assert!(!format!("{doc:?}").contains("secret"));
}
