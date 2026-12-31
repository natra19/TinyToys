//! Golden files: every `<name>.<ext>` input has its expected output next to it.

use std::fs;
use std::path::PathBuf;

use tt_core::convert::{Format, Input, Output, convert};

/// Line endings are normalised so that a checkout with CRLF files gives the same result.
fn read(path: &PathBuf) -> String {
    fs::read_to_string(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n")
}

fn check(folder: &str, expected_extension: &str, run: impl Fn(&str) -> Output, cases: usize) {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(folder);
    let mut seen = 0;
    for entry in fs::read_dir(&folder).expect("golden folder") {
        let path = entry.expect("entry").path();
        let name = path.to_string_lossy();
        if name.ends_with(expected_extension) {
            continue;
        }
        let expected_path = path.with_file_name(format!(
            "{}{expected_extension}",
            path.file_name().expect("name").to_string_lossy()
        ));
        let Output::Text(actual) = run(&read(&path)) else {
            panic!("{name}: not text");
        };
        let expected = read(&expected_path);
        assert_eq!(
            actual.replace("\r\n", "\n"),
            expected.strip_suffix('\n').unwrap_or(&expected),
            "{name}"
        );
        seen += 1;
    }
    assert_eq!(seen, cases, "{}", folder.display());
}

#[test]
fn markdown_matches_golden_files() {
    let run = |html: &str| {
        let input = Input {
            html: Some(html.as_bytes()),
            ..Input::default()
        };
        convert(Format::Markdown, &input).expect("converts")
    };
    check("markdown", ".md", run, 4);
}

#[test]
fn json_matches_golden_files() {
    let run = |text: &str| {
        let input = Input {
            text: Some(text),
            ..Input::default()
        };
        convert(Format::Json, &input).expect("converts")
    };
    check("json", ".out", run, 7);
}
