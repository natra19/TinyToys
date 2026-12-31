use tt_core::perf::{Account, Unavailable};

use super::*;
use crate::fixtures::{facts, id, record};

fn processes(count: u32) -> Vec<ProcessRecord> {
    (1..=count).map(|pid| record(pid, "a.exe")).collect()
}

fn readable() -> ProcessFacts {
    let mut facts = facts(r"C:\a.exe");
    facts.account = Ok(Account::You);
    facts
}

#[test]
fn facts_fill_within_a_few_ticks_and_are_read_once() {
    let mut cache = FactsCache::default();
    let list = processes(250);
    let mut reads = Vec::new();
    let mut known = Vec::new();
    for _ in 0..5 {
        let found = cache.update(&list, |identity| {
            reads.push(identity);
            Some(Ok::<_, ()>(readable()))
        });
        known.push(found.len());
    }
    assert_eq!(known, [100, 200, 250, 250, 250]);
    assert_eq!(reads.len(), 250);
}

#[test]
fn processes_with_a_window_are_read_first() {
    let mut list = processes(150);
    list[149].has_window = true;
    let found = FactsCache::default().update(&list, |_| Some(Ok::<_, ()>(readable())));
    assert!(found.contains_key(&id(150)));
}

#[test]
fn what_cannot_be_read_is_tried_again_rarely() {
    let mut cache = FactsCache::default();
    let list = processes(2);
    let mut reads = 0;
    for _ in 0..=RETRY_AFTER {
        cache.update(&list, |identity| {
            reads += 1;
            if identity == id(1) {
                let mut facts = readable();
                facts.path = Err(Unavailable::Protected);
                Some(Ok(facts))
            } else {
                Some(Err(()))
            }
        });
    }
    assert_eq!(reads, 4);
}

#[test]
fn gone_processes_are_forgotten() {
    let mut cache = FactsCache::default();
    cache.update(&processes(3), |_| Some(Ok::<_, ()>(readable())));
    let found = cache.update(&processes(1), |_| Some(Ok::<_, ()>(readable())));
    assert_eq!(found.len(), 1);
    assert_eq!(cache.entries.len(), 1);
    let found = cache.update(&processes(2), |_| None::<Result<ProcessFacts, ()>>);
    assert_eq!(found.len(), 1);
}
