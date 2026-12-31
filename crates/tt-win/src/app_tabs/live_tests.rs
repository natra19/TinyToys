//! Ignored hidden-desktop integration test measuring real Chrome and Edge tab reading
//! and switching in isolation (never touches the user's own browser windows or profiles).
//!
//! Run in release mode:
//! `cargo test --offline --release -p tt-win --features test-support --lib app_tabs::live_tests -- --ignored --nocapture`

use std::fs::{self, File};
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HWND, LPARAM, SetHandleInformation, WAIT_OBJECT_0,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, EnumDesktopWindows, GetThreadDesktop, GetUserObjectInformationW,
    UOI_NAME,
};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessW, GetCurrentThreadId, GetExitCodeProcess, OpenProcess,
    PROCESS_INFORMATION, PROCESS_QUERY_LIMITED_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
    STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

use super::{read, select, supports, uia};
use crate::handle::{OwnedHandle, wide};

const DESKTOP_PREFIX: &str = "tt-tabs-live-";
const GENERIC_ALL: u32 = 0x1000_0000;
const CHILD_LIMIT_MS: u32 = 240_000;

const CHROME_PATH: &str = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
const EDGE_PATH: &str = r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe";

#[test]
#[ignore = "launches isolated Chrome and Edge on a hidden desktop to measure tab read/select"]
fn measure_chrome_and_edge_on_hidden_desktop() {
    if !on_isolated_hidden_desktop(
        "app_tabs::live_tests::measure_chrome_and_edge_on_hidden_desktop",
    ) {
        return;
    }

    let mut tested_any = false;
    for (label, path) in [("Chrome", CHROME_PATH), ("Edge", EDGE_PATH)] {
        let exe = Path::new(path);
        if !exe.exists() {
            println!("SKIP {label}: executable not found at {path}");
            continue;
        }
        assert!(supports(path), "{label} must be supported");
        tested_any = true;
        measure_browser(label, exe);
    }
    assert!(tested_any, "neither Chrome nor Edge is installed");
}

fn measure_browser(label: &str, exe: &Path) {
    println!("\n=== {label} (release hidden-desktop measurements) ===");
    for &count in &[1usize, 10, 50] {
        let run = BrowserRun::launch(exe, label, count);
        let hwnd_val = run.hwnd.0 as isize;

        // Cold read (first UIA touch on this freshly started browser instance).
        let t0 = Instant::now();
        let cold_tabs = read(hwnd_val, Duration::from_secs(10));
        let cold_ms = t0.elapsed().as_secs_f64() * 1000.0;

        // Warm reads (5 runs).
        let mut warm_ms = Vec::with_capacity(5);
        let mut last_tabs = cold_tabs.clone();
        for _ in 0..5 {
            let t = Instant::now();
            last_tabs = read(hwnd_val, Duration::from_secs(5));
            warm_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let warm_med = median(warm_ms);

        let visited = uia::read_window_visited(hwnd_val);

        if count < 2 {
            assert!(
                cold_tabs.is_empty() && last_tabs.is_empty(),
                "{label} 1-tab window must return empty Tabs"
            );
            println!(
                "  {label} {count} tab: count=0 (expected <2 suppressed) visited={visited} cold={cold_ms:.1}ms warm_med={warm_med:.1}ms"
            );
            continue;
        }

        assert_eq!(
            last_tabs.len(),
            count,
            "{label} expected {count} tabs, got {}",
            last_tabs.len()
        );
        assert!(
            !last_tabs.truncated,
            "{label} {count} tabs should not be truncated"
        );

        let target = last_tabs
            .items
            .iter()
            .find(|t| !t.active)
            .expect("at least one inactive tab")
            .clone();

        let ts = Instant::now();
        let ok = select(hwnd_val, &target, Duration::from_secs(5));
        let select_ms = ts.elapsed().as_secs_f64() * 1000.0;
        assert!(ok, "{label} {count} tabs: select returned false");

        let switched = wait_for_active(hwnd_val, &target.title, Duration::from_secs(2));
        assert!(
            switched,
            "{label} {count} tabs: target tab did not become active after select"
        );

        // Second select to a different inactive tab to measure warm select as well.
        let after_first = read(hwnd_val, Duration::from_secs(5));
        let target2 = after_first
            .items
            .iter()
            .rev()
            .find(|t| !t.active)
            .expect("second inactive tab")
            .clone();
        let ts2 = Instant::now();
        let ok2 = select(hwnd_val, &target2, Duration::from_secs(5));
        let select2_ms = ts2.elapsed().as_secs_f64() * 1000.0;
        assert!(ok2, "{label} {count} tabs: second select returned false");
        assert!(
            wait_for_active(hwnd_val, &target2.title, Duration::from_secs(2)),
            "{label} {count} tabs: second target tab did not become active"
        );

        println!(
            "  {label} {count} tabs: found={} truncated={} visited={visited} cold={cold_ms:.1}ms warm_med={warm_med:.1}ms select1={select_ms:.1}ms select2={select2_ms:.1}ms",
            last_tabs.len(),
            last_tabs.truncated
        );
    }
}

fn wait_for_active(hwnd: isize, expected_title: &str, limit: Duration) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        let tabs = read(hwnd, Duration::from_secs(3));
        if tabs
            .items
            .iter()
            .any(|t| t.active && t.title == expected_title)
        {
            return true;
        }
        thread::sleep(Duration::from_millis(25));
    }
    false
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    values[values.len() / 2]
}

struct BrowserRun {
    hwnd: HWND,
    job: OwnedHandle,
    process: OwnedHandle,
    temp_dir: PathBuf,
}

impl BrowserRun {
    fn launch(exe: &Path, label: &str, tab_count: usize) -> Self {
        static SEQ: AtomicU32 = AtomicU32::new(0);
        let id = SEQ.fetch_add(1, Ordering::SeqCst);
        let temp_dir = std::env::temp_dir().join(format!(
            "tt-app-tabs-{}-{}-{id}",
            label.to_ascii_lowercase(),
            std::process::id()
        ));
        let profile_dir = temp_dir.join("profile");
        let pages_dir = temp_dir.join("pages");
        fs::create_dir_all(&profile_dir).expect("create temp profile dir");
        fs::create_dir_all(&pages_dir).expect("create temp pages dir");

        let mut urls = Vec::with_capacity(tab_count);
        for i in 1..=tab_count {
            let file = pages_dir.join(format!("tab-{i:03}.html"));
            let html = format!(
                "<!doctype html><html><head><title>TT-Tab-{i:03}</title></head><body>Tab {i}</body></html>"
            );
            fs::write(&file, html).expect("write local test page");
            let url = format!("file:///{}", file.to_string_lossy().replace('\\', "/"));
            urls.push(url);
        }

        let mut cmd = format!(
            "\"{}\" --user-data-dir=\"{}\" --no-first-run --no-default-browser-check \
             --disable-sync --disable-extensions --disable-background-networking \
             --disable-default-apps --disable-component-update \
             --window-size=1280,800 --window-position=20,20",
            exe.display(),
            profile_dir.display()
        );
        for url in &urls {
            cmd.push(' ');
            cmd.push('"');
            cmd.push_str(url);
            cmd.push('"');
        }

        let desktop = desktop_name().expect("current hidden desktop name");
        assert!(
            desktop.starts_with(DESKTOP_PREFIX),
            "refusing to spawn browser outside hidden desktop"
        );

        let job = kill_on_close_job().expect("browser job object");
        let process = spawn_in_job(&desktop, &cmd, &job).expect("spawn browser on hidden desktop");

        // Wait for our job's browser window without calling UIA beforehand.
        let hwnd = wait_for_job_window(&job, Duration::from_secs(20))
            .expect("browser top-level window on hidden desktop");
        let settle = match tab_count {
            0..=1 => Duration::from_millis(1500),
            2..=15 => Duration::from_millis(2500),
            _ => Duration::from_millis(5000),
        };
        thread::sleep(settle);

        Self {
            hwnd,
            job,
            process,
            temp_dir,
        }
    }
}

impl Drop for BrowserRun {
    fn drop(&mut self) {
        // SAFETY: terminates only the browser processes belonging to this test's job.
        unsafe {
            let _ = TerminateJobObject(self.job.0, 1);
            let _ = WaitForSingleObject(self.process.0, 5_000);
        }
        for _ in 0..25 {
            if fs::remove_dir_all(&self.temp_dir).is_ok() || !self.temp_dir.exists() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn wait_for_job_window(job: &OwnedHandle, limit: Duration) -> Option<HWND> {
    let start = Instant::now();
    while start.elapsed() < limit {
        if let Some(hwnd) = find_job_window(job) {
            return Some(hwnd);
        }
        thread::sleep(Duration::from_millis(100));
    }
    None
}

fn find_job_window(job: &OwnedHandle) -> Option<HWND> {
    struct Search {
        job: HANDLE,
        found: Option<HWND>,
    }
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to `Search` on the caller's stack for the duration of `EnumDesktopWindows`.
        let search = unsafe { &mut *(lparam.0 as *mut Search) };
        // SAFETY: inspecting window visibility, owner PID, and title on our hidden desktop.
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == 0 || !pid_in_job(pid, search.job) {
                return BOOL(1);
            }
            let title_len = GetWindowTextLengthW(hwnd);
            if title_len <= 0 {
                return BOOL(1);
            }
            let mut buf = vec![0u16; (title_len + 1) as usize];
            let got = GetWindowTextW(hwnd, &mut buf);
            let title = String::from_utf16_lossy(&buf[..got.max(0) as usize]);
            if title.contains("TT-Tab-") {
                search.found = Some(hwnd);
                return BOOL(0);
            }
        }
        BOOL(1)
    }

    // SAFETY: enumerates windows strictly on this thread's hidden desktop.
    let desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.ok()?;
    let mut search = Search {
        job: job.0,
        found: None,
    };
    // SAFETY: callback and `Search` live until `EnumDesktopWindows` returns.
    let _ = unsafe {
        EnumDesktopWindows(
            Some(desktop),
            Some(enum_proc),
            LPARAM((&raw mut search) as isize),
        )
    };
    search.found
}

fn pid_in_job(pid: u32, job: HANDLE) -> bool {
    // SAFETY: opens process with limited query rights and closes handle on drop.
    let Ok(proc_handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) })
    else {
        return false;
    };
    let proc_handle = OwnedHandle(proc_handle);
    let mut inside = BOOL(0);
    // SAFETY: both handles are valid and `inside` is a valid out pointer.
    unsafe { IsProcessInJob(proc_handle.0, Some(job), &mut inside) }.is_ok() && inside.as_bool()
}

fn kill_on_close_job() -> windows::core::Result<OwnedHandle> {
    // SAFETY: struct size and class match.
    unsafe {
        let job = OwnedHandle(CreateJobObjectW(None, None)?);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )?;
        Ok(job)
    }
}

fn spawn_in_job(
    desktop: &str,
    command: &str,
    job: &OwnedHandle,
) -> windows::core::Result<OwnedHandle> {
    let mut desktop_w = wide(desktop);
    let mut cmd_w = wide(command);
    // SAFETY: NUL-terminated strings outlive `CreateProcessW`; process joins job before resuming.
    unsafe {
        let si = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop_w.as_mut_ptr()),
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        CreateProcessW(
            None,
            Some(PWSTR(cmd_w.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_SUSPENDED,
            None,
            None,
            &si,
            &mut pi,
        )?;
        if let Err(err) = AssignProcessToJobObject(job.0, pi.hProcess) {
            let _ = TerminateProcess(pi.hProcess, 1);
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);
            return Err(err);
        }
        ResumeThread(pi.hThread);
        let _ = CloseHandle(pi.hThread);
        Ok(OwnedHandle(pi.hProcess))
    }
}

fn desktop_name() -> windows::core::Result<String> {
    let mut name = [0u16; 256];
    let mut len = 0u32;
    // SAFETY: valid buffer with its byte size.
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId())?;
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            Some(&mut len),
        )?;
    }
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    Ok(String::from_utf16_lossy(&name[..end]))
}

fn on_isolated_hidden_desktop(test_name: &str) -> bool {
    let current = desktop_name().expect("current desktop name");
    if current.starts_with(DESKTOP_PREFIX) {
        return true;
    }
    let (code, output) = run_test_child(test_name).expect("hidden desktop child");
    println!("{output}");
    assert_eq!(code, 0, "`{test_name}` failed on hidden desktop");
    false
}

fn run_test_child(test_name: &str) -> std::io::Result<(u32, String)> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::SeqCst);
    let desktop = format!("{DESKTOP_PREFIX}{}-{next}", std::process::id());
    let log = tempfile::NamedTempFile::new()?;
    let out = log.reopen()?;
    let exe = std::env::current_exe()?;
    let command = format!(
        "\"{}\" --exact {test_name} --ignored --nocapture",
        exe.display()
    );
    let code = spawn_hidden_child(&desktop, &command, &out)?;
    let mut output = String::new();
    File::open(log.path())?.read_to_string(&mut output)?;
    Ok((code, output))
}

fn spawn_hidden_child(desktop: &str, command: &str, out: &File) -> windows::core::Result<u32> {
    let mut desktop_w = wide(desktop);
    let mut command_w = wide(command);
    let out_handle = HANDLE(out.as_raw_handle());
    // SAFETY: NUL-terminated strings; desktop is never switched to and all handles are closed.
    unsafe {
        SetHandleInformation(out_handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
        let created = CreateDesktopW(
            PCWSTR(desktop_w.as_ptr()),
            None,
            None,
            Default::default(),
            GENERIC_ALL,
            None,
        )?;
        let job = kill_on_close_job()?;
        let si = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop_w.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdOutput: out_handle,
            hStdError: out_handle,
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        CreateProcessW(
            None,
            Some(PWSTR(command_w.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_SUSPENDED,
            None,
            None,
            &si,
            &mut pi,
        )?;
        if let Err(err) = AssignProcessToJobObject(job.0, pi.hProcess) {
            let _ = TerminateProcess(pi.hProcess, 1);
            let _ = CloseHandle(pi.hThread);
            let _ = CloseHandle(pi.hProcess);
            let _ = CloseDesktop(created);
            return Err(err);
        }
        ResumeThread(pi.hThread);
        let ended = WaitForSingleObject(pi.hProcess, CHILD_LIMIT_MS) == WAIT_OBJECT_0;
        if !ended {
            let _ = TerminateJobObject(job.0, 1);
            let _ = WaitForSingleObject(pi.hProcess, 5_000);
        }
        let mut code = 1u32;
        GetExitCodeProcess(pi.hProcess, &mut code)?;
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
        drop(job);
        let _ = CloseDesktop(created);
        Ok(if ended { code } else { 1 })
    }
}
