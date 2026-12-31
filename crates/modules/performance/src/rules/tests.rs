use tt_core::perf::ProcessIdentity;

use super::*;
use crate::fixtures::{facts, id, record};

fn guard(own: &HashSet<u32>) -> Guard<'_> {
    Guard {
        own_pids: own,
        system_root: Path::new(r"C:\Windows"),
    }
}

fn child(pid: u32, parent: u32, created: u64) -> ProcessRecord {
    let mut record = record(pid, "a.exe");
    record.parent_pid = parent;
    record.identity.created = created;
    record
}

#[test]
fn system_processes_are_critical_only_in_system32_or_without_a_path() {
    let own = HashSet::from([50]);
    let guard = guard(&own);
    let lsass = record(9, "LSASS.EXE");
    let real = facts(r"c:\windows\system32\lsass.exe");
    let fake = facts(r"C:\Temp\lsass.exe");
    assert!(is_critical(&lsass, Some(&real), guard));
    assert!(!is_critical(&lsass, Some(&fake), guard));
    assert!(is_critical(&lsass, Some(&facts("")), guard));
    assert!(is_critical(&lsass, None, guard));
    assert!(is_critical(&record(9, "Memory Compression"), None, guard));
}

#[test]
fn pid_0_and_4_own_processes_and_reported_ones_are_critical() {
    let own = HashSet::from([50]);
    let guard = guard(&own);
    let plain = facts(r"C:\a.exe");
    for pid in [0, 4, 50] {
        assert!(is_critical(&record(pid, "a.exe"), Some(&plain), guard));
    }
    let mut reported = plain.clone();
    reported.critical = true;
    assert!(is_critical(&record(7, "a.exe"), Some(&reported), guard));
    assert!(!is_critical(&record(7, "a.exe"), Some(&plain), guard));
}

#[test]
fn actions_give_the_spec_reasons() {
    let own = HashSet::new();
    let guard = guard(&own);
    let target = record(7, "a.exe");
    let mut denied = facts("");
    denied.access = Err(Unavailable::Protected);
    assert_eq!(
        allowed(Action::EndTask, &target, Some(&denied), guard).map_err(Refusal::reason),
        Err(
            "Windows doesn't let TinyToys end this process. It runs as administrator or is \
             protected."
                .to_owned()
        )
    );
    assert_eq!(
        allowed(Action::OpenFileLocation, &target, Some(&denied), guard).map_err(Refusal::reason),
        Err("Not available. Windows protects this process.".to_owned())
    );
    assert_eq!(
        allowed(Action::SetPriority, &record(4, "System"), None, guard),
        Err(Refusal::Critical)
    );
    assert_eq!(
        Refusal::Critical.reason(),
        "Windows needs this process. TinyToys won't end it."
    );
    assert_eq!(
        allowed(Action::Copy, &record(4, "System"), None, guard),
        Ok(())
    );
}

#[test]
fn a_group_can_be_ended_if_any_member_can() {
    let own = HashSet::from([1]);
    let guard = guard(&own);
    let (mine, other) = (record(1, "a.exe"), record(2, "a.exe"));
    let readable = facts(r"C:\a.exe");
    let members = [(&mine, Some(&readable)), (&other, Some(&readable))];
    assert_eq!(allowed_on_group(Action::EndTask, &members, guard), Ok(()));
    assert_eq!(
        allowed_on_group(Action::EndTask, &members[..1], guard),
        Err(Refusal::Critical)
    );
    assert_eq!(
        allowed_on_group(Action::EndTree, &members, guard),
        Err(Refusal::Group)
    );
}

#[test]
fn a_tree_takes_later_started_descendants_root_first() {
    let processes = [
        child(12, 11, 30),
        child(10, 1, 10),
        child(11, 10, 20),
        child(13, 10, 5),
        child(14, 99, 40),
    ];
    let root = ProcessIdentity {
        pid: 10,
        created: 10,
    };
    let pids: Vec<u32> = collect_tree(root, &processes)
        .iter()
        .map(|p| p.pid)
        .collect();
    assert_eq!(pids, [10, 11, 12]);
    assert!(collect_tree(id(99), &processes).is_empty());
}

#[test]
fn a_tree_survives_cycles_and_pid_0_is_never_a_parent() {
    let cycle = [child(5, 6, 20), child(6, 5, 30), child(5, 6, 40)];
    assert_eq!(collect_tree(cycle[0].identity, &cycle).len(), 3);
    let idle = [child(0, 0, 0), child(8, 0, 10)];
    assert_eq!(collect_tree(idle[0].identity, &idle).len(), 1);
}

#[test]
fn a_plan_skips_and_counts_what_cannot_be_ended() {
    let members = [id(1), id(2), id(3)];
    let plan = plan_end(&members, |member| member.pid != 2);
    assert_eq!(plan.targets, [id(1), id(3)]);
    assert_eq!(plan.skipped, 1);
}

#[test]
fn result_messages_count_correctly() {
    assert_eq!(end_result("a", 3, 0), None);
    assert_eq!(end_result("a", 0, 1), Some("Couldn't end a.".to_owned()));
    assert_eq!(
        end_result("a", 4, 1).as_deref(),
        Some("Ended 4 processes. 1 couldn't be ended.")
    );
    assert_eq!(
        end_result("a", 1, 2).as_deref(),
        Some("Ended 1 process. 2 couldn't be ended.")
    );
    assert_eq!(change_failed("a"), "Couldn't change a.");
}

#[test]
fn unread_facts_are_not_taken_for_a_protected_process() {
    let own = HashSet::new();
    let guard = guard(&own);
    let target = record(7, "a.exe");
    for action in [
        Action::EndTask,
        Action::EndTree,
        Action::SetPriority,
        Action::EfficiencyMode,
    ] {
        assert_eq!(allowed(action, &target, None, guard), Ok(()));
    }
    assert_eq!(
        allowed_on_group(Action::EndTask, &[(&target, None)], guard),
        Ok(())
    );
    // a system name stays refused until its path says otherwise
    assert_eq!(
        allowed(Action::EndTask, &record(9, "lsass.exe"), None, guard),
        Err(Refusal::Critical)
    );
    assert_eq!(
        allowed(Action::CopyPath, &target, None, guard),
        Err(Refusal::Unreadable(Unavailable::NotRead))
    );
}
