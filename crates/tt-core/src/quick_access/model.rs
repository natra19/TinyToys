//! The board: groups of pinned items, with the ids used in `quick-access.toml`.

use toml::{Table, Value};

use super::ToolAction;

#[cfg(test)]
mod tests;

/// Defines an enum whose variants have a stored id and an English label.
macro_rules! choice {
    ($(#[$doc:meta])* $name:ident { $($variant:ident = $id:literal, $label:literal;)+ }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name {
            $($variant,)+
        }

        impl $name {
            /// Every value, in the order the choices are shown.
            pub const ALL: &'static [Self] = &[$(Self::$variant,)+];

            /// The value stored in the file.
            pub fn id(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)+
                }
            }

            /// The name shown in the UI.
            pub fn label(self) -> &'static str {
                match self {
                    $(Self::$variant => $label,)+
                }
            }

            pub fn from_id(id: &str) -> Option<Self> {
                Self::ALL.iter().copied().find(|value| value.id() == id)
            }
        }
    };
}

choice!(Color {
    Neutral = "neutral", "Grey";
    Blue = "blue", "Blue";
    Rose = "rose", "Rose";
    Green = "green", "Green";
    Sand = "sand", "Sand";
    Lilac = "lilac", "Lilac";
    Teal = "teal", "Teal";
    Olive = "olive", "Olive";
    Plum = "plum", "Plum";
});

choice!(Icon {
    Wrench = "wrench", "Tools";
    Briefcase = "briefcase", "Briefcase";
    Code = "code", "Code";
    PlayCircle = "play_circle", "Media";
    Star = "star", "Star";
    Globe = "globe", "Globe";
    Heart = "heart", "Heart";
    Chat = "chat", "Chat";
    Money = "money", "Money";
    Games = "games", "Games";
    Folder = "folder", "Folder";
});

choice!(
    /// Block size. It sets the minimum only; packing may stretch a block.
    Size {
        Small = "small", "Small";
        Wide = "wide", "Wide";
        Tall = "tall", "Tall";
    }
);

choice!(View {
    Tiles = "tiles", "Tiles";
    Rows = "rows", "Rows";
});

/// What an item opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Action(ToolAction),
    /// An `shell:AppsFolder` id.
    App(String),
    /// A stored path, possibly starting with a known-folder `%VAR%`.
    File(String),
    Folder(String),
}

impl Target {
    /// Whether two targets open the same thing: ids and Windows paths ignore case.
    pub fn same_as(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Action(a), Self::Action(b)) => a == b,
            (Self::App(a), Self::App(b)) => a.to_lowercase() == b.to_lowercase(),
            (Self::File(a) | Self::Folder(a), Self::File(b) | Self::Folder(b)) => {
                comparable_path(a) == comparable_path(b)
            }
            _ => false,
        }
    }
}

/// Lower case, backslashes, no trailing separator.
pub(super) fn comparable_path(path: &str) -> String {
    path.replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub target: Target,
    /// Overrides the default name.
    pub name: Option<String>,
    /// Keys this version does not know.
    pub(super) extra: Table,
}

impl Item {
    pub fn new(target: Target, name: Option<String>) -> Self {
        Self {
            target,
            name,
            extra: Table::new(),
        }
    }

    /// The name without the override: the action's name, the app id, or the last path part.
    pub fn default_name(&self) -> &str {
        match &self.target {
            Target::Action(action) => action.name(),
            Target::App(app_id) => app_id,
            Target::File(path) | Target::Folder(path) => {
                let trimmed = path.trim_end_matches(['\\', '/']);
                match trimmed.rsplit(['\\', '/']).next() {
                    // a drive root such as `C:\` has no last part of its own
                    Some(last) if !last.is_empty() && !last.ends_with(':') => last,
                    _ => path,
                }
            }
        }
    }

    pub fn display_name(&self) -> &str {
        self.name.as_deref().unwrap_or_else(|| self.default_name())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub name: String,
    pub color: Color,
    pub icon: Icon,
    pub size: Size,
    pub view: View,
    /// Marks the default loose-pins group when created or renamed.
    pub loose: Option<bool>,
    /// Optional board slot index for a folder tile among loose pins and folders.
    pub at: Option<usize>,
    pub items: Vec<Item>,
    pub(super) extra: Table,
    /// Items that could not be read, kept verbatim and written after the visible ones.
    pub(super) rejected: Vec<Value>,
}

impl Group {
    /// An empty group with the default keys.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            color: Color::Neutral,
            icon: Icon::Folder,
            size: Size::Small,
            view: View::Tiles,
            loose: None,
            at: None,
            items: Vec::new(),
            extra: Table::new(),
            rejected: Vec::new(),
        }
    }

    /// Whether this group holds unknown fields or hidden records from another version.
    pub fn has_unknown_data(&self) -> bool {
        !self.extra.is_empty() || !self.rejected.is_empty()
    }
}

/// One tile on the Pinned board: either a loose pin or a folder tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BoardSlot {
    Pin(super::ItemRef),
    Folder(usize),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    pub groups: Vec<Group>,
    pub(super) extra: Table,
    /// Entries of `group` that are not tables.
    pub(super) rejected: Vec<Value>,
}

impl Board {
    /// Index of the group holding loose pins: first with `loose = true`, else first named
    /// `"Pinned"` when no marker exists.
    pub fn loose_group(&self) -> Option<usize> {
        if let Some(pos) = self.groups.iter().position(|g| g.loose == Some(true)) {
            return Some(pos);
        }
        self.groups
            .iter()
            .position(|g| g.loose.is_none() && g.name == super::PINNED_GROUP_NAME)
    }

    pub fn is_loose(&self, group: usize) -> bool {
        self.loose_group() == Some(group)
    }

    /// Returns the loose group index, creating a neutral `Pinned` (`loose = true`) at the front
    /// only when none exists.
    pub fn ensure_loose(&mut self) -> usize {
        if let Some(index) = self.loose_group() {
            return index;
        }
        let mut group = super::pinned_group();
        group.loose = Some(true);
        self.groups.insert(0, group);
        0
    }

    /// The ordered tiles of the Pinned board: loose pins interleaved with folders according to
    /// each folder's optional `at` position (folders without `at` stand after loose pins in
    /// file order).
    pub fn slots(&self) -> Vec<BoardSlot> {
        let loose = self.loose_group();
        let mut slots: Vec<BoardSlot> = match loose {
            Some(g) => (0..self.groups[g].items.len())
                .map(|i| BoardSlot::Pin(super::ItemRef::new(g, i)))
                .collect(),
            None => Vec::new(),
        };
        let mut placed: Vec<(usize, usize)> = Vec::new();
        let mut trailing: Vec<usize> = Vec::new();
        for (g, group) in self.groups.iter().enumerate() {
            if Some(g) == loose {
                continue;
            }
            match group.at {
                Some(at) => placed.push((at, g)),
                None => trailing.push(g),
            }
        }
        placed.sort_by_key(|&(at, g)| (at, g));
        for (at, g) in placed {
            let index = at.min(slots.len());
            slots.insert(index, BoardSlot::Folder(g));
        }
        for g in trailing {
            slots.push(BoardSlot::Folder(g));
        }
        slots
    }

    /// Total number of tiles (loose pins + folders) on the Pinned board.
    pub fn tile_count(&self) -> usize {
        let loose = self.loose_group();
        let loose_pins = loose.map_or(0, |g| self.groups[g].items.len());
        let folders = self.groups.len() - usize::from(loose.is_some());
        loose_pins + folders
    }

    /// Total number of pinned items across the loose group and all folders.
    pub fn total_items(&self) -> usize {
        self.groups.iter().map(|g| g.items.len()).sum()
    }
}
