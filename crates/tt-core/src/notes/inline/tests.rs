use std::time::Instant;

use i_slint_common::styled_text::{Style, parse_interpolated};

use super::*;

/// What the real Slint parser shows, with tags around the styled parts.
fn shown(markdown: &str) -> (String, String) {
    let (paragraphs, errors) = parse_interpolated::<&[_]>(markdown, &[]);
    assert!(errors.is_empty(), "{markdown:?}: {errors:?}");
    assert!(paragraphs.len() <= 1, "{markdown:?}");
    let Some(paragraph) = paragraphs.first() else {
        return Default::default();
    };
    // (position, closing, order among equals, tag)
    let mut tags = Vec::new();
    for span in &paragraph.formatting {
        let range = &span.range;
        let name = match span.style {
            Style::Emphasis => "i".to_owned(),
            Style::Strong => "b".to_owned(),
            Style::Strikethrough => "s".to_owned(),
            Style::Code => "c".to_owned(),
            Style::Link => {
                let link = paragraph.links.iter().find(|(r, _)| r == range);
                format!("a {}", link.map_or("", |(_, url)| url))
            }
            Style::Underline | Style::Color(_) => panic!("injected style in {markdown:?}"),
        };
        let close = name.split(' ').next().unwrap_or("").to_owned();
        let length = range.len() as isize;
        tags.push((range.start, 1, -length, format!("<{name}>")));
        tags.push((range.end, 0, length, format!("</{close}>")));
    }
    // Of two spans with the same range, the one opened first closes last.
    tags.sort_by(|a, b| {
        let names = if a.1 == 1 {
            a.3.cmp(&b.3)
        } else {
            b.3.cmp(&a.3)
        };
        (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)).then(names)
    });
    let mut annotated = String::new();
    let mut done = 0;
    for (at, _, _, tag) in tags {
        annotated.push_str(&paragraph.text[done..at]);
        annotated.push_str(&tag);
        done = at;
    }
    annotated.push_str(&paragraph.text[done..]);
    (paragraph.text.clone(), annotated)
}

#[test]
fn golden_pairs_show_the_supported_subset_and_nothing_else() {
    let golden = include_str!("../../../tests/golden/notes/styled.txt");
    for line in golden.lines().skip(1) {
        let (input, expected) = line.split_once('\t').expect("a tab");
        let out = styled(input).unwrap_or_else(|| panic!("plain: {input:?}"));
        assert_eq!(shown(&out).1, expected, "{input:?} became {out:?}");
    }
}

#[test]
fn placeholder_and_line_breaks_are_drawn_as_plain_text() {
    assert_eq!(styled("a\u{e541}"), None);
    assert_eq!(styled("a\rb"), None);
    assert_eq!(styled("a\nb"), None);
    assert_eq!(styled(""), Some(String::new()));
}

#[test]
fn plain_drops_marks_only() {
    assert_eq!(plain("**a** _b_ ~~c~~ `d*` [e](http://x)"), "a b c d* e");
    assert_eq!(plain("2 * 3 \\# [x](ftp://y)"), "2 * 3 # [x](ftp://y)");
}

/// Small deterministic generator for the differential test.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % limit as u64) as usize
    }
}

#[test]
fn random_lines_lose_no_characters_and_inject_nothing() {
    const PIECES: [&str; 34] = [
        "a",
        "b",
        " ",
        " ",
        "*",
        "*",
        "**",
        "_",
        "~~",
        "~",
        "`",
        "[",
        "]",
        "(",
        ")",
        "<",
        ">",
        "\\",
        "!",
        "#",
        "-",
        ".",
        "1",
        "&",
        ";",
        "|",
        "=",
        "http://x.y",
        "mailto:",
        "u",
        "</u>",
        "é",
        "\t",
        "\u{a0}",
    ];
    let mut random = Random(0x2026_1226);
    let mut plain_lines = 0;
    let rounds = 40_000;
    for _ in 0..rounds {
        let line: String = (0..random.below(14))
            .map(|_| PIECES[random.below(PIECES.len())])
            .collect();
        let Some(out) = styled(&line) else {
            plain_lines += 1;
            continue;
        };
        // `shown` panics on errors and on underline or colour.
        assert_eq!(shown(&out).0, plain(&line), "{line:?} became {out:?}");
        for (_, url) in parse_interpolated::<&[_]>(&out, &[])
            .0
            .iter()
            .flat_map(|p| &p.links)
        {
            assert!(is_allowed(url), "{line:?}: {url}");
        }
    }
    // The fallback is for rare corners only.
    assert!(plain_lines < rounds / 50, "{plain_lines} of {rounds}");
}

#[test]
fn hostile_lines_are_handled_quickly() {
    let started = Instant::now();
    for piece in [
        "*a_ ",
        "[",
        "**x",
        "`",
        "http://a ",
        "<",
        "![",
        "~~a",
        "](",
        "*",
        "*a* [**b**](http://c) ",
    ] {
        let line = piece.repeat(100_000 / piece.len());
        let _ = styled(&line);
        let _ = plain(&line);
    }
    assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
}
