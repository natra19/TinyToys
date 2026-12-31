use super::*;

fn window() -> Candidate {
    Candidate {
        window: 10,
        exe: "editor.exe".to_owned(),
        title: "main.rs".to_owned(),
        topmost: false,
        elevated: false,
        owners: Vec::new(),
    }
}

fn nothing(_: isize) -> Option<Held> {
    None
}

fn excluded(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

#[test]
fn no_candidate_is_no_window() {
    assert_eq!(decide(None, nothing, &[]), Decision::NoWindow);
}

#[test]
fn an_ordinary_window_is_pinned() {
    assert_eq!(decide(Some(&window()), nothing, &[]), Decision::Pin(10));
}

#[test]
fn a_pinned_window_is_unpinned_even_if_excluded_or_elevated() {
    let target = Candidate {
        topmost: true,
        elevated: true,
        ..window()
    };
    let held = |w| (w == 10).then_some(Held::On);
    let found = decide(Some(&target), held, &excluded(&["editor.exe"]));
    assert_eq!(found, Decision::Unpin(10));
}

#[test]
fn a_dialog_of_a_pinned_window_unpins_its_owner() {
    let target = Candidate {
        owners: vec![7, 3],
        topmost: true,
        ..window()
    };
    let held = |w| (w == 3).then_some(Held::On);
    assert_eq!(decide(Some(&target), held, &[]), Decision::Unpin(3));
}

#[test]
fn exclusion_matches_the_whole_name_ignoring_case() {
    let names = excluded(&["EDITOR.EXE"]);
    let target = window();
    assert_eq!(
        decide(Some(&target), nothing, &names),
        Decision::Excluded("editor.exe")
    );
    for near in ["editor", "xeditor.exe", "editor.exe.bak"] {
        let found = decide(Some(&target), nothing, &excluded(&[near]));
        assert_eq!(found, Decision::Pin(10), "{near}");
    }
}

#[test]
fn exclusion_is_reported_before_elevation_and_topmost() {
    let target = Candidate {
        topmost: true,
        elevated: true,
        ..window()
    };
    let found = decide(Some(&target), nothing, &excluded(&["editor.exe"]));
    assert_eq!(found, Decision::Excluded("editor.exe"));
}

#[test]
fn an_elevated_window_is_refused_before_topmost() {
    let target = Candidate {
        topmost: true,
        elevated: true,
        ..window()
    };
    assert_eq!(decide(Some(&target), nothing, &[]), Decision::Elevated);
}

#[test]
fn a_window_topmost_by_itself_is_left_alone() {
    let target = Candidate {
        topmost: true,
        ..window()
    };
    assert_eq!(
        decide(Some(&target), nothing, &[]),
        Decision::AlreadyTopmost
    );
}

#[test]
fn a_window_being_unpinned_is_pinned_again() {
    let target = Candidate {
        topmost: true,
        ..window()
    };
    let held = |w| (w == 10).then_some(Held::Off);
    assert_eq!(decide(Some(&target), held, &[]), Decision::Pin(10));
}
