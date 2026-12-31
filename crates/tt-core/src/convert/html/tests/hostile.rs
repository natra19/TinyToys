//! Markup that multiplies its own size. Every case must finish quickly, either within the
//! output cap or with a typed error.

use std::time::{Duration, Instant};

use super::super::*;
use crate::convert::{ConvertError, MAX_TEXT_BYTES};

/// Generous for a debug build on a busy machine; a quadratic path takes minutes or aborts.
const TIME_LIMIT: Duration = Duration::from_secs(30);

fn both(html: &str) -> [Result<String, ConvertError>; 2] {
    let start = Instant::now();
    let results = [html_to_markdown(html), html_to_text(html)];
    assert!(start.elapsed() < TIME_LIMIT, "{:?}", start.elapsed());
    for text in results.iter().flatten() {
        assert!(text.len() <= MAX_TEXT_BYTES, "{}", text.len());
    }
    results
}

fn assert_markdown_is_too_large(html: &str) {
    let [markdown, _] = both(html);
    // Not `assert_eq!`: a failure must not print megabytes.
    assert!(markdown == Err(ConvertError::TooLarge));
}

#[test]
fn a_long_link_over_many_lines() {
    // The reviewer's case: 440 KB that became 3.2 GB.
    let url = "a".repeat(220_000);
    let html = format!("<a href=\"http://x/{url}\">{}", "a<br>".repeat(44_000));
    let [markdown, _] = both(&html);
    assert!(markdown.is_ok_and(|text| text.len() < 200_000));

    let url = "a".repeat(4000);
    let html = format!("<a href=\"http://x/{url}\">{}", "a<br>".repeat(500_000));
    assert_markdown_is_too_large(&html);
}

#[test]
fn a_link_interrupted_many_times_on_one_line() {
    let url = "a".repeat(4000);
    let parts = "x<a href=http://y>y</a>".repeat(200_000);
    assert_markdown_is_too_large(&format!("<a href=\"http://x/{url}\">{parts}"));
}

#[test]
fn huge_urls_and_many_elements() {
    let url = "a".repeat(4_000_000);
    let html = format!("<a href=\"http://x/{url}\">{}", "<i></i>x".repeat(200_000));
    assert!(both(&html).iter().all(Result::is_ok));
}

#[test]
fn nested_lists_and_quotes_indent_every_line() {
    for open in ["<ol start=999999999><li>", "<blockquote>"] {
        let html = format!("{}{}", open.repeat(32), "a<br>".repeat(200_000));
        assert_markdown_is_too_large(&html);
    }
    let item = "<p style='mso-list:l0 level9 lfo1'>a</p>";
    let html = format!("{}{}", "<blockquote>".repeat(60), item.repeat(150_000));
    assert_markdown_is_too_large(&html);
}

#[test]
fn wide_tables_pad_every_row() {
    let wide = format!("<table><tr>{}", "<td>a</td>".repeat(64));
    let html = format!("{wide}{}", "<tr><td>a".repeat(150_000));
    assert_markdown_is_too_large(&html);

    let spans = "<tr><td colspan=999999>a<td rowspan=999999>b".repeat(100_000);
    assert_markdown_is_too_large(&format!("<table>{spans}"));
}

#[test]
fn many_runs_after_a_long_indent() {
    let html = format!(
        "<span style='white-space:pre'>{}</span>{}",
        " ".repeat(2_000_000),
        "<b>a</b>b".repeat(100_000)
    );
    let _ = both(&html);
}

#[test]
fn emphasis_and_input_size() {
    let _ = both(&"<b><i><s>a<br></s></i></b>".repeat(100_000));
    let big = "a".repeat(MAX_TEXT_BYTES + 1);
    assert!(html_to_markdown(&big) == Err(ConvertError::TooLarge));
    assert!(html_to_text(&big) == Err(ConvertError::TooLarge));
}
