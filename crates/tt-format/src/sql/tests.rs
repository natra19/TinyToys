use std::sync::atomic::AtomicBool;

use super::*;

mod fuzz;

fn formatted(text: &str) -> Result<String, Error> {
    format(text, Indent::Two, &AtomicBool::new(false))
}

fn words(text: &str) -> String {
    text.split_whitespace().collect()
}

fn refused(source: &str) {
    assert_eq!(formatted(source), Err(Error::WouldChange), "{source:?}");
}

/// The result, which must hold `kept` as written.
fn keeps(source: &str, kept: &[&str]) {
    let out = formatted(source).unwrap_or_else(|e| panic!("{source:?}: {e}"));
    assert_eq!(words(&out), words(source), "{source:?}");
    for part in kept {
        assert!(out.contains(part), "{source:?} -> {out:?}");
    }
}

/// AC-02.
#[test]
fn only_whitespace_changes_and_case_is_kept() {
    for source in [
        "Select a, b.c, count(*) from t where x>=1 and y<>'a  b' -- note\n and z=1e+5;",
        "insert into t (a,b) values (1,'it''s'),(N'x', -2.5);",
        "select @v, :name, $1, data ->> 'k', a::text, x||y from [my table] /* c\nd */ order by 1 desc;",
        "with q as (select 1) select * from q left join r on q.a=r.a group by a having count(a)!=2",
        "select `a b`, \"C d\" from t;\nupdate t set a = a - -1 where b in (1,2)",
        "select a-1, x.* from x where y in (select 1)",
        "use db\ngo\nselect 1\nGO\n",
    ] {
        keeps(source, &[]);
    }
}

#[test]
fn line_breaks_follow_the_input_but_not_inside_strings() {
    let out = formatted("select\r\n'a\nb', c from t\r\n").expect("formats");
    assert!(out.contains("'a\nb'"), "{out:?}");
    assert!(out.ends_with("\r\n"));
    assert_eq!(out.matches('\n').count(), out.matches("\r\n").count() + 1);
}

/// The rows of the review's table: each was changed and reported as success.
#[test]
fn a_change_of_spacing_that_matters_is_refused() {
    refused("copy t from stdin;\n1\tabc  def\n\\.\n");
    refused("select U & 'x', %s");
    refused("select %s, a");
    refused("select 1\nGO 5\nselect 2");
    refused("\\c mydb");
    // the column name would become a batch separator
    refused("select 1 as go\n");
    refused("select a // x\n, b");
    refused("select 'a'\n'b'");
    // these come through unchanged instead
    keeps("select U&'x'", &["U&'x'"]);
    keeps("select ${var}, {{tpl}}", &["${var}", "{{tpl}}"]);
}

#[test]
fn adversarial_spacing_is_refused_or_kept() {
    for source in [
        "select %(x)s from t",
        "select a %s",
        "select :x, :'v', :\"w\"",
        "select @ x",
        "select a?b",
        "select a ~ b, c!~d",
        "select 0 x1F",
        "select - -1, + +2",
        "select a<-b",
        "select x # y\n, z",
        "select a from #x the rest of a MySQL comment\n",
        "select 1 -- c\r, 2",
        "select 'a' 'b'",
        "select 'a'\n\n'b'",
        "select a.b . c, a . *",
        "go 2\n",
        "\\set x 1\nselect 1",
        "select 1 \\g",
        "select x$y, $(v), @(w)",
    ] {
        match formatted(source) {
            Ok(out) => assert_eq!(words(&out), words(source), "{source:?} -> {out:?}"),
            Err(error) => assert_eq!(error, Error::WouldChange, "{source:?}"),
        }
    }
    refused("COPY public.t (a, b) FROM stdin;\n\\.\n");
    // two readings of a backslash that both close every quote
    refused(r"select 'a\' , 'b\'' ");
}

#[test]
fn valid_sql_the_formatter_cannot_read_is_kept_as_written() {
    keeps("select $$a  b$$", &["$$a  b$$"]);
    keeps("do $$ begin null; end $$;", &["$$ begin null; end $$"]);
    keeps(
        "create function f() returns int as $f$ select   1 $f$ language sql;",
        &["$f$ select   1 $f$"],
    );
    keeps("select 0x1F, 0b01 from t", &["0x1F", "0b01"]);
    keeps(
        r"select a from t where b like 'x\\_%' escape '\'",
        &[r"'x\\_%'", r"'\'"],
    );
    keeps(r"insert into t values ('C:\path\')", &[r"'C:\path\'"]);
    keeps(r"select 'it\'s  a', 1", &[r"'it\'s  a'"]);
    keeps(
        "select * from [dbo].[t] where b=#temp.c",
        &["#temp.c", "[dbo].[t]"],
    );
    keeps("select * from #temp where a=1", &["#temp"]);
    keeps(
        "select _utf8'a', q'[it's]' from dual",
        &["_utf8'a'", "q'[it's]'"],
    );
    keeps(
        "select 1 /* a\n   b\n\tc */ from t",
        &["/* a\n   b\n\tc */"],
    );
    keeps("select ttzq0z, 'a' from ttzqq", &["ttzq0z"]);
}

#[test]
fn a_change_of_tokens_is_detected() {
    let tokens = |text: &'static str| {
        tokens::tokenize(text, true)
            .tokens
            .iter()
            .map(|t| t.text(text))
            .collect::<Vec<_>>()
    };
    assert_ne!(tokens("a>=b"), tokens("a> =b"));
    assert_ne!(tokens("N'x'"), tokens("N 'x'"));
    assert_ne!(tokens("1e+5"), tokens("1e + 5"));
    assert_ne!(tokens("'a b'"), tokens("'a  b'"));
    assert_ne!(tokens("U&'x'"), tokens("U & 'x'"));
}

/// AC-09.
#[test]
fn hostile_input_gives_an_error_or_a_result() {
    let deep = format!("select {}1", "(".repeat(10_000));
    assert_eq!(formatted(&deep), Err(Error::TooDeep(100)));
    let wide = format!("select {}{}1", "(".repeat(100), "1, ".repeat(500_000));
    assert_eq!(formatted(&wide), Err(Error::OutputTooLarge));
    for text in [
        "'",
        "\"",
        "`",
        "[",
        "/*",
        "--",
        "$$",
        "$a$",
        "{",
        "select 'x",
        ")))",
    ] {
        let _ = formatted(text);
    }
}

/// CASE indents like a parenthesis and used to exhaust memory.
#[test]
fn case_nesting_counts_for_the_depth_limit() {
    let nested = |unit: &str, n: usize| format!("select {}1", unit.repeat(n));
    for unit in [
        "case ",
        "case when a then ",
        "CASE x.end when 1 then ",
        "case when '(' then @end ",
        "1case ",
        "( --)\n",
        "case =--\n",
    ] {
        assert_eq!(
            formatted(&nested(unit, 5_000)),
            Err(Error::TooDeep(100)),
            "{unit:?}"
        );
    }
    let fine = format!(
        "select {}1{} from lowercase_case",
        "case when a then ".repeat(99),
        " end".repeat(99)
    );
    assert!(formatted(&fine).is_ok());
    let flat = "select case when a then 1 end case, ".repeat(300);
    assert_ne!(formatted(&flat), Err(Error::TooDeep(100)));
}

/// A long stretch without spaces takes quadratic time in the formatter.
#[test]
fn a_dense_list_is_refused_before_the_formatter_runs() {
    let dense = format!("select {}1", "a,".repeat(32 * 1024));
    assert_eq!(formatted(&dense), Err(Error::SqlTooLarge));
    let nested = format!("{}{}", "a(".repeat(90), "x,".repeat(32 * 1024));
    assert_eq!(formatted(&nested), Err(Error::SqlTooLarge));
    let spaced = format!("select {}1", "a, ".repeat(64 * 1024));
    assert!(formatted(&spaced).is_ok());
    // ordinary SQL has a limit too
    let long = "select a, b from t where c = 1;\n".repeat(200_000);
    assert_eq!(formatted(&long), Err(Error::SqlTooLarge));
}
