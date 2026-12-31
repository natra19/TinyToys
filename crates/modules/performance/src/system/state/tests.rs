use tt_core::perf::system::{SectionId, SystemError};

use super::*;
use crate::system::samples::{loaded, section};

#[test]
fn sections_load_on_the_first_opening_only() {
    let mut state = SystemState::default();
    let request = state.opened().expect("first time");
    assert_eq!(request.sections, SectionId::ALL);
    assert_eq!(state.opened(), None);
}

#[test]
fn a_failed_section_leaves_the_others_and_can_be_retried() {
    let mut state = SystemState::default();
    let request = state.refresh();
    let generation = request.generation;
    state.receive(generation, SectionId::Windows, Err(SystemError::Malformed));
    let id = SectionId::Processor;
    state.receive(generation, id, Ok(section(id)));
    assert!(state.get(id).data().is_some());
    assert_eq!(state.retry(id), None);

    let again = state.retry(SectionId::Windows).expect("failed");
    assert_eq!(again.generation, generation);
    assert_eq!(again.sections, [SectionId::Windows]);
    let loading = SectionState::Loading { old: None };
    assert_eq!(*state.get(SectionId::Windows), loading);
}

#[test]
fn refresh_keeps_old_data_and_ignores_older_answers() {
    let mut state = loaded();
    let old = state.get(SectionId::Memory).data().cloned();
    let first = state.refresh();
    let second = state.refresh();
    assert_eq!(state.get(SectionId::Memory).data(), old.as_ref());
    let id = SectionId::Memory;
    let stale = Err(SystemError::Malformed);
    assert!(!state.receive(first.generation, id, stale));
    assert_eq!(state.get(id).data(), old.as_ref());
    assert!(state.receive(second.generation, id, Ok(section(id))));
}
