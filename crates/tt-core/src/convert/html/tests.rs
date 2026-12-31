mod hostile;

use super::*;

fn md(html: &str) -> String {
    html_to_markdown(html).expect("converts")
}

fn html_to_text(html: &str) -> String {
    super::html_to_text(html).expect("converts")
}

#[test]
fn headings_emphasis_links_and_code() {
    assert_eq!(
        md("<h2><b>Title</b></h2><p>a <strong>bold </strong>and <em>it</em> <code>x*y</code></p>"),
        "## Title\n\na **bold** and *it* `x*y`"
    );
    assert_eq!(
        md("<a href='https://e.com/a_(b)'>the <b>site</b></a>"),
        "[the **site**](https://e.com/a_%28b%29)"
    );
    assert_eq!(
        md("<a href=\"https://e.com\">https://e.com</a>"),
        "<https://e.com>"
    );
    assert_eq!(
        md("<a href='mailto:a@b.c'>mail</a>"),
        "[mail](mailto:a@b.c)"
    );
    assert_eq!(md("<code>a`b</code>"), "``a`b``");
}

#[test]
fn only_web_and_mail_links_stay_links() {
    for href in [
        "javascript:alert(1)",
        "file:///c:/x",
        "data:text/html,x",
        "/rel",
        "#a",
    ] {
        assert_eq!(md(&format!("<a href='{href}'>t</a>")), "t", "{href}");
    }
    assert_eq!(md("<img src='data:image/png;base64,AA' alt='pic'>"), "pic");
    assert_eq!(
        md("<img src='https://e.com/i.png' alt='pic'>"),
        "![pic](https://e.com/i.png)"
    );
}

#[test]
fn adjacent_runs_share_markers() {
    assert_eq!(md("<b>Hel</b><b>lo</b>"), "**Hello**");
    assert_eq!(md("<b>a <i>b</i></b><i> c</i>"), "**a *b*** *c*");
    assert_eq!(md("x<b> </b>y"), "x y");
}

#[test]
fn lists_nest_and_number() {
    assert_eq!(
        md("<ol start=3><li>a<ul><li>b<li><p>c</p></ul></li><li>d</li></ol>"),
        "3. a\n   - b\n   - c\n4. d"
    );
    assert_eq!(md("<ul><li>a</li><ul><li>b</li></ul></ul>"), "- a\n  - b");
    assert_eq!(
        md("<ul><li><input type=checkbox checked> done</li><li><input type=checkbox>no</li></ul>"),
        "- [x] done\n- [ ] no"
    );
}

#[test]
fn code_blocks_quotes_breaks_and_rules() {
    assert_eq!(
        md("<pre><code class=\"language-rust\">fn a() {\n    *x;\n}\n</code></pre>"),
        "```rust\nfn a() {\n    *x;\n}\n```"
    );
    assert_eq!(md("<pre>```</pre>"), "````\n```\n````");
    assert_eq!(
        md("<blockquote><p>a</p><p>b</p></blockquote><hr>"),
        "> a\n>\n> b\n\n---"
    );
    assert_eq!(md("a<br>b<br><br>c<br>"), "a\\\nb\n\nc");
    assert_eq!(html_to_text("a<br>b<div>c</div><p>d</p>"), "a\nb\nc\n\nd");
}

#[test]
fn tables_with_data_become_tables() {
    let html = "<table><tr><th>a|b</th><th>n</th></tr><tr><td colspan=2><p>x</p><p>y</p></td></tr></table>";
    assert_eq!(md(html), "| a\\|b | n |\n| --- | --- |\n| x y |  |");
    assert_eq!(html_to_text(html), "a|b\tn\nx y\t");
    assert_eq!(
        md("<table><tr><td><p>one column</p></td></tr></table>"),
        "one column"
    );
    // A fragment that starts inside a table.
    assert_eq!(
        md("<tr><td>1</td><td>2</td></tr>"),
        "| 1 | 2 |\n| --- | --- |"
    );
}

#[test]
fn scripts_styles_comments_and_hidden_content_are_dropped() {
    let html = "<html><head><title>T</title><style>p{a:b}</style></head><body>\
        <script>if (a < b) document.write('<p>no</p>')</script><!-- note -->\
        <span style='display:none'>hidden</span><svg><svg></svg><text>v</text></svg>ok</body></html>";
    assert_eq!(md(html), "ok");
    assert_eq!(html_to_text(html), "ok");
}

#[test]
fn literal_markdown_is_escaped_only_where_needed() {
    for (input, expected) in [
        ("snake_case and a * b", "snake_case and a * b"),
        ("*not* _this_", "\\*not\\* \\_this\\_"),
        ("# no", "\\# no"),
        ("#tag", "#tag"),
        ("- no", "\\- no"),
        ("-5", "-5"),
        ("1. no", "1\\. no"),
        ("1.5", "1.5"),
        ("&gt; no", "\\> no"),
        ("a &amp; b &amp;amp; c", "a & b \\&amp; c"),
        ("&lt;div&gt; 1 &lt; 2", "\\<div> 1 < 2"),
        ("[1] and [a](b)", "\\[1\\] and \\[a\\](b)"),
        ("[1] only", "[1] only"),
        ("C:\\path\\file", "C:\\path\\file"),
        ("* item", "\\* item"),
        ("`x`", "\\`x\\`"),
    ] {
        assert_eq!(md(input), expected, "{input}");
    }
}

#[test]
fn unicode_is_left_alone() {
    let html = "<p>Tie\u{302}\u{301}ng Việt 中文\n日本語 😀</p>";
    assert_eq!(md(html), "Tie\u{302}\u{301}ng Việt 中文 日本語 😀");
}

#[test]
fn malformed_html_does_not_panic() {
    for html in [
        "</p></table></div>x",
        "<p><b>x</p></b>",
        "<td></tr></table><li></ul>x",
        "<a href='x",
        "<",
        "<!--",
        "<script>x",
        "&#x110000;&bogus;",
        "<table><table><tr></table>",
        "\0<\0>",
    ] {
        md(html);
        html_to_text(html);
    }
}

#[test]
fn deep_nesting_does_not_overflow() {
    for tag in ["div", "b", "ul><li", "table><tr><td", "blockquote", "span"] {
        let html = format!("{}deep", format!("<{tag}>").repeat(100_000));
        assert!(md(&html).contains("deep"), "{tag}");
        assert!(html_to_text(&html).contains("deep"), "{tag}");
    }
}

#[test]
fn large_input_converts() {
    let html = "<div><p>Some <b>bold</b> text_with * marks</p></div>".repeat(40_000);
    assert!(md(&html).len() > 1_000_000);
}
