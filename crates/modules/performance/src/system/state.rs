//! Which sections are loading, loaded or failed. The window owns it, so the data goes with the
//! window. Answers of an older load generation are ignored.

use tt_core::perf::system::{Section, SectionId, SystemError};

#[derive(Clone, Debug, Default, PartialEq)]
pub enum SectionState {
    #[default]
    NotLoaded,
    /// `old` stays on screen until the new answer replaces it.
    Loading {
        old: Option<Section>,
    },
    Loaded(Section),
    Failed(SystemError),
}

impl SectionState {
    /// What can be shown.
    pub fn data(&self) -> Option<&Section> {
        match self {
            Self::Loaded(section) | Self::Loading { old: Some(section) } => Some(section),
            Self::NotLoaded | Self::Loading { old: None } | Self::Failed(_) => None,
        }
    }
}

/// What to hand to [`Engine::load_sections`](crate::engine::Engine), in this order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadRequest {
    pub generation: u64,
    pub sections: Vec<SectionId>,
}

#[derive(Debug, Default)]
pub struct SystemState {
    generation: u64,
    sections: [SectionState; SectionId::ALL.len()],
}

impl SystemState {
    pub fn get(&self, id: SectionId) -> &SectionState {
        &self.sections[id as usize]
    }

    /// The tab was opened: everything is loaded the first time only.
    pub fn opened(&mut self) -> Option<LoadRequest> {
        let untouched = self
            .sections
            .iter()
            .all(|state| *state == SectionState::NotLoaded);
        untouched.then(|| self.refresh())
    }

    /// **Refresh**: everything again, as a new generation.
    pub fn refresh(&mut self) -> LoadRequest {
        self.generation += 1;
        for id in SectionId::ALL {
            self.start(id);
        }
        LoadRequest {
            generation: self.generation,
            sections: SectionId::ALL.to_vec(),
        }
    }

    /// **Retry** of a failed section, within the current generation.
    pub fn retry(&mut self, id: SectionId) -> Option<LoadRequest> {
        if !matches!(self.get(id), SectionState::Failed(_)) {
            return None;
        }
        self.start(id);
        Some(LoadRequest {
            generation: self.generation,
            sections: vec![id],
        })
    }

    /// One section again, because what it may read changed; nothing before the first load.
    pub fn reload(&mut self, id: SectionId) -> Option<LoadRequest> {
        if *self.get(id) == SectionState::NotLoaded {
            return None;
        }
        self.start(id);
        Some(LoadRequest {
            generation: self.generation,
            sections: vec![id],
        })
    }

    /// Returns whether anything changed.
    pub fn receive(
        &mut self,
        generation: u64,
        id: SectionId,
        result: Result<Section, SystemError>,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        self.sections[id as usize] = match result {
            Ok(section) => SectionState::Loaded(section),
            Err(error) => SectionState::Failed(error),
        };
        true
    }

    fn start(&mut self, id: SectionId) {
        let state = &mut self.sections[id as usize];
        let old = match std::mem::take(state) {
            SectionState::Loaded(section) => Some(section),
            SectionState::Loading { old } => old,
            SectionState::NotLoaded | SectionState::Failed(_) => None,
        };
        *state = SectionState::Loading { old };
    }
}

#[cfg(test)]
mod tests;
