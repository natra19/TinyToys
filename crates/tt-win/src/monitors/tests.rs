use super::*;

#[test]
fn every_monitor_has_a_distinct_stable_identity() {
    let Ok(first) = displays() else {
        // A session without a desktop has nothing to list.
        return;
    };
    let second = displays().expect("listed a moment ago");

    assert_eq!(first.iter().filter(|d| d.primary).count(), 1);
    for display in &first {
        assert!(!display.id.is_empty());
        assert!(display.monitor.dpi >= 96);
        assert!(display.monitor.work.width > 0 && display.monitor.work.height > 0);
        assert_eq!(first.iter().filter(|d| d.id == display.id).count(), 1);
        assert!(second.iter().any(|d| d.id == display.id));
    }
}
