//! Names of imported environments: none that a collection has already, in any case.

use std::collections::HashSet;

use tt_http::model::Environment;
use tt_http::store::EnvironmentNode;
use tt_http::store::names::slug;

use super::Stop;
use super::report::capped;
use crate::trust::text;

/// Room left for a number in a file name, which keeps 60 characters.
const BASE: usize = 50;

#[derive(Default)]
pub(crate) struct Names {
    names: HashSet<String>,
    files: HashSet<String>,
    /// What was asked for and what was given instead.
    renamed: Vec<(String, String)>,
}

impl Names {
    pub(crate) fn of(existing: &[EnvironmentNode]) -> Self {
        Self {
            names: existing.iter().map(|e| e.name.to_lowercase()).collect(),
            files: existing
                .iter()
                .map(|e| e.path.name().to_lowercase())
                .collect(),
            renamed: Vec::new(),
        }
    }

    fn free(&self, name: &str) -> bool {
        let file = format!("{}.toml", slug(name, "environment"));
        !self.names.contains(&name.to_lowercase()) && !self.files.contains(&file)
    }

    /// The environment under its name, or the next free one: `staging-2`.
    pub(crate) fn take(&mut self, environment: &Environment) -> Result<Environment, Stop> {
        let mut out = environment.clone();
        if !self.free(&out.name) {
            let mut base = environment.name.clone();
            if !slug(&format!("{base}-1000"), "environment").ends_with("-1000") {
                base = base.chars().take(BASE).collect();
            }
            out.name = (2..1000)
                .map(|n| format!("{base}-{n}"))
                .find(|name| self.free(name))
                .ok_or_else(|| Stop::because("too many environments share a name"))?;
            self.renamed
                .push((environment.name.clone(), out.name.clone()));
        }
        self.names.insert(out.name.to_lowercase());
        self.files
            .insert(format!("{}.toml", slug(&out.name, "environment")));
        Ok(out)
    }

    /// One note for all of them.
    pub(crate) fn note(&self) -> Option<String> {
        match self.renamed.as_slice() {
            [] => None,
            [(wanted, given)] => Some(format!(
                "The name {} was taken, so the new environment is {}.",
                text::name(wanted),
                text::name(given)
            )),
            many => {
                let given = many.iter().map(|(_, given)| text::name(given)).collect();
                Some(format!(
                    "Some names were taken, so these new environments are {}.",
                    capped(given)
                ))
            }
        }
    }
}
