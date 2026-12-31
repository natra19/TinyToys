//! Reading `quick-access.toml`, key by key, and telling the caller what to do with the file.

use toml::{Table, Value};

use super::folders::is_absolute;
use super::{Board, Color, Group, Icon, Item, Size, Target, ToolAction, View, text};

#[cfg(test)]
mod tests;

const VERSION: i64 = 1;

/// What the caller found on disk.
#[derive(Clone, Copy, Debug)]
pub enum FileState<'a> {
    Missing,
    /// An IO error other than "not found".
    Unreadable,
    Content(&'a [u8]),
}

/// Why the file must never be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnly {
    Unreadable,
    Newer,
}

impl ReadOnly {
    pub fn message(self) -> &'static str {
        match self {
            Self::Unreadable => text::UNREADABLE_LAYOUT,
            Self::Newer => text::NEWER_LAYOUT,
        }
    }
}

/// What to do with the file now, before any write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAction {
    Keep,
    /// Something was rejected: copy to `quick-access.toml.bad-<seconds>`.
    CopyToBad,
    /// Not TOML: rename to `quick-access.toml.bad-<seconds>`.
    RenameToBad,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Loaded {
    /// `None`: there is nothing to show yet.
    pub board: Option<Board>,
    /// No layout yet, or only the untouched default of an earlier version: import Start's pins.
    pub first_run: bool,
    pub read_only: Option<ReadOnly>,
    pub action: FileAction,
    /// A notice to raise; the message of a read-only layout is in `read_only`.
    pub notice: Option<&'static str>,
}

impl Loaded {
    fn without_board(first_run: bool) -> Self {
        Self {
            board: None,
            first_run,
            read_only: None,
            action: FileAction::Keep,
            notice: None,
        }
    }
}

pub fn load(state: FileState<'_>) -> Loaded {
    let bytes = match state {
        FileState::Missing => return Loaded::without_board(true),
        FileState::Unreadable => {
            return Loaded {
                read_only: Some(ReadOnly::Unreadable),
                ..Loaded::without_board(false)
            };
        }
        FileState::Content(bytes) => bytes,
    };
    let document = std::str::from_utf8(bytes)
        .ok()
        .map(|text| text.strip_prefix('\u{feff}').unwrap_or(text))
        .and_then(|text| text.parse::<Table>().ok());
    let Some(document) = document else {
        return Loaded {
            action: FileAction::RenameToBad,
            notice: Some(text::INVALID_LAYOUT),
            ..Loaded::without_board(true)
        };
    };
    let mut rejected = false;
    let (board, newer) = read_board(document, &mut rejected);
    if !newer && !rejected && is_old_default(&board) {
        return Loaded::without_board(true);
    }
    Loaded {
        board: Some(board),
        first_run: false,
        read_only: newer.then_some(ReadOnly::Newer),
        // a newer file is never written, so there is nothing to protect
        action: if rejected && !newer {
            FileAction::CopyToBad
        } else {
            FileAction::Keep
        },
        notice: None,
    }
}

/// The default of earlier versions, never edited: one `TinyToys` group of tool actions in
/// table order.
fn is_old_default(board: &Board) -> bool {
    let [group] = board.groups.as_slice() else {
        return false;
    };
    let mut order = ToolAction::ALL.iter();
    board.extra.is_empty()
        && board.rejected.is_empty()
        && group.name == "TinyToys"
        && (group.color, group.icon, group.size, group.view)
            == (Color::Lilac, Icon::Wrench, Size::Wide, View::Tiles)
        && group.extra.is_empty()
        && group.rejected.is_empty()
        && !group.items.is_empty()
        && group.items.iter().all(|item| {
            item.name.is_none()
                && item.extra.is_empty()
                && matches!(item.target, Target::Action(action) if order.any(|a| *a == action))
        })
}

fn read_board(mut document: Table, rejected: &mut bool) -> (Board, bool) {
    let newer = match document.remove("version") {
        None => false,
        Some(Value::Integer(version)) if version >= VERSION => version > VERSION,
        Some(_) => {
            *rejected = true;
            false
        }
    };
    let mut board = Board::default();
    match document.remove("group") {
        None => {}
        Some(Value::Array(entries)) => {
            for entry in entries {
                match entry {
                    Value::Table(table) => board.groups.push(read_group(table, rejected)),
                    other => {
                        *rejected = true;
                        board.rejected.push(other);
                    }
                }
            }
        }
        // replaced by the groups on the next write; the copy keeps it
        Some(_) => *rejected = true,
    }
    board.extra = document;
    (board, newer)
}

fn read_group(mut table: Table, rejected: &mut bool) -> Group {
    let mut group = Group::new(text::DEFAULT_GROUP_NAME);
    match table.remove("name") {
        None => {}
        Some(Value::String(name)) if !name.trim().is_empty() => group.name = name,
        Some(_) => *rejected = true,
    }
    group.color = read_choice(&mut table, "color", Color::from_id, group.color, rejected);
    group.icon = read_choice(&mut table, "icon", Icon::from_id, group.icon, rejected);
    group.size = read_choice(&mut table, "size", Size::from_id, group.size, rejected);
    group.view = read_choice(&mut table, "view", View::from_id, group.view, rejected);
    match table.remove("loose") {
        None => {}
        Some(Value::Boolean(flag)) => group.loose = Some(flag),
        Some(_) => *rejected = true,
    }
    match table.remove("at") {
        None => {}
        Some(Value::Integer(pos)) if pos >= 0 => {
            group.at = usize::try_from(pos).ok();
            if group.at.is_none() {
                *rejected = true;
            }
        }
        Some(_) => *rejected = true,
    }
    match table.remove("item") {
        None => {}
        Some(Value::Array(entries)) => {
            for entry in entries {
                match read_item(&entry, rejected) {
                    Some(item) => group.items.push(item),
                    None => {
                        *rejected = true;
                        group.rejected.push(entry);
                    }
                }
            }
        }
        Some(_) => *rejected = true,
    }
    group.extra = table;
    group
}

fn read_choice<T>(
    table: &mut Table,
    key: &str,
    parse: fn(&str) -> Option<T>,
    default: T,
    rejected: &mut bool,
) -> T {
    let Some(value) = table.remove(key) else {
        return default;
    };
    value.as_str().and_then(parse).unwrap_or_else(|| {
        *rejected = true;
        default
    })
}

/// `None` for an item that must be kept as it is.
fn read_item(entry: &Value, rejected: &mut bool) -> Option<Item> {
    let mut table = entry.as_table()?.clone();
    let kind = table.remove("type")?;
    let mut required = |key: &str| match table.remove(key) {
        Some(Value::String(value)) if !value.is_empty() => Some(value),
        _ => None,
    };
    let target = match kind.as_str()? {
        "action" => Target::Action(ToolAction::from_id(&required("id")?)?),
        "app" => Target::App(required("app_id")?),
        "file" => Target::File(required("path").filter(|path| is_absolute(path))?),
        "folder" => Target::Folder(required("path").filter(|path| is_absolute(path))?),
        _ => return None,
    };
    let name = match table.remove("name") {
        None => None,
        Some(Value::String(name)) if !name.trim().is_empty() => Some(name),
        Some(_) => {
            *rejected = true;
            None
        }
    };
    Some(Item {
        target,
        name,
        extra: table,
    })
}
