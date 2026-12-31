# e2e

Drives the built app on the real desktop: UI Automation (Slint's AccessKit ids) reads and
operates the windows, `SendInput` presses keys and clicks. No `unsafe`; helpers come from
`tt_win::test_support`.

## Run

```powershell
./e2e/run.ps1            # builds the app, the gallery and the fake process, runs everything
./e2e/run.ps1 sh05       # only scenarios whose name contains sh05
```

Plain `cargo test -p e2e -- --ignored --test-threads=1` does **not** rebuild the app: build it
first (`cargo build -p tinytoys; cargo build -p tt-ui --example gallery;
cargo build -p tt-win --features test-support --bin tt-fake-process`).

- Needs an unlocked desktop. Do not touch keyboard or mouse: the run waits until the
  machine has been idle for 60 s (up to 15 minutes).
- A scenario that cannot run prints `SKIPPED: <id>: <reason>`. `run.ps1` lists them and exits
  with code 2; cargo alone reports them as passed. A skip is not a pass.
- `dpi.manifest` makes the test binary per-monitor DPI aware, as the app is; without it, places
  and clicks on a monitor with another scale are off.
- Test hotkeys are Ctrl+Alt+Shift+F-keys. Default Win hotkeys cannot be pressed (the test machine swallows Win): HK-01 checks that they can be
  registered, pressing them is a manual check.

| Variable | Meaning |
|---|---|
| `TINYTOYS_E2E_EXE` | app to test instead of the one in the target folder |
| `TINYTOYS_E2E_EVIDENCE` | evidence folder instead of `target\e2e-evidence\<date>` |
| `TINYTOYS_E2E_HISTORY` | also run the scenarios that add clipboard history entries (AP-11, AP-14, AP-20, CP-01, CP-04, CV-01, CV-02, CV-04, CF-04, CF-09, SC-E01, SC-E02, SC-E05, SC-E06, SC-E11, SC-E12, SI-02) |

## Safety rules

- Processes: the Performance scenarios end only `tt-fake-process` copies they started, under a
  unique name. Before a destructive key or button they check the PID and creation time the app
  shows against their own, and launch the app `without_screenshots`, as its list shows the
  user's processes.
- Modifiers: `Desk` fails a test that starts or ends with one down; `Window::press` sends the
  press and release in one call and fails if a release had to be repeated. To hold keys, use
  `tt_win::test_support::HeldKeys`, never separate down and up calls.
- Clipboard: a scenario saves it with `ClipboardGuard` first (skips if it cannot be kept) and
  writes only content kept out of the history (`tt_win::test_support::write_clipboard`).
- History: Windows keeps 25 entries, so history scenarios push out the user's older ones. Run
  one once per finished feature, by name, never in repeated runs. AP-20 writes three markers
  and deletes them. AP-11, AP-12 and AP-14 make the app add entries: each runs only if the number
  of items (nothing else is read) leaves room below 25, and deletes its own entries by new id and
  marker text.
- A direct hotkey pressed during a paste waits for it (and only the newest one); the popup hotkey
  is ignored. Wait out the restore delay (`Bench::settle`) where a scenario needs the first run over.

## Evidence

A failed scenario saves its log and screenshots of the windows that show only the app's own content
(an allow-list in `src/shots.rs`): never an overlay, a capture, a card, a pin or anything else that
can show the user's screen. Its app is ended first, so that the data folder, with any video or
picture in it, is deleted. SH-08 always saves
its two screenshots, GL-01 a picture of the popup over its test pattern.

## Writing a scenario

```rust
let Some(desk) = Desk::acquire("XX-01") else { return };
let app = App::launch("XX-01", SETTINGS);     // own data folder; drop kills and checks the log
let window = app.open_settings();
window.click(&desk, "nav-general");           // real click
window.element("theme-dark").selected();      // read by accessible-id
e2e::wait_until("what", || condition);        // never a fixed sleep
```

`Window::dump()` lists every element of a window with its id and name.
