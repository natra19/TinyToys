//! Filling variables into a text: nesting, loops, size limits, and what was secret or missing.

use std::collections::{HashMap, HashSet};

use thiserror::Error;

use super::syntax::{Token, tokens};
use super::{Dynamic, Value, Variables};
use crate::mask::{Marked, Secrets};

/// How deep values may name other variables.
const MAX_NESTING: usize = 10;
/// Largest result of one text.
const MAX_RESULT: usize = 16 * 1024 * 1024;
/// Most bytes of values one Send may expand and insert, so large ones cannot fill the memory.
const MAX_EXPANDED: usize = 4 * MAX_RESULT;

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum VarError {
    #[error("{{{{{name}}}}} refers to itself ({}).", path.join(" → "))]
    Loop { name: String, path: Vec<String> },
    #[error("{{{{{0}}}}} nests more than 10 variables.")]
    TooDeep(String),
    #[error("{{{{{0}}}}} becomes too large.")]
    TooLarge(String),
}

/// A secret that a request uses: what the trust question names.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SecretUse {
    Variable(String),
    /// A secret field of Auth, with the key of the stored value.
    Auth {
        field: &'static str,
        key: String,
    },
}

#[derive(Clone)]
struct Expanded {
    text: Marked,
    /// Levels of variables, this one included.
    height: usize,
    /// Holds a [`Value::Tracked`], itself or through a variable it names.
    tracked: bool,
}

/// Resolves the texts of one Send. Each variable is expanded once, so a value that names
/// another many times costs no more than its result.
pub struct Resolver<'a> {
    variables: &'a Variables,
    dynamic: &'a Dynamic,
    cache: HashMap<String, Expanded>,
    expanded: usize,
    missing: Vec<String>,
    noted: HashSet<String>,
    used: Vec<SecretUse>,
    listed: HashSet<SecretUse>,
    secrets: Secrets,
    /// The tracked values used, and how often a text got one.
    tracked: Secrets,
    touched: usize,
}

impl<'a> Resolver<'a> {
    pub fn new(variables: &'a Variables, dynamic: &'a Dynamic) -> Self {
        Self {
            variables,
            dynamic,
            cache: HashMap::new(),
            expanded: 0,
            missing: Vec::new(),
            noted: HashSet::new(),
            used: Vec::new(),
            listed: HashSet::new(),
            secrets: Secrets::default(),
            tracked: Secrets::default(),
            touched: 0,
        }
    }

    /// The text with its variables filled in. A missing one stays as written.
    pub fn resolve(&mut self, template: &str) -> Result<Marked, VarError> {
        let mut out = Marked::default();
        for (_, part) in self.parts(template)? {
            out.push(&part);
        }
        Ok(out)
    }

    /// As [`Self::resolve`], in pieces; `true` marks a piece that is the value of a variable.
    pub(crate) fn parts(&mut self, template: &str) -> Result<Vec<(bool, Marked)>, VarError> {
        let mut parts = Vec::new();
        let mut length = 0;
        for token in tokens(template) {
            let (inserted, text) = match token {
                Token::Text(text) | Token::Escaped(text) => (false, Marked::plain(text)),
                Token::Reference(reference) => {
                    let mut stack = Vec::new();
                    match self.expand(reference.name, &mut stack)? {
                        Some(value) => {
                            check_size(length + value.text.len(), reference.name)?;
                            // Many fields naming one large value must not fill the memory.
                            self.expanded += value.text.len();
                            if self.expanded > MAX_EXPANDED {
                                return Err(VarError::TooLarge(reference.name.to_owned()));
                            }
                            self.touched += usize::from(value.tracked);
                            (true, value.text)
                        }
                        None => (false, Marked::plain(&template[reference.range])),
                    }
                }
            };
            length += text.len();
            if !text.is_empty() || inserted {
                parts.push((inserted, text));
            }
        }
        Ok(parts)
    }

    /// Names with no value, in the order first met.
    pub fn missing(&self) -> &[String] {
        &self.missing
    }

    pub fn used_secrets(&self) -> &[SecretUse] {
        &self.used
    }

    pub fn secrets(&self) -> &Secrets {
        &self.secrets
    }

    /// The [`Value::Tracked`] values used so far.
    pub(crate) fn tracked(&self) -> &Secrets {
        &self.tracked
    }

    /// Grows each time a text gets a tracked value: compare before and after.
    pub(crate) fn touched(&self) -> usize {
        self.touched
    }

    /// Registers a secret that does not come from a variable.
    pub(crate) fn add_secret(&mut self, value: &str) {
        self.secrets.add(value);
    }

    pub(crate) fn add_use(&mut self, used: SecretUse) {
        if self.listed.insert(used.clone()) {
            self.used.push(used);
        }
    }

    fn note_missing(&mut self, name: &str) {
        if !self.noted.contains(name) {
            self.noted.insert(name.to_owned());
            self.missing.push(name.to_owned());
        }
    }

    fn expand(
        &mut self,
        name: &str,
        stack: &mut Vec<String>,
    ) -> Result<Option<Expanded>, VarError> {
        let leaf = |text| Expanded {
            text,
            height: 0,
            tracked: false,
        };
        if let Some(dynamic) = name.strip_prefix('$') {
            let value = self.dynamic.value(dynamic);
            if value.is_none() {
                self.note_missing(name);
            }
            return Ok(value.map(|value| leaf(Marked::plain(value))));
        }
        if let Some(at) = stack.iter().position(|other| other == name) {
            let mut path = stack[at..].to_vec();
            path.push(name.to_owned());
            return Err(VarError::Loop {
                name: name.to_owned(),
                path,
            });
        }
        let top = || stack.first().map_or(name, String::as_str).to_owned();
        let height = self.cache.get(name).map_or(1, |known| known.height);
        if stack.len() + height > MAX_NESTING {
            return Err(VarError::TooDeep(top()));
        }
        if let Some(known) = self.cache.get(name) {
            return Ok(Some(known.clone()));
        }

        let variables = self.variables;
        let value = match variables.places(name).first() {
            Some((_, value)) => value,
            None => &Value::Unavailable,
        };
        let expanded = match value {
            Value::Template(template) => self.expand_template(name, template, stack)?,
            Value::Literal(text) => Expanded {
                text: Marked::plain(text),
                height: 1,
                tracked: false,
            },
            Value::Tracked(text) => {
                self.tracked.add(text);
                self.add_use(SecretUse::Variable(name.to_owned()));
                Expanded {
                    text: Marked::plain(text),
                    height: 1,
                    tracked: true,
                }
            }
            Value::Secret(text) => {
                self.secrets.add(text);
                self.add_use(SecretUse::Variable(name.to_owned()));
                Expanded {
                    text: Marked::secret(text),
                    height: 1,
                    tracked: false,
                }
            }
            Value::Unavailable => {
                self.note_missing(name);
                return Ok(None);
            }
            Value::Hidden => return Ok(None),
        };
        self.expanded += expanded.text.len();
        if expanded.text.len() > MAX_RESULT || self.expanded > MAX_EXPANDED {
            return Err(VarError::TooLarge(
                stack.first().map_or(name, String::as_str).to_owned(),
            ));
        }
        self.cache.insert(name.to_owned(), expanded.clone());
        Ok(Some(expanded))
    }

    fn expand_template(
        &mut self,
        name: &str,
        template: &str,
        stack: &mut Vec<String>,
    ) -> Result<Expanded, VarError> {
        stack.push(name.to_owned());
        let mut text = Marked::default();
        let mut height = 1;
        let mut tracked = false;
        for token in tokens(template) {
            match token {
                Token::Text(plain) | Token::Escaped(plain) => text.push_str(plain),
                Token::Reference(reference) => match self.expand(reference.name, stack)? {
                    Some(inner) => {
                        height = height.max(inner.height + 1);
                        tracked |= inner.tracked;
                        check_size(text.len() + inner.text.len(), &stack[0])?;
                        text.push(&inner.text);
                    }
                    None => text.push_str(&template[reference.range]),
                },
            }
        }
        stack.pop();
        Ok(Expanded {
            text,
            height,
            tracked,
        })
    }
}

fn check_size(length: usize, name: &str) -> Result<(), VarError> {
    if length > MAX_RESULT {
        return Err(VarError::TooLarge(name.to_owned()));
    }
    Ok(())
}
