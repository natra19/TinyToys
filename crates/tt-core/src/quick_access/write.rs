//! Writing the board back. Unknown keys and rejected items go out as they came in.

use toml::{Table, Value};

use super::{Board, Group, Item, Target};

#[cfg(test)]
mod tests;

/// The text of `quick-access.toml`. Never call it for a read-only layout.
pub fn to_toml(board: &Board) -> Result<String, toml::ser::Error> {
    let mut document = board.extra.clone();
    document.insert("version".into(), Value::Integer(1));
    let mut groups: Vec<Value> = board.groups.iter().map(group_value).collect();
    groups.extend(board.rejected.iter().cloned());
    if !groups.is_empty() {
        document.insert("group".into(), Value::Array(groups));
    }
    toml::to_string(&document)
}

fn group_value(group: &Group) -> Value {
    let mut table = group.extra.clone();
    put(&mut table, "name", &group.name);
    put(&mut table, "color", group.color.id());
    put(&mut table, "icon", group.icon.id());
    put(&mut table, "size", group.size.id());
    put(&mut table, "view", group.view.id());
    if let Some(loose) = group.loose {
        table.insert("loose".into(), Value::Boolean(loose));
    }
    if let Some(at) = group.at
        && let Ok(pos) = i64::try_from(at)
    {
        table.insert("at".into(), Value::Integer(pos));
    }
    let mut items: Vec<Value> = group.items.iter().map(item_value).collect();
    items.extend(group.rejected.iter().cloned());
    if !items.is_empty() {
        table.insert("item".into(), Value::Array(items));
    }
    Value::Table(table)
}

fn item_value(item: &Item) -> Value {
    let mut table = item.extra.clone();
    let (kind, key, value) = match &item.target {
        Target::Action(action) => ("action", "id", action.id()),
        Target::App(app_id) => ("app", "app_id", app_id.as_str()),
        Target::File(path) => ("file", "path", path.as_str()),
        Target::Folder(path) => ("folder", "path", path.as_str()),
    };
    put(&mut table, "type", kind);
    put(&mut table, key, value);
    if let Some(name) = &item.name {
        put(&mut table, "name", name);
    }
    Value::Table(table)
}

fn put(table: &mut Table, key: &str, value: &str) {
    table.insert(key.into(), Value::String(value.into()));
}
