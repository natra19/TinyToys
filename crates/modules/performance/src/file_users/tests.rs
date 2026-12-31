use tt_core::perf::ProcessIdentity;

use super::*;

fn user(pid: u32, created: u64, name: &str, kind: AppKind) -> FileUser {
    FileUser {
        identity: ProcessIdentity { pid, created },
        name: name.to_owned(),
        kind,
    }
}

fn record(pid: u32, created: u64, name: &str) -> ProcessRecord {
    ProcessRecord {
        identity: ProcessIdentity { pid, created },
        name: name.to_owned(),
        ..ProcessRecord::default()
    }
}

#[test]
fn an_entry_whose_pid_belongs_to_another_process_now_is_dropped() {
    let users = vec![
        user(10, 1, "", AppKind::App),
        user(11, 1, "Sync", AppKind::Service("SampleSync".to_owned())),
        user(12, 1, "gone", AppKind::Unknown),
    ];
    let processes = [record(10, 1, "writer.exe"), record(11, 2, "other.exe")];
    let holders = matched(users, &processes);
    assert_eq!(holders.len(), 1);
    assert_eq!(holders[0].name(), "writer.exe");
    assert_eq!(holders[0].detail(), "PID 10 · App");
}

#[test]
fn each_state_has_its_text_and_buttons() {
    let mut panel = Panel::new("C:\\x".into());
    assert_eq!(panel.message(), CHECKING);
    assert!(!panel.can_check_again() && !panel.noted());
    let check = panel.check;
    assert!(panel.answered(check, Ok(Vec::new())));
    assert_eq!(panel.message(), NOTHING);
    assert!(panel.can_check_again() && panel.noted());
    let texts = [
        (FileUsersError::Folder, FOLDER, false),
        (FileUsersError::Missing, MISSING_FILE, true),
        (
            FileUsersError::Windows(5),
            "Couldn't check this file. (error 5)",
            true,
        ),
    ];
    for (error, text, again) in texts {
        assert!(panel.answered(check, Err(error)));
        assert_eq!(panel.message(), text);
        assert_eq!(panel.can_check_again(), again);
        assert!(!panel.noted());
    }
}

#[test]
fn an_answer_for_an_earlier_file_is_ignored() {
    let first = Panel::new("C:\\a".into());
    let mut second = Panel::new("C:\\b".into());
    assert!(!second.answered(first.check, Ok(Vec::new())));
    assert_eq!(second.message(), CHECKING);
}
