//! Ids and accessible names, as UI Automation gets them.

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use tt_core::switcher::{Mode, Open};

use super::fake::{Harness, four, snapshot};

/// `(id, name, selected)` of every element that has an id.
fn elements(h: &Harness) -> Vec<(String, String, Option<bool>)> {
    let ui = h.opening().ui.clone_strong();
    ElementQuery::from_root(&ui)
        .find_all()
        .into_iter()
        .filter_map(|element| {
            let id = element.accessible_id().filter(|id| id.starts_with("sw-"))?;
            let name = element.accessible_label().unwrap_or_default();
            Some((id.into(), name.into(), element.accessible_item_selected()))
        })
        .collect()
}

fn named(found: &[(String, String, Option<bool>)], id: &str) -> Option<(String, Option<bool>)> {
    let one = found.iter().find(|e| e.0 == id)?;
    Some((one.1.clone(), one.2))
}

#[test]
fn the_window_and_its_rows_carry_the_specs_ids_and_names() {
    let mut windows = snapshot(&[
        (1, "Editor", "main.rs - Editor"),
        (2, "Browser", "Plan"),
        (3, "Editor", "hosts"),
    ]);
    windows.windows[2].minimized = true;
    windows.windows[2].elevated = true;
    let h = Harness::new(windows);
    h.press(Open::Pinned);
    h.ready();
    let found = elements(&h);
    let name = |id: &str| named(&found, id).map(|e| e.0);
    assert_eq!(name("sw-window").as_deref(), Some("Quick Switch"));
    assert_eq!(name("sw-search").as_deref(), Some("Search windows"));
    assert_eq!(name("sw-list").as_deref(), Some("Open windows"));
    // Initially Browser (1 window, selected) is on its single line and Editor (2 windows) is folded.
    assert_eq!(name("sw-app-0").as_deref(), Some("Editor, 2 windows"));
    assert_eq!(
        named(&found, "sw-item-2"),
        Some(("Plan, Browser".into(), Some(true)))
    );
    assert!(named(&found, "sw-hint").is_some());
    assert!(named(&found, "sw-preview").is_some());

    // Moving into Editor unfolds its indented window rows with full accessible names.
    h.key(slint::winit_030::winit::keyboard::NamedKey::ArrowDown);
    h.advance(150);
    let found = elements(&h);
    let name = |id: &str| named(&found, id).map(|e| e.0);
    assert_eq!(
        name("sw-item-0").as_deref(),
        Some("main.rs - Editor, Editor")
    );
    assert_eq!(
        name("sw-item-1").as_deref(),
        Some("hosts, Editor, Minimized, Runs as administrator")
    );
}

#[test]
fn the_empty_block_and_the_message_are_named() {
    let h = Harness::new(snapshot(&[]));
    h.press(Open::Pinned);
    h.ready();
    let found = elements(&h);
    assert_eq!(
        named(&found, "sw-empty").map(|e| e.0).as_deref(),
        Some("No open windows. Press Esc to close.")
    );
}

/// The layout half of a click while holding: the field's own place takes it, even before the
/// entrance is over.
#[test]
fn a_click_in_the_middle_of_the_search_field_starts_search_mode() {
    let h = Harness::open(four());
    h.advance(250);
    let ui = h.opening().ui.clone_strong();
    let field = ElementHandle::find_by_accessible_label(&ui, "Search windows")
        .next()
        .expect("the search field");
    let (at, size) = (field.absolute_position(), field.size());
    let position = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    let button = PointerEventButton::Left;
    assert_eq!(h.opening().session.borrow().mode(), Mode::Held);
    ui.window()
        .dispatch_event(WindowEvent::PointerPressed { position, button });
    ui.window()
        .dispatch_event(WindowEvent::PointerReleased { position, button });
    let session = h.opening();
    let session = session.session.borrow();
    assert_eq!(session.mode(), Mode::Search);
    assert!(session.hint().contains("Enter to switch"));
}

/// Checks every visible `ColumnCard` and its live animated children (`col-header`,
/// `col-preview-plate`, `col-preview-icon`, `col-marker`) at the current animation timestamp:
/// - single-line header, preview plate, preview stand-in icon, and selection marker are
///   strictly inside their owning column at every step.
fn assert_columns_geometry_invariants(ui: &crate::ui::SwitcherWindow, label: &str, ms: u64) {
    struct ColState {
        id: String,
        rect: (f32, f32, f32, f32),
        plate_rect: Option<(f32, f32, f32, f32)>,
        has_header: bool,
    }

    let mut cols: Vec<ColState> = Vec::new();
    let mut current: Option<usize> = None;

    for el in ElementQuery::from_root(ui).find_all() {
        let pos = el.absolute_position();
        let sz = el.size();
        if let Some(acc) = el.accessible_id()
            && acc.starts_with("sw-app-")
        {
            if sz.width > 0.0 && sz.height > 0.0 {
                cols.push(ColState {
                    id: acc.to_string(),
                    rect: (pos.x, pos.y, sz.width, sz.height),
                    plate_rect: None,
                    has_header: false,
                });
                current = Some(cols.len() - 1);
            } else {
                current = None;
            }
            continue;
        }
        let Some(idx) = current else {
            continue;
        };
        let Some(el_id) = el.id() else {
            continue;
        };
        let col = &mut cols[idx];
        let (cx, cy, cw, ch) = col.rect;
        let eps = 1.5f32;
        if el_id.ends_with("::col-header") {
            col.has_header = true;
            assert!(
                pos.x >= cx + 10.0 - eps && pos.x + sz.width <= cx + cw - 10.0 + eps,
                "{label} @{ms}ms {}: header ({}, w={}) outside inset column ({}, w={})",
                col.id,
                pos.x,
                sz.width,
                cx,
                cw
            );
        } else if el_id.ends_with("::col-preview-plate") {
            col.plate_rect = Some((pos.x, pos.y, sz.width, sz.height));
            assert!(
                pos.x >= cx - eps
                    && pos.x + sz.width <= cx + cw + eps
                    && pos.y >= cy - eps
                    && pos.y + sz.height <= cy + ch + eps,
                "{label} @{ms}ms {}: preview plate ({}, {}, {}x{}) outside column ({}, {}, {}x{})",
                col.id,
                pos.x,
                pos.y,
                sz.width,
                sz.height,
                cx,
                cy,
                cw,
                ch
            );
        } else if el_id.ends_with("::col-preview-icon") {
            assert!(
                pos.x >= cx - eps
                    && pos.x + sz.width <= cx + cw + eps
                    && pos.y >= cy - eps
                    && pos.y + sz.height <= cy + ch + eps,
                "{label} @{ms}ms {}: preview icon ({}, {}, {}x{}) outside column ({}, {}, {}x{})",
                col.id,
                pos.x,
                pos.y,
                sz.width,
                sz.height,
                cx,
                cy,
                cw,
                ch
            );
            if let Some((px, py, pw, ph)) = col.plate_rect {
                assert!(
                    pos.x >= px - eps
                        && pos.x + sz.width <= px + pw + eps
                        && pos.y >= py - eps
                        && pos.y + sz.height <= py + ph + eps,
                    "{label} @{ms}ms {}: preview icon ({}, {}, {}x{}) outside plate ({}, {}, {}x{})",
                    col.id,
                    pos.x,
                    pos.y,
                    sz.width,
                    sz.height,
                    px,
                    py,
                    pw,
                    ph
                );
            }
        } else if el_id.ends_with("::col-marker") {
            assert!(
                (pos.x - (cx + 6.0)).abs() <= eps
                    && ((pos.x + sz.width) - (cx + cw - 6.0)).abs() <= eps
                    && pos.y >= cy - eps
                    && pos.y + sz.height <= cy + ch + eps,
                "{label} @{ms}ms {}: marker ({}, {}, {}x{}) outside inset column ({}, {}, {}x{})",
                col.id,
                pos.x,
                pos.y,
                sz.width,
                sz.height,
                cx,
                cy,
                cw,
                ch
            );
        }
    }

    assert!(!cols.is_empty(), "{label} @{ms}ms: no visible columns");
    for col in &cols {
        assert!(
            col.has_header,
            "{label} @{ms}ms {}: missing single-line col-header",
            col.id
        );
    }
}

#[test]
fn columns_motion_keeps_plate_icon_and_marker_inside_their_column_at_every_step() {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::time::Duration;

    use slint::PhysicalSize;
    use slint::platform::software_renderer::{
        MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType,
    };
    use slint::platform::{Platform, WindowAdapter};
    use slint::winit_030::winit::keyboard::NamedKey;
    use tt_core::settings::SwitcherLayout;
    use tt_win::window_style::Rect;

    use crate::system::Screen;
    use crate::ui::SwitcherData;

    fn run_case(
        label: &'static str,
        apps: usize,
        per_app: usize,
        setup_keys: &'static [NamedKey],
        action: NamedKey,
        retarget_at_60ms: Option<NamedKey>,
    ) {
        std::thread::spawn(move || {
            let screen = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
            let clock = Rc::new(Cell::new(Duration::ZERO));
            struct ManualClock(Rc<MinimalSoftwareWindow>, Rc<Cell<Duration>>);
            impl Platform for ManualClock {
                fn create_window_adapter(
                    &self,
                ) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                    Ok(self.0.clone())
                }
                fn duration_since_start(&self) -> Duration {
                    self.1.get()
                }
            }
            slint::platform::set_platform(Box::new(ManualClock(screen.clone(), clock.clone())))
                .expect("fresh thread");

            let mut list: Vec<(isize, String, String)> = Vec::new();
            for a in 0..apps {
                let app = format!("App {a:02}");
                for w in 0..per_app {
                    list.push((
                        list.len() as isize + 1,
                        app.clone(),
                        format!("Doc {w} · {app}"),
                    ));
                }
            }
            let refs: Vec<(isize, &str, &str)> = list
                .iter()
                .map(|(id, a, t)| (*id, a.as_str(), t.as_str()))
                .collect();
            let h = Harness::on_this_platform(snapshot(&refs));
            let epoch = h.fake.now.get();
            // Keep stand-in plates visible during this geometry test so `col-preview-plate`
            // and `col-preview-icon` bounds are verified inside every column at every step.
            h.fake.no_preview.set(true);
            h.host.layout.set(SwitcherLayout::Columns);
            h.fake.motion.set(true);
            h.fake.screen.set(Screen {
                work: Rect {
                    x: 0,
                    y: 0,
                    width: 1920,
                    height: 1032,
                },
                scale: 1.0,
            });
            h.press(Open::Pinned);
            h.ready();

            let advance_to = |at: Duration| {
                clock.set(at);
                h.fake.now.set(epoch + at);
                slint::platform::update_timers_and_animations();
            };

            let ui = h.opening().ui.clone_strong();
            let data = ui.global::<SwitcherData<'_>>();
            let w = data.get_width().round() as u32;
            let height = data.get_height().round() as u32;
            screen.set_size(PhysicalSize::new(w, height));
            let mut frame = vec![PremultipliedRgbaColor::default(); (w * height) as usize];

            // Settle initial opening.
            advance_to(Duration::from_millis(500));
            screen.request_redraw();
            screen.draw_if_needed(|r| {
                r.render(&mut frame, w as usize);
            });
            for &key in setup_keys {
                h.key(key);
            }
            advance_to(Duration::from_millis(900));
            screen.request_redraw();
            screen.draw_if_needed(|r| {
                r.render(&mut frame, w as usize);
            });

            let base = clock.get();
            h.key(action);
            let end_ms = if retarget_at_60ms.is_some() { 336 } else { 272 };
            let mut retargeted = false;
            let mut ms = 0u64;
            while ms <= end_ms {
                if !retargeted
                    && ms >= 60
                    && let Some(rt_key) = retarget_at_60ms
                {
                    advance_to(base + Duration::from_millis(60));
                    screen.request_redraw();
                    screen.draw_if_needed(|r| {
                        r.render(&mut frame, w as usize);
                    });
                    assert_columns_geometry_invariants(&ui, label, 60);
                    h.key(rt_key);
                    retargeted = true;
                }
                advance_to(base + Duration::from_millis(ms));
                screen.request_redraw();
                screen.draw_if_needed(|r| {
                    r.render(&mut frame, w as usize);
                });
                assert_columns_geometry_invariants(&ui, label, ms);
                ms += 16;
            }

            // After a 60 ms retarget (col 0 -> col 1 -> col 2), settled col 1 must have no
            // marker left behind and must be slim, while col 2 holds the wide preview + marker.
            if retarget_at_60ms.is_some() {
                let mut current: Option<String> = None;
                let mut col1_marker = false;
                let mut col2_parts = (false, false, false);
                for el in ElementQuery::from_root(&ui).find_all() {
                    if let Some(acc) = el.accessible_id()
                        && acc.starts_with("sw-app-")
                    {
                        current = Some(acc.to_string());
                        continue;
                    }
                    let Some(id) = el.id() else {
                        continue;
                    };
                    if current.as_deref() == Some("sw-app-1") && id.ends_with("::col-marker") {
                        col1_marker = true;
                    }
                    if current.as_deref() == Some("sw-app-2") {
                        if id.ends_with("::col-preview-plate") {
                            col2_parts.0 = true;
                        }
                        if id.ends_with("::col-preview-icon") {
                            col2_parts.1 = true;
                        }
                        if id.ends_with("::col-marker") {
                            col2_parts.2 = true;
                        }
                    }
                }
                assert!(!col1_marker, "retarget left marker behind in sw-app-1");
                assert_eq!(
                    col2_parts,
                    (true, true, true),
                    "retarget target sw-app-2 missing plate/icon/marker: {col2_parts:?}"
                );
            }
        })
        .join()
        .expect(label);
    }

    run_case("columns-right", 6, 3, &[], NamedKey::ArrowRight, None);
    run_case(
        "columns-left",
        6,
        3,
        &[NamedKey::ArrowRight, NamedKey::ArrowRight],
        NamedKey::ArrowLeft,
        None,
    );
    run_case(
        "columns-first-to-last",
        6,
        3,
        &[],
        NamedKey::ArrowLeft,
        None,
    );
    run_case(
        "columns-upper-to-lower",
        20,
        2,
        &[],
        NamedKey::ArrowDown,
        None,
    );
    run_case(
        "columns-retarget-60ms",
        6,
        3,
        &[],
        NamedKey::ArrowRight,
        Some(NamedKey::ArrowRight),
    );
}
