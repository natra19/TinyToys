use super::*;

fn dynamic() -> Dynamic {
    // 2026-12-29T10:00:00Z
    Dynamic::new(1_798_538_400_000, [0xAB; 20])
}

fn variables(entries: &[(&str, &str)]) -> Variables {
    let mut variables = Variables::default();
    for (name, value) in entries {
        variables.insert(Origin::Globals, name, Value::Template((*value).to_owned()));
    }
    variables
}

fn resolve(variables: &Variables, template: &str) -> Result<String, VarError> {
    let dynamic = dynamic();
    let mut resolver = Resolver::new(variables, &dynamic);
    resolver
        .resolve(template)
        .map(|text| text.expose().to_owned())
}

fn ok(entries: &[(&str, &str)], template: &str) -> String {
    resolve(&variables(entries), template).expect("resolves")
}

#[test]
fn syntax_spaces_names_and_plain_braces() {
    let set = [("a.b_c-1", "x"), ("tên", "y")];
    assert_eq!(ok(&set, "{{ a.b_c-1 }}/{{tên}}"), "x/y");
    for plain in ["{{#if x}}", "{{}}", "{{a b}}", "{{a", "}}{{", "{ {a}}"] {
        assert_eq!(ok(&set, plain), plain);
    }
    assert_eq!(ok(&[("x", "1")], "{{{x}}}"), "{1}");
    let long = "n".repeat(101);
    assert_eq!(
        references(&format!("{{{{{long}}}}}")),
        Vec::<Reference>::new()
    );
}

#[test]
fn escapes() {
    let set = [("x", "v")];
    assert_eq!(ok(&set, r"\{{x}}"), "{{x}}");
    assert_eq!(ok(&set, r"\\{{x}}"), r"\v");
    assert_eq!(ok(&set, r"\\\{{x}}"), r"\\v");
    assert_eq!(ok(&set, r"a\b\n {{x}} \"), r"a\b\n v \");
    assert_eq!(ok(&set, r"\{{#if}}"), "{{#if}}");
}

#[test]
fn the_first_scope_wins_whatever_the_order_of_adding() {
    let mut set = Variables::default();
    let add = |set: &mut Variables, origin: Origin, value: &str| {
        set.insert(origin, "a", Value::Literal(value.to_owned()));
    };
    add(&mut set, Origin::Globals, "globals");
    add(&mut set, Origin::Collection("c".into()), "collection");
    add(&mut set, Origin::Folder("near".into()), "near");
    add(&mut set, Origin::Folder("far".into()), "far");
    assert_eq!(resolve(&set, "{{a}}").as_deref(), Ok("near"));
    add(&mut set, Origin::Environment("local".into()), "environment");
    assert_eq!(resolve(&set, "{{a}}").as_deref(), Ok("environment"));
    add(&mut set, Origin::Captured, "captured");
    assert_eq!(resolve(&set, "{{a}}").as_deref(), Ok("captured"));
    assert_eq!(set.places("a").len(), 6);
}

#[test]
fn values_name_other_variables_but_secrets_and_captured_ones_do_not() {
    let mut set = variables(&[("url", "{{host}}/v1"), ("host", "h")]);
    set.insert(Origin::Captured, "got", Value::Literal("{{key}}".into()));
    set.insert(Origin::Globals, "key", Value::Secret("s{{host}}".into()));
    assert_eq!(resolve(&set, "{{url}}").as_deref(), Ok("h/v1"));
    assert_eq!(resolve(&set, "{{got}}").as_deref(), Ok("{{key}}"));
    assert_eq!(resolve(&set, "{{key}}").as_deref(), Ok("s{{host}}"));
}

#[test]
fn loops_are_named() {
    let set = variables(&[("a", "{{b}}"), ("b", "x{{a}}")]);
    let error = resolve(&set, "{{a}}").expect_err("loop");
    assert_eq!(error.to_string(), "{{a}} refers to itself (a → b → a).");
}

#[test]
fn ten_levels_resolve_and_eleven_do_not_also_when_cached() {
    let mut set = Variables::default();
    for level in 0..11 {
        let value = format!("{{{{v{}}}}}", level + 1);
        set.insert(
            Origin::Globals,
            &format!("v{level}"),
            Value::Template(value),
        );
    }
    set.insert(Origin::Globals, "v10", Value::Literal("end".into()));
    // v1..v10 are ten variables; v0 is the eleventh.
    let mut fresh = set.clone();
    fresh.insert(Origin::Captured, "v10", Value::Literal("end".into()));
    assert_eq!(resolve(&fresh, "{{v1}}").as_deref(), Ok("end"));
    let error = VarError::TooDeep("v0".into());
    assert_eq!(resolve(&fresh, "{{v0}}"), Err(error.clone()));
    assert_eq!(resolve(&fresh, "{{v1}}{{v0}}"), Err(error.clone()));
    assert_eq!(error.to_string(), "{{v0}} nests more than 10 variables.");
}

#[test]
fn exponential_expansion_stops_early() {
    let mut entries: Vec<(String, String)> = (0..9)
        .map(|level| {
            let value = format!("{{{{v{}}}}}", level + 1).repeat(1000);
            (format!("v{level}"), value)
        })
        .collect();
    entries.push(("v9".into(), "0123456789".into()));
    let set = |entries: &[(String, String)]| {
        let mut set = Variables::default();
        for (name, value) in entries {
            set.insert(Origin::Globals, name, Value::Template(value.clone()));
        }
        set
    };
    assert!(matches!(
        resolve(&set(&entries), "{{v0}}"),
        Err(VarError::TooLarge(name)) if name == "v0"
    ));
    // Empty at the end: nothing grows, and each variable is still expanded only once.
    entries.pop();
    entries.push(("v9".into(), String::new()));
    assert_eq!(resolve(&set(&entries), "{{v0}}").as_deref(), Ok(""));
}

#[test]
fn one_large_value_used_in_many_texts_is_bounded() {
    let mut set = Variables::default();
    let large = "x".repeat(15 * 1024 * 1024);
    set.insert(Origin::Globals, "big", Value::Literal(large));
    let dynamic = dynamic();
    let mut resolver = Resolver::new(&set, &dynamic);
    let results: Vec<bool> = (0..6)
        .map(|_| resolver.resolve("{{big}}").is_ok())
        .collect();
    assert_eq!(results, [true, true, true, false, false, false]);
}

#[test]
fn dynamic_values_are_one_per_send() {
    let empty = Variables::default();
    assert_eq!(
        resolve(&empty, "{{$uuid}} {{$guid}}").as_deref(),
        Ok("abababab-abab-4bab-abab-abababababab abababab-abab-4bab-abab-abababababab")
    );
    assert_eq!(
        resolve(&empty, "{{$timestamp}} {{$isoTimestamp}}").as_deref(),
        Ok("1798538400 2026-12-29T10:00:00.000Z")
    );
    let number: u32 = resolve(&empty, "{{$randomInt}}")
        .expect("resolves")
        .parse()
        .expect("a number");
    assert!(number <= 1000);
}

#[test]
fn missing_names_stay_as_written_and_are_listed_once() {
    let set = variables(&[("a", "<{{ inner }}>")]);
    let dynamic = dynamic();
    let mut resolver = Resolver::new(&set, &dynamic);
    let text = resolver
        .resolve("{{a}} {{ b }} {{b}} {{$nope}}")
        .expect("resolves");
    assert_eq!(text.expose(), "<{{ inner }}> {{ b }} {{b}} {{$nope}}");
    assert_eq!(resolver.missing(), ["inner", "b", "$nope"]);
}

#[test]
fn secrets_are_marked_through_nesting_and_listed() {
    let mut set = variables(&[("header", "Token {{key}}!")]);
    set.insert(Origin::Globals, "key", Value::Secret("hunter2".into()));
    let dynamic = dynamic();
    let mut resolver = Resolver::new(&set, &dynamic);
    let text = resolver.resolve("{{header}} {{header}}").expect("resolves");
    assert_eq!(text.masked(), "Token ••••••••! Token ••••••••!");
    assert_eq!(resolver.used_secrets(), [SecretUse::Variable("key".into())]);
    assert!(!format!("{text:?}{set:?}{:?}", resolver.secrets()).contains("hunter2"));
}

#[test]
fn a_secret_without_a_value_here_shadows_lower_scopes() {
    let mut set = variables(&[("key", "from globals")]);
    let file = [crate::model::Variable {
        name: "key".into(),
        value: crate::model::VariableValue::Secret,
    }];
    set.add(&Origin::Environment("e".into()), &file, |_| None);
    let dynamic = dynamic();
    let mut resolver = Resolver::new(&set, &dynamic);
    assert_eq!(resolver.resolve("{{key}}").expect("ok").expose(), "{{key}}");
    assert_eq!(resolver.missing(), ["key"]);
}

#[test]
fn a_copy_without_secrets_keeps_the_names() {
    let mut set = variables(&[("a", "{{key}}/{{plain}}"), ("plain", "p")]);
    set.insert(Origin::Globals, "key", Value::Secret("hunter2".into()));
    let hidden = set.without_secrets();
    let dynamic = dynamic();
    let mut resolver = Resolver::new(&hidden, &dynamic);
    assert_eq!(resolver.resolve("{{a}}").expect("ok").expose(), "{{key}}/p");
    assert!(resolver.missing().is_empty());
}

#[test]
fn only_references_means_no_literal_text() {
    assert!(only_references(" {{a}} {{b}} "));
    for literal in ["", "x{{a}}", r"\{{a}}", "{{a}}-", "{{#}}"] {
        assert!(!only_references(literal), "{literal}");
    }
}

#[test]
fn many_open_braces_are_scanned_quickly() {
    let hostile = "{{".repeat(100_000);
    assert_eq!(ok(&[], &hostile), hostile);
}
