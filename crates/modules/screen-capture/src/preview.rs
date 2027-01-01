//! The preview window: zoom, overview, the joins to check, drawing and cropping, and the
//! outputs.

mod crop;
mod draw;
mod edit;
mod paint;
mod resize;
mod view;
mod wire;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::window::Theme as TitleTheme;
use slint::{ComponentHandle, LogicalSize, PhysicalPosition};
use tt_core::Appearance;
use tt_core::capture::Rect;
use tt_core::capture::document::Document;
use tt_ui::{apply_theme, release_modifiers};
use tt_win::focus::Target;
use tt_win::text_raster::GdiText;

use crate::annotate::{Editor, Prefs, Tool};
use crate::render::Tracker;
use crate::shot::Shot;
use crate::ui::{PreviewWindow, Tokens};
use crop::CropFrame;
use edit::{Asked, Panning};
use paint::Tiles;
use resize::Sizing;
use view::{Overview, Places, View};

/// The window's logical size.
const SIZE: (f32, f32) = (900.0, 650.0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewEvent {
    Copy,
    Save,
    Drag,
    Pin,
    /// Read text or a QR code in the picture as it is now.
    Read,
    /// Open the Screen Capture settings page while keeping the editor open.
    OpenSettings,
    /// Close the window; nothing would be lost.
    Close,
    /// Close the window and give up the drawings no output has.
    Discard,
}

/// What the pointer and the keys do.
enum Mode {
    Draw,
    Crop(CropFrame),
    Resize(Sizing),
}

/// What the preview keeps to draw its picture.
struct Canvas {
    shot: Shot,
    /// Holds the drawings and the crop; the pixels are the shot's.
    editor: Editor,
    mode: Mode,
    /// The hand is the tool: dragging looks around.
    hand: bool,
    panning: Option<Panning>,
    /// What the tiles were last brought up to.
    tracker: Tracker,
    /// The crop the view was made for.
    crop: Rect,
    view: View,
    places: Places,
    tiles: Tiles,
    overview: Overview,
    overview_pixels: Vec<u8>,
    /// The logical size the overview was painted for.
    overview_room: (u32, u32),
    /// Drawn places the overview does not show yet.
    stale: Vec<Rect>,
    /// What the outputs have.
    saved: Document,
    /// An input method holds text.
    composing: bool,
    /// The text box on screen.
    text_serial: Option<u64>,
}

impl Canvas {
    fn new(shot: Shot, mut prefs: Prefs) -> Self {
        let crop = shot.document.crop();
        let picture = shot.document.output_size();
        // cropping is a mode here, not a tool to start with
        if prefs.tool == Tool::Crop {
            prefs.tool = Tool::default();
        }
        let editor = Editor::over(
            Arc::clone(&shot.base),
            shot.document.clone(),
            Box::new(GdiText),
            prefs,
        );
        let mut view = View::new(picture, (1, 1), 0);
        view.factor = draw::factor(crop, picture);
        let places = Places::new(&shot.marks, crop.top() as u32, crop.height).scaled(view.factor.1);
        let mut canvas = Self {
            editor,
            mode: Mode::Draw,
            // looking through a long picture comes first
            hand: shot.long,
            panning: None,
            tracker: Tracker::default(),
            crop,
            view,
            places,
            tiles: Tiles::default(),
            overview: Overview::new(picture, (1, 1)),
            overview_pixels: Vec::new(),
            overview_room: (0, 0),
            stale: Vec::new(),
            saved: shot.document.clone(),
            composing: false,
            text_serial: None,
            shot,
        };
        // the drawings it came with are not news
        canvas.follow();
        canvas.stale.clear();
        canvas
    }

    /// Drawings, a crop or a size that no output has.
    fn unsaved(&self) -> bool {
        !crate::output::same(self.editor.document(), &self.saved)
    }

    /// Copy or Save: the text being typed is part of it.
    fn output(&mut self, asked: Asked) -> Asked {
        self.editor.end_text();
        asked
    }
}

pub(crate) struct Preview {
    window: PreviewWindow,
    canvas: Rc<RefCell<Canvas>>,
    events: Rc<dyn Fn(PreviewEvent)>,
}

impl Preview {
    /// A window that is not shown yet. `events` is called later, never from inside a callback of
    /// the window.
    pub(crate) fn new(
        shot: Shot,
        appearance: &Appearance,
        prefs: Prefs,
        events: impl Fn(PreviewEvent) + 'static,
    ) -> Result<Self, slint::PlatformError> {
        let window = PreviewWindow::new()?;
        apply_theme!(&window, appearance);
        window.set_window_title(if shot.long {
            "Scrolling capture".into()
        } else {
            "Capture preview".into()
        });
        let warnings: Vec<slint::SharedString> = crate::output::warning_texts(shot.warnings)
            .into_iter()
            .map(Into::into)
            .collect();
        window.set_warnings(slint::ModelRc::new(slint::VecModel::from(warnings)));
        let canvas = Canvas::new(shot, prefs);
        draw::set_texts(&window, &canvas);
        let preview = Self {
            window,
            canvas: Rc::new(RefCell::new(canvas)),
            events: Rc::new(events),
        };
        preview.wire();
        Ok(preview)
    }

    #[cfg(test)]
    pub(crate) fn window(&self) -> &PreviewWindow {
        &self.window
    }

    #[cfg(test)]
    pub(crate) fn view(&self) -> View {
        self.canvas.borrow().view
    }

    pub(crate) fn set_theme(&self, appearance: &Appearance) {
        apply_theme!(&self.window, appearance);
        let title = if appearance.dark {
            TitleTheme::Dark
        } else {
            TitleTheme::Light
        };
        self.window
            .window()
            .with_winit_window(|native| native.set_theme(Some(title)));
    }

    /// Shows the window in the middle of the capture's monitor and gives it the keyboard.
    pub(crate) fn show(&self, appearance: &Appearance) -> Result<(), slint::PlatformError> {
        let place = self.canvas.borrow().shot.place;
        let scale = place.dpi as f32 / 96.0;
        let fits = |logical: f32, work: u32| logical.min(work as f32 / scale - 2.0 * 16.0);
        let size = LogicalSize::new(
            fits(SIZE.0, place.work.width),
            // the title bar is part of the window
            fits(
                SIZE.1,
                place.work.height.saturating_sub((32.0 * scale) as u32),
            ),
        );
        self.window.window().set_size(size);
        let middle = |start: i64, length: u32, logical: f32| {
            (start + (i64::from(length) - (logical * scale).round() as i64).max(0) / 2) as i32
        };
        self.window.window().set_position(PhysicalPosition::new(
            middle(place.work.left(), place.work.width, size.width),
            middle(place.work.top(), place.work.height, size.height),
        ));
        self.window.show()?;
        self.window.invoke_grab_focus();
        self.refresh();
        let appearance = *appearance;
        crate::native::when_made(&self.window, move |window, handle| {
            tt_win::dpi_drag::keep_steady_when_dragged(handle);
            let title = if appearance.dark {
                TitleTheme::Dark
            } else {
                TitleTheme::Light
            };
            window
                .window()
                .with_winit_window(|native| native.set_theme(Some(title)));
            activate(handle);
            window.invoke_resized();
        });
        Ok(())
    }

    /// "A second Preview focuses it."
    pub(crate) fn focus(&self) {
        self.window.window().set_minimized(false);
        if let Some(handle) = self.handle() {
            activate(handle);
        }
        self.window.invoke_grab_focus();
    }

    pub(crate) fn handle(&self) -> Option<isize> {
        crate::native::handle(self.window.window())
    }

    pub(crate) fn slint_window(&self) -> slint::Weak<PreviewWindow> {
        self.window.as_weak()
    }

    /// The line at the right of the footer.
    pub(crate) fn set_status(&self, text: &str, error: bool) {
        self.window.set_status(text.into());
        self.window.set_status_error(error);
    }

    /// What closing the window does.
    #[cfg(test)]
    pub(crate) fn close(&self) {
        self.window.invoke_dismiss();
    }

    /// The crop and the drawings, with the text being typed.
    pub(crate) fn document(&self) -> Document {
        let mut canvas = self.canvas.borrow_mut();
        canvas.editor.end_text();
        let document = canvas.editor.document().clone();
        drop(canvas);
        self.refresh();
        document
    }

    /// An output now holds `document`.
    pub(crate) fn saved_as(&self, document: &Document) {
        self.canvas.borrow_mut().saved = document.clone();
    }

    /// Whether drawings would be lost by closing.
    pub(crate) fn is_unsaved(&self) -> bool {
        self.canvas.borrow().unsaved()
    }

    /// The tool, colour and width, to start the next preview with.
    pub(crate) fn prefs(&self) -> Prefs {
        self.canvas.borrow().prefs()
    }

    /// Paints what the window shows now.
    pub(crate) fn refresh(&self) {
        refresh(&self.window, &mut self.canvas.borrow_mut());
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        release_modifiers(self.window.window());
        if let Err(error) = self.window.hide() {
            tracing::warn!(%error, "the capture preview was not hidden");
        }
    }
}

fn activate(handle: isize) {
    // not winit's `focus_window`: it injects an Alt press that can stay down
    if !Target::from_window(handle).is_some_and(|target| target.activate()) {
        tracing::debug!("the capture preview did not get the keyboard");
    }
}

fn refresh(window: &PreviewWindow, canvas: &mut Canvas) {
    draw::refresh(window, canvas);
}

/// `1,210 × 6,420`
pub(crate) fn size_text(width: u32, height: u32) -> String {
    format!("{} × {}", grouped(width), grouped(height))
}

fn grouped(number: u32) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}
