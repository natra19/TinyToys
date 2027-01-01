//! Phase timing harness for Quick Access (run in `--release` with `--ignored --nocapture`).
//! Never shows a real window: drives Slint's real software renderer into an offscreen buffer.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::platform::software_renderer::{
    MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
};
use slint::platform::{Key, Platform, WindowAdapter, WindowEvent};
use slint::{ComponentHandle, LogicalPosition, Model, PhysicalSize};
use tt_core::quick_access::{RAIL_WIDTH, Style, place_popup, popup_height, popup_width};
use tt_win::shell_items::IconImage;

use super::fake::Setup;
use crate::desktop::Signal;
use crate::state::{State, Tools};
use crate::store::Store;
use crate::ui::{Place, Qa, QuickWindow, Tokens};
use crate::view::{Cache, MINI_ICON, Picture, ROW_ICON, View, icon_px, slint_image};

fn synthetic_icon(seed: usize, side: u32) -> IconImage {
    const COLORS: [[u8; 3]; 7] = [
        [43, 122, 204],
        [139, 92, 196],
        [47, 133, 90],
        [20, 138, 152],
        [196, 77, 136],
        [200, 105, 20],
        [209, 75, 70],
    ];
    let color = COLORS[seed % COLORS.len()];
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    let half = side as f32 * 0.5;
    let rad = side as f32 * 0.22;
    for y in 0..side {
        for x in 0..side {
            let dx = (x as f32 + 0.5 - half).abs() - (half - rad);
            let dy = (y as f32 + 0.5 - half).abs() - (half - rad);
            let inside = dx.max(0.0).hypot(dy.max(0.0)) <= rad;
            let dot = (x as f32 + 0.5 - half).hypot(y as f32 + 0.5 - half) <= side as f32 * 0.2;
            let rgb = if dot { [255, 255, 255] } else { color };
            rgba.extend_from_slice(&rgb);
            rgba.push(if inside { 255 } else { 0 });
        }
    }
    IconImage {
        width: side,
        height: side,
        rgba,
    }
}

fn sample_layout(loose: usize, folders: &[(&str, &str, usize, usize)]) -> String {
    let mut text = "version = 1\n[[group]]\nname = \"Pinned\"\n".to_owned();
    let mut n = 0usize;
    let push_item = |buf: &mut String, idx: usize| {
        let name = format!("Sample App {idx:02}");
        *buf +=
            &format!("[[group.item]]\ntype = \"app\"\napp_id = \"{name}\"\nname = \"{name}\"\n");
    };
    for _ in 0..loose {
        push_item(&mut text, n);
        n += 1;
    }
    for (gname, color, count, at) in folders {
        text += &format!("[[group]]\nname = \"{gname}\"\ncolor = \"{color}\"\nat = {at}\n");
        for _ in 0..*count {
            push_item(&mut text, n);
            n += 1;
        }
    }
    text
}

fn median_us(samples: &mut [u128]) -> f64 {
    samples.sort_unstable();
    samples[samples.len() / 2] as f64 / 1000.0
}

fn measure_one(glass: bool, big: bool, scale: f32) {
    let screen = MinimalSoftwareWindow::new(RepaintBufferType::ReusedBuffer);
    let clock = Rc::new(Cell::new(Duration::ZERO));
    struct SharedClockPlatform(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);
    impl Platform for SharedClockPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
        fn duration_since_start(&self) -> Duration {
            self.1.get()
        }
    }
    slint::platform::set_platform(Box::new(SharedClockPlatform(screen.clone(), clock.clone())))
        .expect("fresh thread");

    let text = if big {
        sample_layout(
            23,
            &[
                ("Development", "lilac", 4, 0),
                ("Office", "neutral", 3, 1),
                ("Media", "rose", 4, 2),
            ],
        )
    } else {
        sample_layout(6, &[])
    };

    let dir = tempfile::tempdir().expect("temp dir");
    std::fs::write(dir.path().join("quick-access.toml"), &text).expect("written");

    // 1. Component + View creation (median of 5)
    let mut create_us = Vec::with_capacity(5);
    for _ in 0..5 {
        let t0 = Instant::now();
        let ui = QuickWindow::new().expect("ui");
        let _view = View::new(&ui);
        create_us.push(t0.elapsed().as_micros());
    }

    // 2. Layout file read + parse (median of 7)
    let mut read_us = Vec::with_capacity(7);
    let mut loaded_board = None;
    for _ in 0..7 {
        let t0 = Instant::now();
        let (_store, loaded) = Store::open(dir.path());
        read_us.push(t0.elapsed().as_micros());
        loaded_board = loaded.board;
    }
    let board = loaded_board.expect("board");

    // Build warm icon cache at exact physical sizes for this scale
    let tools: Tools = tt_core::ModuleId::ALL
        .iter()
        .map(|m| (*m, crate::ToolState::On))
        .collect();
    let probe_state = State::new(board.clone(), tools.clone(), true, |_| None);
    let tile_px = icon_px(probe_state.metrics().icon, scale);
    let mini_px = icon_px(MINI_ICON, scale);
    let row_px = icon_px(ROW_ICON, scale);
    let mut cache: Cache = Cache::new();
    for (idx, item) in board.groups.iter().flat_map(|g| &g.items).enumerate() {
        if let Some(target) = probe_state.shell_target(&item.target) {
            for side in [tile_px, mini_px, row_px] {
                let img = synthetic_icon(idx, side);
                let shadow = tt_ui::pictures::contact_shadow(&img.rgba, img.width, img.height);
                cache.insert(
                    (target.clone(), side),
                    Picture {
                        image: slint_image(&img),
                        shadow: shadow.map_or_else(Default::default, |s| s.image()),
                    },
                );
            }
        }
    }

    // 3. Model + Layout + View::render (median of 7)
    let mut model_us = Vec::with_capacity(7);
    {
        let ui = QuickWindow::new().expect("ui");
        let view = View::new(&ui);
        ui.global::<Tokens<'_>>().set_dark(true);
        ui.global::<Tokens<'_>>().set_glass(glass);
        ui.global::<Qa>().set_motion(true);
        ui.global::<Qa>().set_shown(true);

        let work = (0, 0, (1920.0 * scale) as i32, (1040.0 * scale) as i32);
        for _ in 0..7 {
            let t0 = Instant::now();
            let mut state = State::new(board.clone(), tools.clone(), true, |_| None);
            let style = state.style();
            let metrics = style.metrics();
            let bh = state.board_height();
            let main = metrics.width + 2.0 * metrics.side;
            let w = popup_width(main, true, work.2 - work.0, scale);
            let h = popup_height(style == Style::Few, metrics.top, bh, work.3 - work.1, scale);
            state.width = Some(w - RAIL_WIDTH - 2.0 * metrics.side);
            state.height = h;
            let place = place_popup(work, w, h, scale);
            let qa = ui.global::<Qa>();
            qa.set_rail_shown(true);
            qa.set_width(place.2 as f32 / scale);
            qa.set_height(place.3 as f32 / scale);
            view.render(&ui, &state, &cache, scale, true);
            model_us.push(t0.elapsed().as_micros());
        }
    }

    let work = (0, 0, (1920.0 * scale) as i32, (1040.0 * scale) as i32);

    // 4. First full paint on a dedicated NewBuffer window (guaranteed 100% full-window render).
    let text_for_paint = text.clone();
    let paint_ms = std::thread::spawn(move || {
        let full = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        let clk = Rc::new(Cell::new(Duration::ZERO));
        slint::platform::set_platform(Box::new(SharedClockPlatform(full.clone(), clk.clone())))
            .expect("paint thread");
        let setup = Setup::closed(Some(&text_for_paint));
        setup.host.dark.set(true);
        let mut mon = setup.desktop.screen.get();
        mon.scale = scale;
        mon.work = work;
        mon.bounds = (0, 0, (1920.0 * scale) as i32, (1080.0 * scale) as i32);
        setup.desktop.screen.set(mon);
        setup.desktop.motion.set(true);
        {
            let mut disk = setup.desktop.shell.0.lock().expect("disk");
            let b = tt_core::quick_access::load(tt_core::quick_access::FileState::Content(
                text_for_paint.as_bytes(),
            ))
            .board
            .expect("board");
            let st = State::new(b.clone(), Tools::new(), true, |_| None);
            let tpx = icon_px(st.metrics().icon, scale);
            for (idx, item) in b.groups.iter().flat_map(|g| &g.items).enumerate() {
                if let Some(target) = st.shell_target(&item.target) {
                    disk.icons.insert(target, synthetic_icon(idx, tpx));
                }
            }
        }
        setup.popup.toggle(Instant::now());
        for _ in 0..400 {
            let j = setup.desktop.jobs.borrow_mut().pop_front();
            let p = setup.desktop.posted.lock().expect("posted").pop_front();
            if j.is_none() && p.is_none() {
                break;
            }
            if let Some(j) = j {
                j();
            }
            if let Some(p) = p {
                p();
            }
        }
        if let Some(sig) = setup.desktop.signal.borrow().clone() {
            sig(Signal::Focused(7));
        }
        clk.set(Duration::from_millis(500));
        slint::platform::update_timers_and_animations();
        setup.ui().global::<Tokens<'_>>().set_glass(glass);
        full.dispatch_event(WindowEvent::ScaleFactorChanged {
            scale_factor: scale,
        });
        let (lw, lh) = setup.qa(|qa| (qa.get_width(), qa.get_height()));
        let pw = (lw * scale).round() as u32;
        let ph = (lh * scale).round() as u32;
        full.set_size(PhysicalSize::new(pw, ph));
        let mut buf = vec![PremultipliedRgbaColor::default(); (pw * ph) as usize];
        let mut samples = Vec::with_capacity(5);
        for _ in 0..5 {
            full.request_redraw();
            let mut dirty_px = 0u64;
            let t0 = Instant::now();
            full.draw_if_needed(|renderer| {
                let region = renderer.render(&mut buf, pw as usize);
                for (_, sz) in region.iter() {
                    dirty_px += u64::from(sz.width) * u64::from(sz.height);
                }
            });
            samples.push(t0.elapsed().as_micros());
            assert!(
                dirty_px >= u64::from(pw) * u64::from(ph),
                "expected 100% repaint, got {dirty_px} / {}",
                u64::from(pw) * u64::from(ph)
            );
        }
        median_us(&mut samples)
    })
    .join()
    .expect("paint thread");

    // Prepare software renderer buffer for incremental frames (ReusedBuffer)
    let setup = Setup::closed(Some(&text));
    setup.host.dark.set(true);
    let mut mon = setup.desktop.screen.get();
    mon.scale = scale;
    mon.work = work;
    mon.bounds = (0, 0, (1920.0 * scale) as i32, (1080.0 * scale) as i32);
    setup.desktop.screen.set(mon);
    setup.desktop.motion.set(true);
    {
        let mut disk = setup.desktop.shell.0.lock().expect("disk");
        for (idx, item) in board.groups.iter().flat_map(|g| &g.items).enumerate() {
            if let Some(target) = probe_state.shell_target(&item.target) {
                disk.icons.insert(target, synthetic_icon(idx, tile_px));
            }
        }
    }
    setup.popup.toggle(Instant::now());
    for _ in 0..400 {
        let j = setup.desktop.jobs.borrow_mut().pop_front();
        let p = setup.desktop.posted.lock().expect("posted").pop_front();
        if j.is_none() && p.is_none() {
            break;
        }
        if let Some(j) = j {
            j();
        }
        if let Some(p) = p {
            p();
        }
    }
    if let Some(sig) = setup.desktop.signal.borrow().clone() {
        sig(Signal::Focused(7));
    }
    // Settle rise/open animations so we measure steady-state glass/solid incremental frames
    clock.set(Duration::from_millis(500));
    slint::platform::update_timers_and_animations();
    setup.ui().global::<Tokens<'_>>().set_glass(glass);
    screen.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: scale,
    });
    let (lw, lh) = setup.qa(|qa| (qa.get_width(), qa.get_height()));
    let pw = (lw * scale).round() as u32;
    let ph = (lh * scale).round() as u32;
    screen.set_size(PhysicalSize::new(pw, ph));
    let mut buf = vec![PremultipliedRgbaColor::default(); (pw * ph) as usize];
    let total_px = (pw * ph) as f64;
    screen.request_redraw();
    screen.draw_if_needed(|renderer| {
        renderer.render(&mut buf, pw as usize);
    });

    // Helper: advance 16ms and measure one incremental frame + dirty area %
    let mut step_frame = |advance_ms: u64| -> (u128, f64) {
        clock.set(clock.get() + Duration::from_millis(advance_ms));
        slint::platform::update_timers_and_animations();
        let mut dirty_px = 0u64;
        let t0 = Instant::now();
        screen.draw_if_needed(|renderer| {
            let region = renderer.render(&mut buf, pw as usize);
            for (_, sz) in region.iter() {
                dirty_px += u64::from(sz.width) * u64::from(sz.height);
            }
        });
        (
            t0.elapsed().as_micros(),
            (dirty_px as f64 / total_px) * 100.0,
        )
    };

    // Settle any pending animation before incremental frame checks
    for _ in 0..20 {
        step_frame(20);
    }

    // 5. Hover frame (pointer move over tile 1 using its exact layout coordinates)
    let tile_center = setup.qa(|qa| {
        let t = qa.get_tiles().row_data(1).expect("tile 1");
        LogicalPosition::new(
            qa.get_board_x() + t.x + t.w * 0.5,
            qa.get_board_y() + t.y + t.h * 0.5,
        )
    });
    let mut hover_us = Vec::new();
    let mut hover_dirty = 0.0;
    for i in 0..5 {
        let p = if i % 2 == 0 {
            tile_center
        } else {
            LogicalPosition::new(2.0, 2.0)
        };
        screen.dispatch_event(WindowEvent::PointerMoved { position: p });
        let (us, pct) = step_frame(16);
        hover_us.push(us);
        hover_dirty = pct;
        for _ in 0..8 {
            step_frame(16);
        }
    }

    // 6. Selection move frame (DownArrow to board, then RightArrow / LeftArrow)
    screen.dispatch_event(WindowEvent::KeyPressed {
        text: Key::DownArrow.into(),
    });
    screen.dispatch_event(WindowEvent::KeyReleased {
        text: Key::DownArrow.into(),
    });
    for _ in 0..10 {
        step_frame(16);
    }
    let mut sel_us = Vec::new();
    let mut sel_dirty = 0.0;
    for i in 0..5 {
        let k = if i % 2 == 0 {
            Key::RightArrow
        } else {
            Key::LeftArrow
        };
        screen.dispatch_event(WindowEvent::KeyPressed { text: k.into() });
        screen.dispatch_event(WindowEvent::KeyReleased { text: k.into() });
        let (us, pct) = step_frame(16);
        sel_us.push(us);
        sel_dirty = pct;
        for _ in 0..10 {
            step_frame(16);
        }
    }

    // 7. Folder open frame (only on big board with folders) + frame inside folder
    let (folder_ms, folder_dirty, folder_sel_ms, folder_sel_dirty) = if big {
        setup.qa(|qa| qa.invoke_clicked(Place::Board, 0, false));
        let (open_us, open_pct) = step_frame(16);
        let mut inside_us = Vec::new();
        let mut inside_pct = 0.0;
        for i in 0..5 {
            let k = if i % 2 == 0 {
                Key::RightArrow
            } else {
                Key::LeftArrow
            };
            screen.dispatch_event(WindowEvent::KeyPressed { text: k.into() });
            screen.dispatch_event(WindowEvent::KeyReleased { text: k.into() });
            let (us, pct) = step_frame(16);
            inside_us.push(us);
            inside_pct = pct;
        }
        screen.dispatch_event(WindowEvent::KeyPressed {
            text: Key::Escape.into(),
        });
        screen.dispatch_event(WindowEvent::KeyReleased {
            text: Key::Escape.into(),
        });
        step_frame(16);
        (
            open_us as f64 / 1000.0,
            open_pct,
            median_us(&mut inside_us),
            inside_pct,
        )
    } else {
        (0.0, 0.0, 0.0, 0.0)
    };

    // 8. Rail open frame (pointer over right edge, wait 120ms, then animation frame)
    screen.dispatch_event(WindowEvent::PointerMoved {
        position: LogicalPosition::new(lw - 20.0, lh * 0.5),
    });
    step_frame(130);
    let (rail_us, rail_dirty) = step_frame(16);

    let look = if glass { "glass" } else { "solid" };
    let board_tag = if big { "23+3f" } else { "6" };
    println!(
        "{look:<5} | {board_tag:<5} | {:>3}% | {:>4}x{:<4} | create {:>6.2} | read {:>5.2} | model {:>5.2} | paint {:>6.2} | hover {:>5.2} ({:>4.1}%) | sel {:>5.2} ({:>4.1}%) | folder {:>5.2} ({:>4.1}%) / {:>5.2} ({:>4.1}%) | rail {:>5.2} ({:>4.1}%) | cache {:>4} KiB",
        (scale * 100.0) as u32,
        pw,
        ph,
        median_us(&mut create_us),
        median_us(&mut read_us),
        median_us(&mut model_us),
        paint_ms,
        median_us(&mut hover_us),
        hover_dirty,
        median_us(&mut sel_us),
        sel_dirty,
        folder_ms,
        folder_dirty,
        folder_sel_ms,
        folder_sel_dirty,
        rail_us as f64 / 1000.0,
        rail_dirty,
        cache.byte_size() / 1024,
    );
}

#[test]
#[ignore = "opt-in performance measurement (--release -- --ignored --nocapture)"]
fn measure_phases() {
    println!(
        "look  | board | dpi  | phys      | create ms | read ms | model ms | paint ms | hover ms (dirty) | sel ms (dirty) | folder open / step ms (dirty) | rail ms (dirty) | cache"
    );
    for glass in [true, false] {
        for big in [false, true] {
            for scale in [1.0f32, 1.25, 1.5] {
                std::thread::spawn(move || measure_one(glass, big, scale))
                    .join()
                    .expect("measured");
            }
        }
    }
}

fn median_f64(sorted: &[f64]) -> f64 {
    let n = sorted.len();
    if n == 0 {
        return 0.0;
    }
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        (sorted[n / 2 - 1] + sorted[n / 2]) * 0.5
    }
}

fn p95_f64(sorted: &[f64]) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = (sorted.len() * 95).div_ceil(100).saturating_sub(1);
    sorted[idx.min(sorted.len() - 1)]
}

fn own_private_bytes() -> Option<u64> {
    let pid = std::process::id();
    let mut snap = tt_win::process::Snapshot::default();
    snap.take_plain()
        .ok()?
        .into_iter()
        .find(|record| record.identity.pid == pid)
        .map(|record| record.private_bytes)
}

fn fmt_bytes(bytes: Option<u64>) -> String {
    match bytes {
        Some(b) => format!("{:.2} MiB ({b} B)", b as f64 / (1024.0 * 1024.0)),
        None => "unavailable".to_owned(),
    }
}

/// Real-desktop timing harness (opens visible windows; run manually only after user approval).
///
/// Command:
/// `cargo test --release -p quick-access --lib tests::bench::opens_fast_on_the_desktop -- --ignored --nocapture`
#[test]
#[ignore = "shows real desktop windows; run only by hand with user approval"]
fn opens_fast_on_the_desktop() {
    use std::cell::RefCell;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use slint::winit_030::SlintEvent;
    use slint::winit_030::winit::event_loop::EventLoop;
    use slint::winit_030::winit::platform::windows::{
        EventLoopBuilderExtWindows, WindowAttributesExtWindows,
    };
    use slint::winit_030::winit::window::WindowAttributes;
    use tt_core::{Appearance, ModuleId, Rgb};
    use tt_ui::{ToolWindow, creating_tool_window};

    use crate::app::OpenOutcome;
    use crate::desktop::{PresentStats, present_stats, reset_present_stats};
    use crate::{Host, QuickAccess, ToolAction, ToolState};

    const WARM_RUNS: usize = 20;
    const OPEN_LIMIT: Duration = Duration::from_millis(500);
    const SETTLE_GAP: Duration = Duration::from_millis(160);
    const WARMUP_GAP: Duration = Duration::from_millis(300);
    const OVERALL_LIMIT: Duration = Duration::from_secs(60);
    const SOFT_LIMIT: Duration = Duration::from_secs(55);

    struct BenchHost(std::path::PathBuf);
    impl Host for BenchHost {
        fn tool_state(&self, _: ModuleId) -> ToolState {
            ToolState::On
        }
        fn run_action(&self, _: ToolAction) {}
        fn open_tool_page(&self, _: ModuleId) {}
        fn open_settings(&self) {}
        fn open_app_window(&self) {}
        fn show_tools(&self) -> bool {
            true
        }
        fn recent_enabled(&self) -> bool {
            false
        }
        fn set_recent_enabled(&self, _: bool) {}
        fn notice(&self, _: String) {}
        fn data_dir(&self) -> std::path::PathBuf {
            self.0.clone()
        }
        fn appearance(&self) -> Appearance {
            Appearance {
                dark: false,
                accent: Rgb(0, 95, 184),
                high_contrast: None,
            }
        }
    }

    fn tool_attributes(attributes: WindowAttributes) -> WindowAttributes {
        match creating_tool_window() {
            Some(ToolWindow::Active) => attributes.with_skip_taskbar(true),
            Some(ToolWindow::Inactive) => attributes.with_skip_taskbar(true).with_active(false),
            None => attributes,
        }
    }

    struct BenchState {
        popup: Rc<QuickAccess>,
        started_test: Instant,
        active_run: Cell<Option<(usize, Instant)>>,
        timeout_timer: slint::Timer,
        next_timer: slint::Timer,
        cold_ms: Cell<Option<f64>>,
        cold_stats: Cell<PresentStats>,
        warm_ms: RefCell<Vec<f64>>,
        warm_stats: Cell<PresentStats>,
        failures: RefCell<Vec<String>>,
        mem_before: Cell<Option<u64>>,
        mem_warm_before_runs: Cell<Option<u64>>,
        mem_warm_after_runs: Cell<Option<u64>>,
        mem_after_disable: Cell<Option<u64>>,
    }

    fn run_label(run_idx: usize) -> String {
        if run_idx == 0 {
            "cold".to_owned()
        } else {
            format!("warm #{run_idx}")
        }
    }

    fn finish_bench(state: &Rc<BenchState>) {
        state.timeout_timer.stop();
        state.next_timer.stop();
        state.popup.inner().set_open_observer(None);
        state.popup.set_enabled(false);
        let s = state.clone();
        state.next_timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(120),
            move || {
                s.mem_after_disable.set(own_private_bytes());
                let _ = slint::quit_event_loop();
            },
        );
    }

    fn finish_step(state: &Rc<BenchState>, run_idx: usize) {
        state.popup.close();
        if run_idx == 0 {
            state.cold_stats.set(present_stats());
            // Pre-warm icons for connected monitor scales while hidden.
            state.popup.display_changed();
            let s = state.clone();
            state
                .next_timer
                .start(slint::TimerMode::SingleShot, WARMUP_GAP, move || {
                    s.mem_warm_before_runs.set(own_private_bytes());
                    start_step(&s, 1);
                });
        } else if run_idx < WARM_RUNS {
            let s = state.clone();
            state
                .next_timer
                .start(slint::TimerMode::SingleShot, SETTLE_GAP, move || {
                    start_step(&s, run_idx + 1);
                });
        } else {
            let s = state.clone();
            state
                .next_timer
                .start(slint::TimerMode::SingleShot, SETTLE_GAP, move || {
                    s.warm_stats.set(present_stats());
                    s.mem_warm_after_runs.set(own_private_bytes());
                    finish_bench(&s);
                });
        }
    }

    fn start_step(state: &Rc<BenchState>, run_idx: usize) {
        if state.started_test.elapsed() >= SOFT_LIMIT {
            let msg = format!(
                "{}: aborted at soft limit ({:.1} s)",
                run_label(run_idx),
                state.started_test.elapsed().as_secs_f64()
            );
            println!("FAILURE: {msg}");
            state.failures.borrow_mut().push(msg);
            finish_bench(state);
            return;
        }
        if run_idx == 0 || run_idx == 1 {
            reset_present_stats();
        }
        let pressed_at = Instant::now();
        state.active_run.set(Some((run_idx, pressed_at)));
        let s_timeout = state.clone();
        state
            .timeout_timer
            .start(slint::TimerMode::SingleShot, OPEN_LIMIT, move || {
                if s_timeout
                    .active_run
                    .get()
                    .is_some_and(|(idx, _)| idx == run_idx)
                {
                    s_timeout.active_run.set(None);
                    let msg = format!("{}: timed out (> 500 ms)", run_label(run_idx));
                    println!("FAILURE: {msg}");
                    s_timeout.failures.borrow_mut().push(msg);
                    finish_step(&s_timeout, run_idx);
                }
            });
        state.popup.open(pressed_at);
    }

    let folder = tempfile::tempdir().expect("temp data folder");
    let text = sample_layout(
        23,
        &[
            ("Development", "lilac", 4, 0),
            ("Office", "neutral", 3, 1),
            ("Media", "rose", 4, 2),
        ],
    );
    std::fs::write(folder.path().join("quick-access.toml"), text).expect("written");

    let mut builder = EventLoop::<SlintEvent>::with_user_event();
    builder.with_any_thread(true);
    slint::BackendSelector::new()
        .with_winit_event_loop_builder(builder)
        .with_winit_window_attributes_hook(tool_attributes)
        .select()
        .expect("winit backend");

    let popup = Rc::new(QuickAccess::new(Rc::new(BenchHost(
        folder.path().to_owned(),
    ))));
    let state = Rc::new(BenchState {
        popup,
        started_test: Instant::now(),
        active_run: Cell::new(None),
        timeout_timer: slint::Timer::default(),
        next_timer: slint::Timer::default(),
        cold_ms: Cell::new(None),
        cold_stats: Cell::new(PresentStats::default()),
        warm_ms: RefCell::new(Vec::with_capacity(WARM_RUNS)),
        warm_stats: Cell::new(PresentStats::default()),
        failures: RefCell::new(Vec::new()),
        mem_before: Cell::new(own_private_bytes()),
        mem_warm_before_runs: Cell::new(None),
        mem_warm_after_runs: Cell::new(None),
        mem_after_disable: Cell::new(None),
    });

    let state_obs = state.clone();
    state
        .popup
        .inner()
        .set_open_observer(Some(Rc::new(move |session_id, outcome| {
            let Some((run_idx, pressed_at)) = state_obs.active_run.take() else {
                return;
            };
            state_obs.timeout_timer.stop();
            let label = run_label(run_idx);
            match outcome {
                OpenOutcome::Focused(at) => {
                    let recorded = state_obs
                        .popup
                        .inner()
                        .session()
                        .filter(|session| session.id() == session_id)
                        .and_then(|session| session.focused_at())
                        .unwrap_or(at);
                    let ms = recorded.saturating_duration_since(pressed_at).as_secs_f64() * 1000.0;
                    if ms > OPEN_LIMIT.as_secs_f64() * 1000.0 {
                        let msg = format!("{label}: {ms:.2} ms (> 500 ms)");
                        println!("FAILURE: {msg}");
                        state_obs.failures.borrow_mut().push(msg);
                    } else if run_idx == 0 {
                        state_obs.cold_ms.set(Some(ms));
                    } else {
                        state_obs.warm_ms.borrow_mut().push(ms);
                    }
                }
                OpenOutcome::NoFocus => {
                    let msg = format!("{label}: NoFocus");
                    println!("FAILURE: {msg}");
                    state_obs.failures.borrow_mut().push(msg);
                }
            }
            let s_done = state_obs.clone();
            // `TINYTOYS_HOLD_MS` keeps the third opening on the screen, to take a picture of it
            let hold = std::env::var("TINYTOYS_HOLD_MS")
                .ok()
                .filter(|_| run_idx == 3);
            let hold = Duration::from_millis(hold.and_then(|ms| ms.parse().ok()).unwrap_or(0));
            if !hold.is_zero()
                && let Some(session) = s_done.popup.inner().session()
            {
                println!(
                    "HOLD {:?}",
                    tt_win::window_style::window_rect(session.native_window())
                );
            }
            slint::Timer::single_shot(hold, move || finish_step(&s_done, run_idx));
        })));

    let done_flag = Arc::new(AtomicBool::new(false));
    let timed_out_60s = Arc::new(AtomicBool::new(false));
    let watchdog_done = done_flag.clone();
    let watchdog_timeout = timed_out_60s.clone();
    let watchdog = std::thread::spawn(move || {
        let deadline = Instant::now() + OVERALL_LIMIT;
        while Instant::now() < deadline {
            if watchdog_done.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if !watchdog_done.load(Ordering::Relaxed) {
            watchdog_timeout.store(true, Ordering::Relaxed);
            let _ = slint::invoke_from_event_loop(|| {
                let _ = slint::quit_event_loop();
            });
        }
    });

    let state_start = state.clone();
    slint::Timer::single_shot(Duration::ZERO, move || start_step(&state_start, 0));

    slint::run_event_loop_until_quit().expect("event loop");

    done_flag.store(true, Ordering::Relaxed);
    state.timeout_timer.stop();
    state.next_timer.stop();
    state.popup.inner().set_open_observer(None);
    state.popup.set_enabled(false);
    let _ = watchdog.join();

    let cold_stats = state.cold_stats.get();
    let warm_stats = state.warm_stats.get();
    let mut warm = state.warm_ms.borrow().clone();
    warm.sort_by(f64::total_cmp);
    let failures = state.failures.borrow().clone();

    match state.cold_ms.get() {
        Some(ms) => println!(
            "cold opening: {ms:.2} ms (reused native: {}, fallback reveal: {})",
            cold_stats.reused_native, cold_stats.fallback_reveals
        ),
        None => println!(
            "cold opening: FAILED (reused native: {}, fallback reveal: {})",
            cold_stats.reused_native, cold_stats.fallback_reveals
        ),
    }
    println!(
        "warm openings ({}/{} ok, {} failed): median = {:.2} ms, p95 = {:.2} ms, worst = {:.2} ms",
        warm.len(),
        WARM_RUNS,
        failures.len(),
        median_f64(&warm),
        p95_f64(&warm),
        warm.last().copied().unwrap_or(0.0),
    );
    println!(
        "warm reuse: native window reused {}/{} times, 50 ms fallback reveal {}/{} times",
        warm_stats.reused_native, WARM_RUNS, warm_stats.fallback_reveals, WARM_RUNS
    );
    println!(
        "private bytes: before warming = {}, warm & hidden (after cold) = {}, warm & hidden (after {WARM_RUNS} runs) = {}, after set_enabled(false) = {}",
        fmt_bytes(state.mem_before.get()),
        fmt_bytes(state.mem_warm_before_runs.get()),
        fmt_bytes(state.mem_warm_after_runs.get()),
        fmt_bytes(state.mem_after_disable.get()),
    );
    if !failures.is_empty() {
        println!("failures: {failures:?}");
    }

    drop(state);

    assert!(
        !timed_out_60s.load(Ordering::Relaxed),
        "opens_fast_on_the_desktop hit the 60 s timeout"
    );
    assert!(
        failures.is_empty(),
        "opens_fast_on_the_desktop recorded {} failure(s): {failures:?}",
        failures.len()
    );
}
