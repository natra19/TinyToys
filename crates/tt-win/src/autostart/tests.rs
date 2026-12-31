use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteKeyW, RegDeleteTreeW};
use windows::core::{PCWSTR, w};

use super::*;
use crate::handle::wide;

/// A throwaway key, deleted on drop, also when the test fails.
struct TestKey(String);

impl Drop for TestKey {
    fn drop(&mut self) {
        let subkey = wide(&self.0);
        // SAFETY: NUL-terminated names of keys only this test uses; the parent
        // is deleted only if it is empty.
        unsafe {
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()));
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, w!(r"Software\TinyToysTest"));
        }
    }
}

#[test]
fn sets_reads_and_removes_the_entry() {
    let key = TestKey(format!(r"Software\TinyToysTest\Run-{}", std::process::id()));
    let entry = Autostart::in_key(&key.0, "TinyToys");
    assert_eq!(entry.get().expect("missing key"), None);
    entry.remove().expect("removing nothing");
    let command = r#""C:\Tiếng Việt\tinytoys.exe" --startup"#;
    entry.set(command).expect("set");
    assert_eq!(entry.get().expect("get").as_deref(), Some(command));
    entry.remove().expect("remove");
    assert_eq!(entry.get().expect("removed"), None);
}
