//! Variables: syntax, escaping, precedence, nesting and dynamic values.

mod dynamic;
mod resolve;
mod syntax;

pub use dynamic::Dynamic;
pub use resolve::{Resolver, SecretUse, VarError};
pub use syntax::{Reference, only_references, references};

use std::collections::HashMap;
use std::fmt;

use crate::model::{Variable, VariableValue};

/// Where a value comes from. The order of the variants is the precedence: the first wins.
/// Folders are added nearest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    Captured,
    Environment(String),
    Folder(String),
    Collection(String),
    Globals,
}

impl Origin {
    fn rank(&self) -> u8 {
        match self {
            Self::Captured => 0,
            Self::Environment(_) => 1,
            Self::Folder(_) => 2,
            Self::Collection(_) => 3,
            Self::Globals => 4,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Value {
    /// May name other variables.
    Template(String),
    /// Used as it is. Captured values are literals: a server's answer must not be able to name
    /// (and so send away) other variables.
    Literal(String),
    /// Used as it is, and hidden wherever the request is shown.
    Secret(String),
    /// Used and shown as it is, but followed like a secret on its way out: a captured value
    /// that is not masked goes to another host only after the same question.
    Tracked(String),
    /// A secret with no value on this PC. It still shadows lower scopes.
    Unavailable,
    /// Left as `{{name}}` in the result, for copies without secret values.
    Hidden,
}

impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Template(text) => f.debug_tuple("Template").field(text).finish(),
            Self::Literal(text) => f.debug_tuple("Literal").field(text).finish(),
            Self::Secret(_) => f.write_str("Secret(..)"),
            Self::Tracked(_) => f.write_str("Tracked(..)"),
            Self::Unavailable => f.write_str("Unavailable"),
            Self::Hidden => f.write_str("Hidden"),
        }
    }
}

/// All variables a request can see.
#[derive(Clone, Debug, Default)]
pub struct Variables {
    /// Per name, the winner first.
    places: HashMap<String, Vec<(Origin, Value)>>,
}

impl Variables {
    pub fn insert(&mut self, origin: Origin, name: &str, value: Value) {
        let places = self.places.entry(name.to_owned()).or_default();
        let at = places.partition_point(|(other, _)| other.rank() <= origin.rank());
        places.insert(at, (origin, value));
    }

    /// Adds the variables of a file; `secret` looks up a secret value on this PC by name.
    pub fn add(
        &mut self,
        origin: &Origin,
        variables: &[Variable],
        secret: impl Fn(&str) -> Option<String>,
    ) {
        for variable in variables {
            let value = match &variable.value {
                VariableValue::Plain(text) => Value::Template(text.clone()),
                VariableValue::Secret => {
                    secret(&variable.name).map_or(Value::Unavailable, Value::Secret)
                }
            };
            self.insert(origin.clone(), &variable.name, value);
        }
    }

    /// Every name that is set somewhere.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.places.keys().map(String::as_str)
    }

    /// Every place that sets `name`, the one in effect first.
    pub fn places(&self, name: &str) -> &[(Origin, Value)] {
        self.places.get(name).map_or(&[], Vec::as_slice)
    }

    /// The same variables with `stand_in` in the place of every secret value: for a preview,
    /// which must not hold one however it quotes its text.
    pub fn with_stand_in(&self, stand_in: &str) -> Self {
        let mut copy = self.clone();
        for (_, value) in copy.places.values_mut().flatten() {
            if matches!(value, Value::Secret(_)) {
                *value = Value::Secret(stand_in.to_owned());
            }
        }
        copy
    }

    /// The same variables with every secret left as `{{name}}`.
    pub fn without_secrets(&self) -> Self {
        let mut copy = self.clone();
        for (_, value) in copy.places.values_mut().flatten() {
            if matches!(value, Value::Secret(_) | Value::Unavailable) {
                *value = Value::Hidden;
            }
        }
        copy
    }
}

#[cfg(test)]
mod tests;
