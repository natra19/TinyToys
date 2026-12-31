use std::cell::RefCell;

use super::*;

struct FakeRunner {
    outcome: RunOutcome,
    calls: RefCell<Vec<(String, String, String)>>,
}

impl FakeRunner {
    fn new(outcome: RunOutcome) -> Self {
        Self {
            outcome,
            calls: RefCell::default(),
        }
    }
}

impl FodRunner for FakeRunner {
    fn run(
        &self,
        program: &str,
        parameters: &str,
        directory: &str,
        _cancel: &Cancel,
    ) -> RunOutcome {
        self.calls.borrow_mut().push((
            program.to_owned(),
            parameters.to_owned(),
            directory.to_owned(),
        ));
        match self.outcome {
            RunOutcome::Exit(c) => RunOutcome::Exit(c),
            RunOutcome::UserCancelled => RunOutcome::UserCancelled,
            RunOutcome::Cancelled => RunOutcome::Cancelled,
            RunOutcome::LaunchFailed => RunOutcome::LaunchFailed,
        }
    }
}

fn env() -> Env {
    Env {
        system_dir: r"C:\Windows\System32".to_owned(),
        packaged: false,
        redirected: false,
    }
}

#[test]
fn runs_the_exact_fixed_dism_command_from_system32() {
    let runner = FakeRunner::new(RunOutcome::Exit(0));
    let result = install_with("ja-JP", &Cancel::new(), &env(), &runner, |_| true);
    assert_eq!(result, Ok(()));
    assert_eq!(
        *runner.calls.borrow(),
        [(
            r"C:\Windows\System32\dism.exe".to_owned(),
            "/Online /Add-Capability /CapabilityName:Language.OCR~~~ja-JP~0.0.1.0 /NoRestart /Quiet"
                .to_owned(),
            r"C:\Windows\System32".to_owned(),
        )]
    );
}

#[test]
fn resolves_chinese_aliases_to_the_known_fod_capability() {
    let runner = FakeRunner::new(RunOutcome::Exit(0));
    assert_eq!(
        install_with("zh-Hans-CN", &Cancel::new(), &env(), &runner, |_| true),
        Ok(())
    );
    assert_eq!(
        runner.calls.borrow()[0].1,
        "/Online /Add-Capability /CapabilityName:Language.OCR~~~zh-CN~0.0.1.0 /NoRestart /Quiet"
    );
}

#[test]
fn rejects_unknown_tags_packaged_apps_and_registry_redirects_before_launch() {
    let runner = FakeRunner::new(RunOutcome::Exit(0));
    for bad in ["vi-VN", "en-US & calc.exe", "", "xx-XX"] {
        assert_eq!(
            install_with(bad, &Cancel::new(), &env(), &runner, |_| false),
            Err(FodError::UnknownLanguage)
        );
    }
    let packaged = Env {
        packaged: true,
        ..env()
    };
    assert_eq!(
        install_with("ja-JP", &Cancel::new(), &packaged, &runner, |_| false),
        Err(FodError::Packaged)
    );
    let redirected = Env {
        redirected: true,
        ..env()
    };
    assert_eq!(
        install_with("ja-JP", &Cancel::new(), &redirected, &runner, |_| false),
        Err(FodError::Redirected)
    );
    assert!(runner.calls.borrow().is_empty(), "nothing was launched");
}

#[test]
fn classifies_every_dism_and_uac_outcome() {
    let cases = [
        (
            RunOutcome::UserCancelled,
            false,
            Err(FodError::UserCancelled),
        ),
        (RunOutcome::Cancelled, false, Err(FodError::Cancelled)),
        (RunOutcome::LaunchFailed, false, Err(FodError::Launch)),
        (RunOutcome::Exit(REBOOT_REQUIRED), true, Ok(())),
        (
            RunOutcome::Exit(REBOOT_REQUIRED),
            false,
            Err(FodError::RebootRequired),
        ),
        (
            RunOutcome::Exit(WSUS_BLOCKED),
            false,
            Err(FodError::BlockedByPolicy),
        ),
        (
            RunOutcome::Exit(DOWNLOAD_FAILED),
            false,
            Err(FodError::Offline),
        ),
        (
            RunOutcome::Exit(WU_NAME_NOT_RESOLVED),
            false,
            Err(FodError::Offline),
        ),
        (
            RunOutcome::Exit(SOURCE_MISSING),
            false,
            Err(FodError::SourceMissing),
        ),
        (RunOutcome::Exit(DISK_FULL), false, Err(FodError::DiskFull)),
        (
            RunOutcome::Exit(ACCESS_DENIED),
            false,
            Err(FodError::AccessDenied),
        ),
        (
            RunOutcome::Exit(0x1234),
            false,
            Err(FodError::Failed(0x1234)),
        ),
    ];
    for (outcome, present, expected) in cases {
        let runner = FakeRunner::new(outcome);
        let got = install_with("de-DE", &Cancel::new(), &env(), &runner, |_| present);
        assert_eq!(got, expected);
    }
}
