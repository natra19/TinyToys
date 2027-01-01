//! The window's callbacks: each changes the canvas and paints again, or asks the owner.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use slint::{CloseRequestResponse, ComponentHandle, Timer};

use super::edit::{Asked, Pointer};
use super::resize::Side;
use super::{Canvas, Mode, Preview, PreviewEvent, refresh};
use crate::flow::Key;
use crate::ui::{PreviewWindow, Tips};

type Change = Box<dyn Fn(&mut Canvas, f32) -> Asked>;

/// What a callback needs.
#[derive(Clone)]
struct Wiring {
    window: slint::Weak<PreviewWindow>,
    canvas: Rc<RefCell<Canvas>>,
    events: Rc<dyn Fn(PreviewEvent)>,
}

impl Wiring {
    fn send(&self, event: PreviewEvent) {
        let events = Rc::clone(&self.events);
        Timer::single_shot(Duration::ZERO, move || events(event));
    }

    /// Runs `change` and paints. An input method holding text commits it first and the change
    /// comes after, so that no half-typed word is lost.
    fn run(&self, change: Rc<Change>) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        // busy while painting: what that paint reports needs no second one
        let Ok(mut canvas) = self.canvas.try_borrow_mut() else {
            return;
        };
        if std::mem::take(&mut canvas.composing)
            && let Some(handle) = crate::native::handle(window.window())
        {
            drop(canvas);
            tt_win::text_input::complete_composition(handle);
            let this = self.clone();
            Timer::single_shot(Duration::ZERO, move || this.run(change));
            return;
        }
        let asked = change(&mut canvas, window.window().scale_factor());
        refresh(&window, &mut canvas);
        drop(canvas);
        match asked {
            Asked::Nothing => {}
            Asked::Close => self.ask_to_close(),
            Asked::Copy => self.send(PreviewEvent::Copy),
            Asked::Save => self.send(PreviewEvent::Save),
            Asked::Pin => self.send(PreviewEvent::Pin),
            Asked::Read => self.send(PreviewEvent::Read),
        }
    }

    /// A change of the view, which leaves text being composed alone.
    fn view(&self, change: impl FnOnce(&mut Canvas, f32)) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        if let Ok(mut canvas) = self.canvas.try_borrow_mut() {
            change(&mut canvas, window.window().scale_factor());
            refresh(&window, &mut canvas);
        }
    }

    fn command(&self, change: impl Fn(&mut Canvas, f32) -> Asked + 'static) {
        self.run(Rc::new(Box::new(change)));
    }

    /// A change that asks nothing of the owner.
    fn quiet(&self, change: impl Fn(&mut Canvas) + 'static) {
        self.command(move |canvas, _| {
            change(canvas);
            Asked::Nothing
        });
    }

    /// Closes; with drawings that no output has, the question comes first.
    fn ask_to_close(&self) {
        let Some(window) = self.window.upgrade() else {
            return;
        };
        let unsaved = self.canvas.try_borrow_mut().is_ok_and(|mut canvas| {
            canvas.editor.end_text();
            refresh(&window, &mut canvas);
            canvas.unsaved()
        });
        if unsaved {
            window.set_confirm(true);
        } else {
            self.send(PreviewEvent::Close);
        }
    }
}

fn pointer_of(kind: i32) -> Pointer {
    match kind {
        0 => Pointer::Down,
        1 => Pointer::Move,
        2 => Pointer::Up,
        _ => Pointer::Cancel,
    }
}

impl Preview {
    pub(super) fn wire(&self) {
        let wiring = Wiring {
            window: self.window.as_weak(),
            canvas: Rc::clone(&self.canvas),
            events: Rc::clone(&self.events),
        };
        self.wire_outputs(&wiring);
        self.wire_view(&wiring);
        self.wire_drawing(&wiring);
        self.wire_panels(&wiring);
        self.wire_tips();
    }

    fn wire_outputs(&self, wiring: &Wiring) {
        let window = &self.window;
        let w = wiring.clone();
        window.on_copy(move || w.command(|c, _| c.output(Asked::Copy)));
        let w = wiring.clone();
        window.on_save(move || w.command(|c, _| c.output(Asked::Save)));
        let w = wiring.clone();
        window.on_drag(move || w.send(PreviewEvent::Drag));
        let w = wiring.clone();
        window.on_pin(move || w.command(|c, _| c.output(Asked::Pin)));
        let w = wiring.clone();
        window.on_read_text(move || w.command(|c, _| c.output(Asked::Read)));
        let w = wiring.clone();
        window.on_open_settings(move || w.send(PreviewEvent::OpenSettings));
        let w = wiring.clone();
        window.on_discard(move || w.send(PreviewEvent::Discard));
        let w = wiring.clone();
        window.on_keep(move || {
            if let Some(window) = w.window.upgrade() {
                window.set_confirm(false);
                window.invoke_grab_focus();
            }
        });
        let w = wiring.clone();
        window.on_dismiss(move || w.ask_to_close());
        let w = wiring.clone();
        window.window().on_close_requested(move || {
            w.ask_to_close();
            // hidden when it is dropped
            CloseRequestResponse::KeepWindowShown
        });
    }

    fn wire_view(&self, wiring: &Wiring) {
        let window = &self.window;
        let w = wiring.clone();
        window.on_resized(move || w.view(|_, _| {}));
        let w = wiring.clone();
        window.on_fit(move || w.view(|c, _| c.view.fit_width()));
        let w = wiring.clone();
        window.on_actual(move || {
            w.view(|c, _| {
                let centre = c.view.centre();
                c.view.set_zoom(1.0, centre);
            });
        });
        let w = wiring.clone();
        window.on_zoom_step(move |direction| {
            w.view(|c, _| {
                let centre = c.view.centre();
                c.view.step(direction, centre);
            });
        });
        let w = wiring.clone();
        window.on_wheel(move |dx, dy, control, x, y| {
            w.view(|c, scale| {
                let px = |logical: f32| (logical * scale).round() as i64;
                if control {
                    let at = (px(x).max(0) as u32, px(y).max(0) as u32);
                    let direction = if dy > 0.0 { 1 } else { -1 };
                    if dy != 0.0 {
                        c.view.step(direction, at);
                    }
                } else {
                    c.view.scroll_by(-px(dx), -px(dy));
                }
            });
        });
        let w = wiring.clone();
        window.on_pan_drag(move |kind, x, y| {
            w.view(|c, scale| {
                let physical = |logical: f32| f64::from(logical) * f64::from(scale);
                c.pan(pointer_of(kind), physical(x), physical(y));
            });
        });
        let w = wiring.clone();
        window.on_page(move |direction| w.view(|c, _| c.view.page(direction)));
        let w = wiring.clone();
        window.on_to_end(move |end| w.view(|c, _| c.view.jump_to_end(end)));
        let w = wiring.clone();
        window.on_next_mark(move |back| w.view(|c, _| c.places.jump(back, &mut c.view)));
        let w = wiring.clone();
        window.on_minimap_to(move |y| {
            w.view(|c, scale| {
                let row = c.overview.row_at((y * scale).round().max(0.0) as u32);
                c.view.centre_on(row);
            });
        });
    }

    /// Applying and cancelling a crop or a resize, and the fields of the latter.
    fn wire_panels(&self, wiring: &Wiring) {
        let window = &self.window;
        let w = wiring.clone();
        window.on_apply_crop(move || w.quiet(Canvas::apply_crop));
        let w = wiring.clone();
        window.on_cancel_crop(move || w.quiet(|c| c.mode = Mode::Draw));
        let w = wiring.clone();
        window.on_resize_apply(move || w.quiet(Canvas::apply_resize));
        let w = wiring.clone();
        window.on_resize_cancel(move || w.quiet(|c| c.mode = Mode::Draw));
        let w = wiring.clone();
        window.on_resize_typed(move |side, text| {
            let side = if side == 0 { Side::Width } else { Side::Height };
            w.view(|c, _| c.resize_typed(side, text.into()));
        });
        let w = wiring.clone();
        window.on_resize_percent(move |percent| {
            w.view(|c, _| c.resize_percent(percent.max(1) as u32));
        });
        let w = wiring.clone();
        window.on_resize_lock_changed(move |lock| w.view(|c, _| c.resize_lock(lock)));
    }

    fn wire_drawing(&self, wiring: &Wiring) {
        let window = &self.window;
        let w = wiring.clone();
        window.on_act(move |id| {
            let id = id.to_string();
            w.command(move |c, _| c.control(&id));
        });
        let w = wiring.clone();
        window.on_key(move |text, shift, control| {
            if let Some(key) = Key::from_text(&text) {
                w.command(move |c, scale| c.key(key, shift, control, scale));
            }
        });
        let w = wiring.clone();
        window.on_pointer(move |kind, x, y| {
            let what = pointer_of(kind);
            let change = move |c: &mut Canvas, scale: f32| {
                let physical = |logical: f32| f64::from(logical) * f64::from(scale);
                c.pointer(what, physical(x), physical(y), scale);
                Asked::Nothing
            };
            // only a press ends a text being composed
            if what == Pointer::Down {
                w.command(change);
            } else {
                w.view(|c, scale| {
                    change(c, scale);
                });
            }
        });
        let w = wiring.clone();
        window.on_typed(move |typed| {
            if let Ok(mut canvas) = w.canvas.try_borrow_mut() {
                canvas.editor.set_text(typed.into());
            }
        });
        let canvas = Rc::clone(&self.canvas);
        window.on_composing(move |on| {
            if let Ok(mut canvas) = canvas.try_borrow_mut() {
                canvas.composing = on;
            }
        });
    }

    /// The bar's tooltips are drawn in this window.
    fn wire_tips(&self) {
        let tips = self.window.global::<Tips<'_>>();
        let weak = self.window.as_weak();
        tips.on_show(move |text, left, width| {
            if let Some(window) = weak.upgrade() {
                window.set_tip_text(text);
                window.set_tip_x(left + width / 2.0);
            }
        });
        let weak = self.window.as_weak();
        tips.on_hide(move || {
            if let Some(window) = weak.upgrade() {
                window.set_tip_text("".into());
            }
        });
    }
}
