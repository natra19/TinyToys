use tt_core::perf::CoreClass::{Efficiency, Performance};

use super::*;

/// A core record with one group mask.
fn core(class: u8, group: u16, mask: usize) -> Vec<u8> {
    let mut record = vec![0u8; MASKS + AFFINITY];
    let size = record.len() as u32;
    record[4..8].copy_from_slice(&size.to_le_bytes());
    record[EFFICIENCY_CLASS] = class;
    record[GROUP_COUNT..MASKS].copy_from_slice(&1u16.to_le_bytes());
    record[MASKS..MASKS + size_of::<usize>()].copy_from_slice(&mask.to_le_bytes());
    let at = MASKS + size_of::<usize>();
    record[at..at + 2].copy_from_slice(&group.to_le_bytes());
    record
}

fn labels(found: &CoreClasses) -> Vec<(u16, u8, CoreClass)> {
    found
        .processors
        .iter()
        .map(|p| (p.group, p.number, p.class))
        .collect()
}

#[test]
fn one_class_has_no_labels() {
    let records = [core(0, 0, 0b11), core(0, 0, 0b100)].concat();
    assert_eq!(classes(&records), None);
}

#[test]
fn the_highest_class_is_the_p_core_and_counts_are_of_cores() {
    // one SMT P-core, two E-cores; the records need not come in processor order
    let records = [core(0, 0, 0b100), core(1, 0, 0b11), core(0, 0, 0b1000)].concat();
    let found = classes(&records).expect("two classes");
    assert_eq!((found.performance_cores, found.efficiency_cores), (1, 2));
    assert_eq!(
        labels(&found),
        [
            (0, 0, Performance),
            (0, 1, Performance),
            (0, 2, Efficiency),
            (0, 3, Efficiency)
        ]
    );
}

#[test]
fn of_three_classes_only_the_highest_is_a_p_core() {
    let records = [core(2, 0, 1), core(1, 0, 2), core(0, 0, 4)].concat();
    let found = classes(&records).expect("classes");
    assert_eq!((found.performance_cores, found.efficiency_cores), (1, 2));
}

#[test]
fn processors_are_ordered_by_group_then_number() {
    let records = [core(1, 1, 1), core(0, 0, 0b10), core(1, 0, 1)].concat();
    let found = classes(&records).expect("classes");
    assert_eq!(
        labels(&found),
        [(0, 0, Performance), (0, 1, Efficiency), (1, 0, Performance)]
    );
}

#[test]
fn a_cut_record_has_no_labels() {
    let records = [core(1, 0, 1), core(0, 0, 2)].concat();
    assert_eq!(classes(&records[..records.len() - 1]), None);
    assert_eq!(classes(&[]), None);
}
