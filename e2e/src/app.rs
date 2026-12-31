//! One run of the built program with its own data folder.

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use tt_win::test_support::{ChildProcess, screenshot};

use crate::shots::may_photograph;
use crate::{TIMEOUT, Window, evidence_dir, wait_for, wait_until, windows_of};

const EXE_VARIABLE: &str = "TINYTOYS_E2E_EXE";
const DATA_VARIABLE: &str = "TINYTOYS_DATA_DIR";
/// Window class of Slint's tray icon owner (i-slint-core 1.19.1).
const TRAY_CLASS: &str = "SlintSystemTrayWindow";
/// Window class of winit's invisible helper window, not worth a screenshot.
const EVENT_CLASS: &str = "Winit Thread Event Target";
/// Title of the settings window.
const SETTINGS_TITLE: &str = "TinyToys";
/// The program's file name, which a TinyToys of the person's own has too.
const PROGRAM: &str = "tinytoys.exe";
/// Longest a failing test waits for the pictures of its windows.
const PICTURE_WAIT: Duration = Duration::from_secs(5);

/// The processes this test run has started.
static STARTED: Mutex<Vec<u32>> = Mutex::new(Vec::new());
/// A program built next to the running test, for example `tinytoys.exe` or
/// `examples/gallery.exe`.
pub fn built_exe(name: &str) -> PathBuf {
    let test = std::env::current_exe().expect("test executable");
    // <target>/<profile>/deps/<test>.exe
    let profile = test.ancestors().nth(2).expect("target folder");
    let exe = profile.join(name);
    assert!(
        exe.is_file(),
        "{} is missing: run e2e/run.ps1, which builds it first",
        exe.display()
    );
    exe
}

struct Running {
    process: ChildProcess,
    /// Disconnects when the process has closed its output, so when it ended.
    ended: Receiver<()>,
}

impl Running {
    fn spawn(command: &mut Command) -> Self {
        let mut process = ChildProcess::spawn(command.stdout(Stdio::piped())).expect("start");
        let mut output = process.stdout().expect("piped output");
        let (sender, ended) = mpsc::channel();
        thread::spawn(move || {
            let _sender: mpsc::Sender<()> = sender;
            let _ = output.read_to_end(&mut Vec::new());
        });
        Self { process, ended }
    }

    fn has_ended(&self) -> bool {
        matches!(self.ended.try_recv(), Err(mpsc::TryRecvError::Disconnected))
    }
}

/// The app under test. Dropping it kills the process, then fails the test if the log holds a
/// panic or an error.
pub struct App {
    exe: PathBuf,
    data: tempfile::TempDir,
    running: Option<Running>,
    scenario: &'static str,
    /// Off for scenarios whose windows may show the user's own content.
    screenshots: bool,
    /// Extra environment variables of every start.
    variables: Vec<(&'static str, String)>,
}

impl App {
    /// Writes `settings` as `settings.toml` into a new data folder and starts the app.
    pub fn launch(scenario: &'static str, settings: &str) -> Self {
        Self::launch_prepared(scenario, settings, |_| {})
    }

    /// [`Self::launch`] after `prepare` has put files into the data folder.
    pub fn launch_prepared(
        scenario: &'static str,
        settings: &str,
        prepare: impl FnOnce(&Path),
    ) -> Self {
        Self::launch_with(scenario, settings, Vec::new(), prepare)
    }

    /// [`Self::launch`] with extra environment variables.
    pub fn launch_with_variables(
        scenario: &'static str,
        settings: &str,
        variables: Vec<(&'static str, String)>,
    ) -> Self {
        Self::launch_with(scenario, settings, variables, |_| {})
    }

    /// [`Self::launch_prepared`] with extra environment variables.
    pub fn launch_with(
        scenario: &'static str,
        settings: &str,
        variables: Vec<(&'static str, String)>,
        prepare: impl FnOnce(&Path),
    ) -> Self {
        let exe = std::env::var_os(EXE_VARIABLE).map_or_else(|| built_exe(PROGRAM), PathBuf::from);
        assert!(exe.is_file(), "{EXE_VARIABLE} does not name a file");
        refuse_beside_another();
        let data = tempfile::tempdir().expect("data folder");
        fs::write(data.path().join("settings.toml"), settings).expect("settings");
        prepare(data.path());
        let mut app = Self {
            exe,
            data,
            running: None,
            scenario,
            screenshots: true,
            variables,
        };
        app.start();
        app
    }

    /// Replaces the extra variables, for the next start.
    pub fn set_variables(&mut self, variables: Vec<(&'static str, String)>) {
        self.variables = variables;
    }

    /// No screenshot on failure, whatever the windows show.
    pub fn without_screenshots(mut self) -> Self {
        self.screenshots = false;
        self
    }

    pub fn data_dir(&self) -> &Path {
        self.data.path()
    }

    pub fn settings_text(&self) -> String {
        fs::read_to_string(self.data.path().join("settings.toml")).unwrap_or_default()
    }

    /// The saved settings; empty while the file is missing or half written.
    pub fn settings(&self) -> toml::Table {
        self.settings_text().parse().unwrap_or_default()
    }

    /// Everything the app logged and printed to its error output.
    pub fn log(&self) -> String {
        let mut files: Vec<PathBuf> = fs::read_dir(self.data.path().join("logs"))
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        files.sort();
        files.push(self.stderr_file());
        files
            .iter()
            .filter_map(|file| fs::read_to_string(file).ok())
            .collect()
    }

    pub fn pid(&self) -> u32 {
        self.running
            .as_ref()
            .expect("the app is not running")
            .process
            .pid()
    }

    pub fn has_ended(&self) -> bool {
        self.running.as_ref().is_none_or(Running::has_ended)
    }

    fn stderr_file(&self) -> PathBuf {
        self.data.path().join("stderr.log")
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.exe);
        command
            // as at sign-in, so that no window opens by itself
            .arg("--startup")
            .env(DATA_VARIABLE, self.data.path())
            .envs(self.variables.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::null());
        command
    }

    /// Ready once the tray icon's window exists, which the app creates after its hotkeys.
    fn start(&mut self) {
        let errors = File::options()
            .create(true)
            .append(true)
            .open(self.stderr_file())
            .expect("stderr file");
        let running = Running::spawn(self.command().stderr(errors));
        let pid = running.process.pid();
        started().push(pid);
        self.running = Some(running);
        wait_until("the app to be ready", || {
            assert!(!self.has_ended(), "the app ended at start:\n{}", self.log());
            has_tray_window(pid)
        });
    }

    pub fn has_tray_icon(&self) -> bool {
        has_tray_window(self.pid())
    }

    pub fn settings_window(&self) -> Option<Window> {
        windows_of(self.pid())
            .into_iter()
            .find(|window| window.title() == SETTINGS_TITLE)
    }

    /// Starts the program a second time, which must hand over and exit with code 0.
    pub fn launch_again(&self) {
        let mut second = self
            .command()
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("second start");
        let start = Instant::now();
        let status = loop {
            if let Some(status) = second.try_wait().expect("second start") {
                break status;
            }
            if start.elapsed() > TIMEOUT {
                let _ = second.kill();
                let _ = second.wait();
                panic!("the second start did not exit");
            }
            thread::sleep(Duration::from_millis(50));
        };
        assert!(status.success(), "second start: {status}");
    }

    pub fn open_settings(&self) -> Window {
        self.launch_again();
        wait_for("the settings window", || self.settings_window())
    }

    /// Ends exactly this process and waits until it is gone.
    pub fn kill(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        let Running { process, ended } = running;
        drop(process);
        wait_until("the app to be gone", || {
            matches!(ended.try_recv(), Err(mpsc::TryRecvError::Disconnected))
        });
    }

    /// Waits for an app that was asked to quit.
    #[track_caller]
    pub fn wait_ended(&mut self) {
        wait_until("the app to quit", || self.has_ended());
        self.running = None;
    }

    /// Starts again after [`Self::kill`] or [`Self::wait_ended`].
    pub fn start_again(&mut self) {
        self.start();
    }

    /// Kills the app and starts it again on the same data folder.
    pub fn restart(&mut self) {
        self.kill();
        self.start();
    }

    fn problems(&self) -> Vec<String> {
        self.log()
            .lines()
            .filter(|line| line.contains(" ERROR ") || line.contains("panicked"))
            .map(str::to_owned)
            .collect()
    }

    /// The app's log, and screenshots of the windows that show only its own content. The
    /// pictures are taken aside and given up after a while: an app that does not answer must
    /// still be ended, which takes its overlays off the screen.
    fn save_evidence(&self) {
        let folder = evidence_dir();
        if fs::create_dir_all(&folder).is_err() {
            return;
        }
        let _ = fs::write(folder.join(format!("{}.log", self.scenario)), self.log());
        eprintln!("evidence: {}", folder.display());
        if !self.screenshots || self.has_ended() {
            return;
        }
        let (pid, scenario) = (self.pid(), self.scenario);
        let (done, taken) = mpsc::channel();
        // never joined: one that hangs ends with the test process
        thread::spawn(move || {
            photograph(pid, &folder, scenario);
            let _ = done.send(());
        });
        if taken.recv_timeout(PICTURE_WAIT).is_err() {
            eprintln!("not every screenshot was taken");
        }
    }
}

fn photograph(pid: u32, folder: &Path, scenario: &str) {
    let shown = windows_of(pid);
    let ours = shown
        .iter()
        .filter(|w| w.class() != EVENT_CLASS && may_photograph(&w.title()));
    for (at, window) in ours.enumerate() {
        let file = folder.join(format!("{scenario}-{at}.png"));
        if let Err(error) = screenshot(window.handle(), &file) {
            eprintln!("no screenshot: {error}");
        }
    }
}

fn started() -> std::sync::MutexGuard<'static, Vec<u32>> {
    STARTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Stops the test while a TinyToys runs that it did not start: the tray menu and the default
/// hotkeys would be that one's too. It is never ended here.
#[track_caller]
fn refuse_beside_another() {
    let mut processes =
        winsafe::HPROCESSLIST::CreateToolhelp32Snapshot(winsafe::co::TH32CS::SNAPPROCESS, None)
            .expect("the list of processes");
    let ours = started().clone();
    let other = processes
        .iter_processes()
        .map(|entry| entry.expect("a process"))
        .find(|entry| {
            entry.szExeFile().eq_ignore_ascii_case(PROGRAM) && !ours.contains(&entry.th32ProcessID)
        })
        .map(|entry| entry.th32ProcessID);
    assert!(
        other.is_none(),
        "a TinyToys that this test did not start is running (process {}): quit it from its \
         tray icon first, then run the tests again. The harness does not end it.",
        other.unwrap_or_default()
    );
}

/// True once the process has the hidden window behind Slint's tray icon. UI Automation does not
/// list hidden windows, so they are enumerated here.
pub(crate) fn has_tray_window(pid: u32) -> bool {
    let mut found = false;
    let _ = winsafe::EnumWindows(|window| {
        found = window.GetWindowThreadProcessId().1 == pid
            && window.GetClassName().is_ok_and(|class| class == TRAY_CLASS);
        !found
    });
    found
}

impl Drop for App {
    fn drop(&mut self) {
        let failed = thread::panicking();
        let problems = self.problems();
        if failed || !problems.is_empty() {
            self.save_evidence();
        }
        if failed {
            // ended before the data folder goes, which takes the videos and pictures with
            // it; a running app would hold some of them open. No panic in a panic.
            if let Some(Running { process, ended }) = self.running.take() {
                drop(process);
                let _ = ended.recv_timeout(TIMEOUT);
            }
        } else {
            self.kill();
            assert!(
                problems.is_empty(),
                "errors in the app log:\n{}",
                problems.join("\n")
            );
        }
    }
}
