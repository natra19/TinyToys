use std::sync::atomic::AtomicBool;

use super::*;

fn formatted(text: &str) -> Result<String, Error> {
    format(text, Indent::Two, &AtomicBool::new(false))
}

/// AC-02.
#[test]
fn layout_changes_and_values_and_comments_stay() {
    let source = "a=1  # c\r\n[t]\r\nm = \"\"\"\r\n  keep  \r\nthis\"\"\"\r\nl = '''x  y'''\r\nd = 1979-05-27 07:32:00Z\r\nf = 1.50e+3\r\nh=0xDEAD_beef\r\narr = [ # first\r\n 1,\r\n  # before two\r\n 2 ]\r\n";
    let out = formatted(source).expect("formats");
    assert!(out.contains("a = 1 # c\r\n"), "{out:?}");
    assert!(out.contains("h = 0xDEAD_beef"));
    for kept in [
        "f = 1.50e+3",
        "'''x  y'''",
        "  keep  \r\n",
        "# first",
        "# before two",
    ] {
        assert!(out.contains(kept), "{kept:?} missing in {out:?}");
    }
    assert_eq!(out.matches('\n').count(), out.matches("\r\n").count());
    assert_eq!(formatted(&out).expect("again"), out);
}

#[test]
fn errors_count_characters() {
    match formatted("k = \"中😀\" x\n") {
        Err(Error::Syntax(e)) => assert_eq!((e.at.line, e.at.column), (1, 10), "{e}"),
        other => panic!("{other:?}"),
    }
    assert!(matches!(formatted("a=1\na=2\n"), Err(Error::Syntax(e)) if e.at.line == 2));
}

/// AC-09.
#[test]
fn hostile_documents_give_an_error() {
    for text in [
        format!("{}a = 1", "a.".repeat(100_000)),
        format!("[{}a]", "a.".repeat(100_000)),
    ] {
        assert_eq!(formatted(&text), Err(Error::TooDeep(100)));
    }
    for text in [
        format!("a = {}", "[".repeat(10_000)),
        format!("a = {}", "{b=".repeat(10_000)),
    ] {
        assert_eq!(formatted(&text), Err(Error::TooDeep(80)));
    }
    // the parser's own limit: everything up to it works
    let nested = |n: usize| format!("a = {}{}\n", "[".repeat(n), "]".repeat(n));
    assert!(formatted(&nested(80)).is_ok());
    assert_eq!(formatted(&nested(81)), Err(Error::TooDeep(80)));
    for text in ["a = \"", "a = '''", "[t", "a = [1,", "= 1"] {
        assert!(matches!(formatted(text), Err(Error::Syntax(_))), "{text:?}");
    }
}

#[test]
fn a_large_commented_file_is_not_quadratic() {
    // With comment alignment `taplo` needed 47 s for 1 MB.
    let many: String = (0..40_000)
        .map(|i| format!("k{i}=[1,2]   # note\n"))
        .collect();
    let start = std::time::Instant::now();
    assert!(formatted(&many).is_ok());
    assert!(start.elapsed().as_secs() < 30);
}
