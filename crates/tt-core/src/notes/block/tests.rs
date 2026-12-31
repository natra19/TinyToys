use std::time::Instant;

use super::*;

fn blocks(body: &str) -> Vec<(Block, &str)> {
    lines(body)
        .into_iter()
        .map(|l| (l.block, &body[l.content]))
        .collect()
}

#[test]
fn every_kind_of_line() {
    let body = "# T\n###### six\n####### seven\n\nplain  \n- a\n  * b\n    + c\n3. d\n- [ ] e\n- [x] f\n* [X]\n-no\n1.no\n- [y] g";
    let numbered = Block::Numbered {
        depth: 0,
        label: "3.".to_owned(),
    };
    assert_eq!(
        blocks(body),
        [
            (Block::Heading, "T"),
            (Block::Heading, "six"),
            (Block::Paragraph, "####### seven"),
            (Block::Blank, ""),
            (Block::Paragraph, "plain  "),
            (Block::Bullet { depth: 0 }, "a"),
            (Block::Bullet { depth: 1 }, "b"),
            (Block::Bullet { depth: 2 }, "c"),
            (numbered, "d"),
            (
                Block::Check {
                    depth: 0,
                    done: false
                },
                "e"
            ),
            (
                Block::Check {
                    depth: 0,
                    done: true
                },
                "f"
            ),
            (
                Block::Check {
                    depth: 0,
                    done: true
                },
                ""
            ),
            (Block::Paragraph, "-no"),
            (Block::Paragraph, "1.no"),
            (Block::Bullet { depth: 0 }, "[y] g"),
        ]
    );
}

#[test]
fn ranges_exclude_line_endings() {
    let body = "a\r\nb\nc\r\n";
    let ranges: Vec<_> = lines(body).into_iter().map(|l| l.range).collect();
    assert_eq!(ranges, [0..1, 3..4, 5..6, 8..8]);
    assert_eq!(lines("").len(), 1);
    assert_eq!(lines("x\r")[0].range, 0..2);
}

#[test]
fn summary_strips_marks_and_counts_items() {
    let found = summary("\n- [ ] \n# **Ghi** chú\n\n- [x] [link](http://a)\n- [ ] x");
    assert_eq!(found.title, "Ghi chú");
    assert_eq!(found.second, "link");
    assert_eq!(found.progress, Some((1, 3)));
    assert_eq!(summary(""), Summary::default());
    assert!(!format!("{found:?}").contains("Ghi"));
}

#[test]
fn large_notes_stay_fast() {
    let many = "- [ ] **item** number\r\n".repeat(2_000);
    let huge_line = "é*".repeat(1 << 18);
    let big = "word ".repeat(1 << 18);
    let started = Instant::now();
    assert_eq!(lines(&many).len(), 2_001);
    for body in [&many, &huge_line, &big] {
        let _ = summary(body);
        let _ = lines(body);
    }
    assert!(started.elapsed().as_secs() < 2, "{:?}", started.elapsed());
}
