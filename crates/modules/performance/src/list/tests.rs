use std::time::{Duration, Instant};

use tt_core::perf::{Totals, Unavailable};

use super::*;
use crate::fixtures::{facts, id, process_list, record, with_facts};

struct Data {
    list: ProcessList,
    rates: HashMap<ProcessIdentity, ProcessRates>,
}

impl Data {
    fn new(processes: &[(u32, &str, f32)]) -> Self {
        let records = processes.iter().map(|(pid, name, _)| {
            let mut record = record(*pid, name);
            record.private_working_set = u64::from(*pid);
            record
        });
        let rates = processes.iter().map(|(pid, _, cpu)| {
            let rates = ProcessRates {
                cpu_percent: if *cpu < 0.0 {
                    Err(Unavailable::NotMeasuredYet)
                } else {
                    Ok(*cpu)
                },
                io_bytes_per_s: Ok(0.0),
                gpu_percent: Ok(0.0),
            };
            (id(*pid), rates)
        });
        Self {
            list: process_list(records.collect()),
            rates: rates.collect(),
        }
    }

    fn snapshot(&self) -> Snapshot<'_> {
        Snapshot {
            list: &self.list,
            rates: &self.rates,
        }
    }
}

fn names(view: &ListView) -> Vec<String> {
    view.rows.iter().map(|row| row.name.clone()).collect()
}

fn pids(view: &ListView) -> Vec<Option<u32>> {
    view.rows.iter().map(|row| row.pid).collect()
}

fn filtered(state: &mut ListState, text: &str, scope: Scope) {
    state.set_filter(Filter {
        text: text.to_owned(),
        scope,
    });
}

fn browser_and_editor() -> Data {
    Data::new(&[
        (1, "web.exe", 2.0),
        (2, "web.exe", 3.0),
        (3, "edit.exe", 4.0),
    ])
}

fn browser_key() -> GroupKey {
    group_key(&record(1, "web.exe"), None)
}

#[test]
fn cpu_descending_is_the_default_with_missing_values_last_both_ways() {
    let data = Data::new(&[(1, "a", 1.0), (2, "b", -1.0), (3, "c", 9.0)]);
    let mut state = ListState::new(false);
    assert_eq!(names(&state.rows(data.snapshot(), false)), ["c", "a", "b"]);
    state.choose_sort(SortKey::Cpu);
    assert_eq!(names(&state.rows(data.snapshot(), false)), ["a", "c", "b"]);
}

#[test]
fn text_starts_ascending_and_ties_go_by_name_then_pid() {
    let data = Data::new(&[(5, "Beta", 0.0), (4, "alpha", 0.0), (2, "beta", 0.0)]);
    let mut state = ListState::new(false);
    assert_eq!(
        pids(&state.rows(data.snapshot(), false)),
        [Some(4), Some(2), Some(5)]
    );
    state.choose_sort(SortKey::Name);
    assert!(!state.sort().descending);
    state.choose_sort(SortKey::Memory);
    assert!(state.sort().descending);
}

#[test]
fn filter_ignores_case_and_vietnamese_marks_over_name_description_and_pid() {
    let mut data = Data::new(&[(10, "a.exe", 0.0), (77, "b.exe", 0.0)]);
    let mut described = facts(r"c:\a.exe");
    described.description = Some("Đường dẫn".to_owned());
    data.list = with_facts(data.list, 10, described);
    let mut state = ListState::new(true);
    for text in ["duong", "ĐƯỜNG", "A.EXE", "10"] {
        filtered(&mut state, text, Scope::All);
        assert_eq!(pids(&state.rows(data.snapshot(), false)), [Some(10)]);
    }
}

#[test]
fn apps_and_background_split_by_windows_and_keep_an_app_together() {
    let mut data = browser_and_editor();
    data.list.processes[0].has_window = true;
    let mut state = ListState::new(true);
    filtered(&mut state, "", Scope::Apps);
    let view = state.rows(data.snapshot(), false);
    assert_eq!(view.rows.len(), 1);
    assert!(matches!(view.rows[0].kind, RowKind::Group { count: 2, .. }));
    filtered(&mut state, "", Scope::Background);
    assert_eq!(names(&state.rows(data.snapshot(), false)), ["edit.exe"]);
}

#[test]
fn a_group_sums_its_members_and_starts_collapsed() {
    let data = browser_and_editor();
    let mut state = ListState::new(true);
    let view = state.rows(data.snapshot(), false);
    assert_eq!(names(&view), ["web.exe", "edit.exe"]);
    assert_eq!(view.rows[0].cpu, Ok(5.0));
    assert_eq!(view.rows[0].memory, Ok(3));
    assert_eq!(view.rows[0].pid, None);
    assert_eq!(view.rows[1].kind, RowKind::Process);
    state.toggle(&browser_key(), data.snapshot());
    let view = state.rows(data.snapshot(), false);
    assert_eq!(pids(&view), [None, Some(2), Some(1), Some(3)]);
    assert_eq!(view.rows[1].kind, RowKind::Member);
}

#[test]
fn grouping_needs_the_same_path_and_session() {
    let mut data = Data::new(&[(1, "x.exe", 0.0), (2, "x.exe", 0.0), (3, "x.exe", 0.0)]);
    data.list = with_facts(data.list, 1, facts(r"C:\One\x.exe"));
    data.list = with_facts(data.list, 2, facts(r"c:\one\X.exe"));
    data.list = with_facts(data.list, 3, facts(r"C:\Two\x.exe"));
    let mut state = ListState::new(true);
    assert_eq!(state.rows(data.snapshot(), false).rows.len(), 2);
    data.list.processes[1].session_id = 2;
    assert_eq!(state.rows(data.snapshot(), false).rows.len(), 3);
}

#[test]
fn a_match_inside_a_group_expands_it_with_the_matching_rows_only() {
    let data = browser_and_editor();
    let mut state = ListState::new(true);
    filtered(&mut state, "2", Scope::All);
    let view = state.rows(data.snapshot(), false);
    assert_eq!(pids(&view), [None, Some(2)]);
    assert_eq!(view.rows[0].cpu, Ok(5.0));
    assert_eq!(
        view.rows[0].kind,
        RowKind::Group {
            count: 2,
            expanded: true
        }
    );
}

#[test]
fn selection_follows_identity_and_is_dropped_when_it_vanishes() {
    let data = browser_and_editor();
    let mut state = ListState::new(false);
    state.select(Some(RowId::Process(id(1))));
    assert_eq!(state.rows(data.snapshot(), false).selected, Some(2));
    state.choose_sort(SortKey::Cpu);
    assert_eq!(state.rows(data.snapshot(), false).selected, Some(0));
    let gone = Data::new(&[(3, "edit.exe", 0.0)]);
    assert_eq!(state.rows(gone.snapshot(), false).selected, None);
    assert_eq!(state.selection(), None);
}

#[test]
fn a_selected_process_stays_visible_when_it_joins_a_group() {
    let mut state = ListState::new(true);
    state.select(Some(RowId::Process(id(1))));
    let alone = Data::new(&[(1, "web.exe", 0.0)]);
    state.rows(alone.snapshot(), false);
    let view = state.rows(browser_and_editor().snapshot(), false);
    assert_eq!(view.selected.map(|at| view.rows[at].pid), Some(Some(1)));
}

#[test]
fn a_selected_group_left_with_one_process_selects_its_row() {
    let mut state = ListState::new(true);
    state.select(Some(RowId::Group(browser_key())));
    state.rows(browser_and_editor().snapshot(), false);
    let alone = Data::new(&[(1, "web.exe", 0.0)]);
    let view = state.rows(alone.snapshot(), false);
    assert_eq!(state.selection(), Some(&RowId::Process(id(1))));
    assert_eq!(view.selected, Some(0));
}

#[test]
fn collapsing_moves_the_selection_to_the_group() {
    let data = browser_and_editor();
    let mut state = ListState::new(true);
    state.toggle(&browser_key(), data.snapshot());
    state.select(Some(RowId::Process(id(2))));
    state.toggle(&browser_key(), data.snapshot());
    let view = state.rows(data.snapshot(), false);
    assert_eq!(view.selected, Some(0));
    assert_eq!(state.selection(), Some(&RowId::Group(browser_key())));
}

#[test]
fn a_held_order_keeps_places_while_values_change_and_adds_new_rows_last() {
    let mut state = ListState::new(false);
    let before = Data::new(&[(1, "a", 5.0), (2, "b", 1.0)]);
    state.rows(before.snapshot(), false);
    let after = Data::new(&[(1, "a", 0.0), (2, "b", 9.0), (3, "c", 99.0)]);
    let view = state.rows(after.snapshot(), true);
    assert_eq!(names(&view), ["a", "b", "c"]);
    assert_eq!(view.rows[0].cpu, Ok(0.0));
    assert_eq!(names(&state.rows(after.snapshot(), false)), ["c", "b", "a"]);
}

#[test]
fn choosing_a_header_reorders_even_while_held() {
    let data = Data::new(&[(1, "a", 5.0), (2, "b", 1.0)]);
    let mut state = ListState::new(false);
    state.rows(data.snapshot(), false);
    state.choose_sort(SortKey::Cpu);
    assert_eq!(names(&state.rows(data.snapshot(), true)), ["b", "a"]);
}

#[test]
fn the_order_holds_for_pointer_menu_and_three_seconds_after_a_key() {
    let start = Instant::now();
    let key = HoldState {
        last_list_key: Some(start),
        ..HoldState::default()
    };
    assert!(key.holds(start + Duration::from_secs(2)));
    assert!(!key.holds(start + LIST_KEY_HOLD));
    assert!(!HoldState::default().holds(start));
    let pointer = HoldState {
        pointer_over_list: true,
        ..HoldState::default()
    };
    let menu = HoldState {
        menu_or_dialog_open: true,
        ..HoldState::default()
    };
    assert!(pointer.holds(start) && menu.holds(start));
}

#[test]
fn an_app_keeps_its_held_place_when_it_becomes_a_group() {
    let mut state = ListState::new(true);
    let before = Data::new(&[(1, "web.exe", 9.0), (3, "edit.exe", 1.0)]);
    state.rows(before.snapshot(), false);
    let view = state.rows(browser_and_editor().snapshot(), true);
    assert_eq!(names(&view), ["web.exe", "edit.exe"]);
}

#[test]
fn the_status_line_counts_all_processes() {
    let totals = Totals {
        cpu_percent: Ok(12.0),
        memory_used: Err(Unavailable::Failed),
        memory_total: Ok(8),
    };
    let status = Status::new(&browser_and_editor().list, totals, true);
    assert_eq!((status.processes, status.paused), (3, true));
    assert_eq!(status.memory_used, Err(Unavailable::Failed));
}
