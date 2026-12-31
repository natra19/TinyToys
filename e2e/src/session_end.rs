//! Tells the app that the Windows session is ending, without ending it.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

use tt_win::test_support::ChildProcess;

use crate::{App, window_report};

/// The app's hidden window for system messages.
const SYSTEM_CLASS: &str = "TinyToys_System";
const WM_ENDSESSION: u32 = 0x16;

/// Sends `WM_ENDSESSION` to the app's own window when told to. Started beforehand, so that
/// the message follows the last action at once.
pub struct EndSession {
    process: ChildProcess,
}

impl EndSession {
    pub fn prepare(app: &App) -> Self {
        let mut window = None;
        let _ = winsafe::EnumWindows(|w| {
            if w.GetWindowThreadProcessId().1 == app.pid()
                && w.GetClassName().is_ok_and(|c| c == SYSTEM_CLASS)
            {
                window = Some(w.ptr() as isize);
            }
            true
        });
        let window = window.unwrap_or_else(|| panic!("{:?}", window_report(app.pid())));
        let script = format!(
            "Add-Type -Name U -Namespace T -MemberDefinition '[DllImport(\"user32.dll\")] \
             public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);'; \
             'ready'; $null = [Console]::In.ReadLine(); \
             $null = [T.U]::SendMessageW([IntPtr]{window}, {WM_ENDSESSION}, [IntPtr]1, [IntPtr]0)"
        );
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut process = ChildProcess::spawn(&mut command).expect("powershell");
        let mut line = String::new();
        BufReader::new(process.stdout().expect("piped"))
            .read_line(&mut line)
            .expect("ready");
        assert_eq!(line.trim(), "ready");
        Self { process }
    }

    pub fn send(&mut self) {
        let mut input = self.process.stdin().expect("piped");
        writeln!(input, "go").expect("go");
    }
}
