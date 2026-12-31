//! The pure side of the window switcher: which windows are listed and in what order, the
//! hold and search state machine, selection moves, texts and layout geometry.

mod layout;
mod list;
mod listing;
mod session;
pub mod text;

pub use layout::{Frame, Kind, Layout, Pane, PixelRect, RectF, Row, Scroll, fit_preview};
pub use list::{App, Column, View, Window, WindowList};
pub use listing::{RawWindow, Snapshot, app_identity, app_name, listed, short_title};
pub use session::{Arrow, Effect, Event, Mode, Open, Session, SwitchFailure};
