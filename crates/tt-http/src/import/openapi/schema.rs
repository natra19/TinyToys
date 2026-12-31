//! An example value from a schema, bounded in depth and in work.

use serde_json::{Map, Value, json};

use super::super::read::size_within;
use super::super::report::Report;
use super::operation::Context;

const MAX_DEPTH: usize = 8;
/// Schemas visited for one example, and for the whole file.
const NODES_PER_EXAMPLE: usize = 2_000;
pub(super) const NODES_PER_FILE: usize = 200_000;
const MAX_EXAMPLE: usize = 16 * 1024;

impl<'a> Context<'a> {
    pub(super) fn example(&mut self, schema: &'a Value, at: &str, report: &mut Report) -> Value {
        let mut left = NODES_PER_EXAMPLE.min(self.nodes);
        let start = left;
        let value = self.build(schema, 0, &mut left, at, report);
        self.nodes -= start - left;
        value
    }

    fn build(
        &mut self,
        schema: &'a Value,
        depth: usize,
        left: &mut usize,
        at: &str,
        report: &mut Report,
    ) -> Value {
        // A schema past a limit costs too, or its siblings would be free.
        let spent = *left == 0;
        *left = left.saturating_sub(1);
        if depth > MAX_DEPTH || spent {
            return Value::Null;
        }
        let schema = self.deref(schema, at, report);
        let given = schema
            .get("example")
            .or_else(|| schema.get("default"))
            .or_else(|| schema.get("const"))
            .or_else(|| schema.get("examples").and_then(|e| e.get(0)))
            .or_else(|| schema.get("enum").and_then(|e| e.get(0)));
        if let Some(value) = given {
            // Copied only while small, and each copy costs its size: a reference can repeat
            // it many times. A larger one ends the example.
            let Some(size) = size_within(value, MAX_EXAMPLE) else {
                *left = 0;
                return Value::Null;
            };
            *left = left.saturating_sub(size / 64);
            return value.clone();
        }
        for choice in ["oneOf", "anyOf"] {
            if let Some(first) = schema.get(choice).and_then(|c| c.get(0)) {
                return self.build(first, depth + 1, left, at, report);
            }
        }
        if let Some(parts) = schema.get("allOf").and_then(Value::as_array) {
            let mut all = Map::new();
            for part in parts {
                if *left == 0 {
                    break;
                }
                if let Value::Object(object) = self.build(part, depth + 1, left, at, report) {
                    all.extend(object);
                }
            }
            return Value::Object(all);
        }
        let kind = match schema.get("type") {
            Some(Value::String(kind)) => kind.as_str(),
            Some(Value::Array(kinds)) => kinds
                .iter()
                .take(8)
                .filter_map(Value::as_str)
                .find(|k| *k != "null")
                .unwrap_or("null"),
            _ if schema.get("properties").is_some() => "object",
            _ => "",
        };
        match kind {
            "object" => {
                let mut object = Map::new();
                let properties = schema.get("properties").and_then(Value::as_object);
                for (name, property) in properties.into_iter().flatten() {
                    if *left == 0 {
                        break;
                    }
                    *left = left.saturating_sub(name.len() / 64);
                    if name.len() > 200 {
                        continue;
                    }
                    let value = self.build(property, depth + 1, left, at, report);
                    object.insert(name.clone(), value);
                }
                Value::Object(object)
            }
            "array" => match schema.get("items") {
                Some(items) => json!([self.build(items, depth + 1, left, at, report)]),
                None => json!([]),
            },
            "string" => json!("string"),
            "integer" | "number" => json!(0),
            "boolean" => json!(false),
            _ => Value::Null,
        }
    }
}
