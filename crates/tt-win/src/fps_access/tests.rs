//! No test starts `net.exe` or raises a prompt: changes go through a fake elevator.

use std::cell::RefCell;

use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, RegCloseKey, RegCreateKeyW, RegDeleteTreeW,
};
use windows::Win32::UI::Shell::CommandLineToArgvW;
use windows::core::PCWSTR;

use super::*;
use crate::handle::wide;

/// Records what would have been run and answers with a fixed result.
struct Fake {
    result: Result<u32, bool>,
    calls: RefCell<Vec<(String, String, String)>>,
    owners: RefCell<Vec<Option<isize>>>,
}

impl Fake {
    /// `Err(true)` is a cancelled prompt, `Err(false)` another launch failure.
    fn new(result: Result<u32, bool>) -> Self {
        Self {
            result,
            calls: RefCell::default(),
            owners: RefCell::default(),
        }
    }
}

impl Elevator for Fake {
    fn run(
        &self,
        program: &str,
        parameters: &str,
        directory: &str,
        owner: Option<isize>,
    ) -> Result<u32, LaunchError> {
        self.owners.borrow_mut().push(owner);
        self.calls
            .borrow_mut()
            .push((program.into(), parameters.into(), directory.into()));
        self.result.map_err(|cancelled| {
            if cancelled {
                LaunchError::Cancelled
            } else {
                LaunchError::Os(OsError::from_thread())
            }
        })
    }
}

fn request(account: &str) -> Request {
    Request {
        system_directory: r"C:\Windows\System32".into(),
        group: "Performance Log Users".into(),
        account: account.into(),
        supported: true,
        redirected: false,
        owner: None,
    }
}

fn run(change: AccessChange, result: Result<u32, bool>, member_after: bool) -> Outcome {
    apply(change, &request(r"PC\user"), &Fake::new(result), || {
        Ok(member_after)
    })
}

#[test]
fn net_exe_is_run_by_full_path_from_the_system_directory() {
    let fake = Fake::new(Ok(0));
    apply(AccessChange::Add, &request(r"PC\John Smith"), &fake, || {
        Ok(true)
    });
    assert_eq!(
        *fake.calls.borrow(),
        [(
            r"C:\Windows\System32\net.exe".to_owned(),
            r#"localgroup "Performance Log Users" "PC\John Smith" /add"#.to_owned(),
            r"C:\Windows\System32".to_owned(),
        )]
    );
}

#[test]
fn done_needs_a_zero_exit_and_the_membership_read_back() {
    use AccessChange::{Add, Remove};
    assert_eq!(run(Add, Ok(0), true), Outcome::Done);
    assert_eq!(run(Remove, Ok(0), false), Outcome::Done);
    assert_eq!(run(Add, Ok(0), false), Outcome::Failed);
    assert_eq!(run(Remove, Ok(0), true), Outcome::Failed);
    assert_eq!(run(Add, Ok(2), true), Outcome::Failed);
}

#[test]
fn a_cancelled_prompt_and_a_failed_launch_differ() {
    assert_eq!(run(AccessChange::Add, Err(true), false), Outcome::Cancelled);
    assert_eq!(run(AccessChange::Add, Err(false), false), Outcome::Failed);
}

#[test]
fn a_membership_that_cannot_be_read_back_is_a_failure() {
    let outcome = apply(AccessChange::Add, &request("u"), &Fake::new(Ok(0)), || {
        Err(AccessError::Group(5))
    });
    assert_eq!(outcome, Outcome::Failed);
}

#[test]
fn a_name_that_cannot_be_quoted_starts_nothing() {
    for bad in ["", "a\" /add", "pc\\", "a\nb"] {
        let fake = Fake::new(Ok(0));
        let outcome = apply(AccessChange::Add, &request(bad), &fake, || Ok(true));
        assert_eq!(outcome, Outcome::Failed, "{bad:?}");
        assert!(fake.calls.borrow().is_empty());
    }
}

/// The arguments as a program would receive them.
fn argv(parameters: &str) -> Vec<String> {
    let line = wide(&format!("net.exe {parameters}"));
    let mut count = 0;
    // SAFETY: the line is NUL-terminated; the array has `count` entries and is leaked.
    unsafe {
        let arguments = CommandLineToArgvW(PCWSTR(line.as_ptr()), &mut count);
        (1..count as usize)
            .map(|i| (*arguments.add(i)).to_string().expect("utf16"))
            .collect()
    }
}

#[test]
fn names_with_spaces_and_unicode_arrive_whole() {
    let group = "Benutzer des Leistungsprotokolls";
    for name in [r"PC\John Smith", r"AzureAD\Trần Văn A", r"PC\a&b|c %PATH%"] {
        let parameters = command::parameters(group, name, AccessChange::Remove).expect("quoted");
        assert_eq!(argv(&parameters), ["localgroup", group, name, "/delete"]);
    }
}

#[test]
fn membership_and_names_are_readable_without_rights() {
    // Only reads. Nothing about the account is printed.
    read().expect("membership");
    let request = query::request().expect("names");
    assert!(!request.group.is_empty() && !request.account.is_empty());
    assert!(request.system_directory.ends_with("32"));
}

#[test]
fn an_unsupported_account_or_a_redirected_launch_starts_nothing() {
    let unsupported = Request {
        supported: false,
        ..request("u")
    };
    let redirected = Request {
        redirected: true,
        ..request("u")
    };
    for request in [unsupported, redirected] {
        for change in [AccessChange::Add, AccessChange::Remove] {
            let fake = Fake::new(Ok(0));
            let outcome = apply(change, &request, &fake, || Ok(true));
            assert_eq!(outcome, Outcome::Failed);
            assert!(fake.calls.borrow().is_empty());
        }
    }
}

#[test]
fn the_owner_window_reaches_the_launch() {
    let fake = Fake::new(Ok(0));
    let owned = Request {
        owner: Some(42),
        ..request("u")
    };
    apply(AccessChange::Add, &owned, &fake, || Ok(true));
    assert_eq!(*fake.owners.borrow(), [Some(42)]);
}

#[test]
fn long_names_entra_accounts_and_unquotable_names_are_unsupported() {
    let ok =
        |authority, name: &str| query::is_supported(authority, name, "Performance Log Users", name);
    let local = (5, 21);
    assert!(ok(local, "twenty characters ok"));
    assert!(!ok(local, "twenty-one characters"));
    assert!(ok(local, "Trần Thị Ánh Nguyệt"));
    assert!(!ok((12, 1), "short"));
    assert!(!ok(local, "a\"b"));
}

/// A key of the test's own under `HKCU\Software`, deleted on drop.
struct TestRoot {
    path: Vec<u16>,
    key: HKEY,
}

impl TestRoot {
    fn new(tag: &str) -> Self {
        let path = wide(&format!(
            r"Software\TinyToys-test-{tag}-{}",
            std::process::id()
        ));
        let mut key = HKEY::default();
        // SAFETY: a NUL-terminated name and a valid out pointer.
        unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), &mut key) }
            .ok()
            .expect("creates");
        Self { path, key }
    }

    fn add(&self, subkey: &str) {
        let subkey = wide(subkey);
        let mut key = HKEY::default();
        // SAFETY: as in `new`; the new key is closed at once.
        unsafe {
            RegCreateKeyW(self.key, PCWSTR(subkey.as_ptr()), &mut key)
                .ok()
                .expect("creates");
            let _ = RegCloseKey(key);
        }
    }
}

impl Drop for TestRoot {
    fn drop(&mut self) {
        // SAFETY: only this test's own key, by the name it was created with.
        unsafe {
            let _ = RegCloseKey(self.key);
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(self.path.as_ptr()));
        }
    }
}

#[test]
fn a_per_user_override_of_the_launch_is_found() {
    for (tag, subkey) in [
        ("verb", r"Software\Classes\exefile\shell\runas"),
        ("command", r"Software\Classes\exefile\shell\runas\command"),
        ("class", r"Software\Classes\.exe"),
    ] {
        let root = TestRoot::new(tag);
        root.add(r"Software\Classes\exefile\shell\open");
        assert!(!redirect::is_present(root.key), "{tag}");
        root.add(subkey);
        assert!(redirect::is_present(root.key), "{tag}");
    }
}

#[test]
fn a_packaged_app_changes_no_account() {
    assert!(!supported(true, true));
    assert!(supported(true, false));
    assert!(!supported(false, false));
}
