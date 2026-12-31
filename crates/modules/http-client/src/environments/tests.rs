use tt_http::model::{Environment, FORMAT, Variable, VariableValue};
use tt_http::store::local::Secrets;
use tt_http::store::trust::CollectionKey;
use tt_http::store::{RelPath, Stamp};
use tt_http::vars::{Origin, Value};

use super::editor::{Editor, Which};
use super::{card, marks, name_at};
use crate::request::prepare::Scope;

fn scope() -> Scope {
    let mut scope = Scope::default();
    scope.variables.insert(
        Origin::Globals,
        "host",
        Value::Template("example.test".to_owned()),
    );
    scope.variables.insert(
        Origin::Environment("local".to_owned()),
        "key",
        Value::Secret("hunter2".to_owned()),
    );
    scope
}

#[test]
fn marks_say_where_a_variable_is_and_whether_it_has_a_value() {
    let text = "http://{{host}}/{{gone}}?at={{$timestamp}}";
    let found = marks(text, &scope());
    let missing: Vec<bool> = found.iter().map(|m| m.missing).collect();
    assert_eq!(missing, [false, true, false]);
    assert_eq!(found[0].prefix, "http://");
    assert_eq!(found[0].text, "{{host}}");
    assert_eq!(name_at(text, Some(10)), Some("host"));
    assert_eq!(name_at(text, Some(3)), None);
    assert_eq!(name_at(text, None), Some("host"));
}

#[test]
fn the_card_hides_a_secret() {
    let card = card(&scope(), "key");
    assert!(card.secret);
    assert!(card.lines.iter().all(|line| !line.contains("hunter2")));
    assert_eq!(card.value.as_deref(), Some("hunter2"));
}

#[test]
fn a_secret_value_is_never_part_of_the_file() {
    let rel = RelPath::parse("environments/local.toml").expect("a path");
    let model = Environment {
        format: FORMAT,
        name: "local".to_owned(),
        variables: vec![Variable {
            name: "key".to_owned(),
            value: VariableValue::Secret,
        }],
    };
    let folder = tempfile::tempdir().expect("folder");
    let key =
        CollectionKey::new("0b7e6a4e-1111-4222-8333-444455556666", folder.path()).expect("a key");
    let mut secrets = Secrets::default();
    let mut editor = Editor::of_file(
        folder.path().into(),
        rel,
        &model,
        Stamp::of(b""),
        Some(&key),
        &secrets,
    );
    editor.edit(0, None, Some("hunter2"));
    assert!(matches!(
        editor.model().variables[0].value,
        VariableValue::Secret
    ));
    editor.keep(&mut secrets, &key);
    assert!(secrets.names(&key).len() == 1);
    // no longer secret: the value is dropped, not written out
    editor.toggle_secret(0);
    assert!(matches!(
        &editor.model().variables[0].value,
        VariableValue::Plain(value) if value.is_empty()
    ));
    assert!(editor.which != Which::Globals);
}
