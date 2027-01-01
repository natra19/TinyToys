//! What the overlay and the chrome show for the state, and the finished shot.

use tt_core::capture::Rect;
use tt_core::capture::geometry::CORNERS_ONLY_BELOW;
use tt_core::capture::names::Stamp;
use tt_win::capture_overlay::{Cursor, Escape, Handles, Outline, Selection as Box, View};

use super::{Drag, Failure, Flow, LastRegion, Mode, Stage};
use crate::annotate::Editor;
use crate::pick::{ScreenPick, filter_windows};
use crate::shot::{Place, Shot};
use crate::toolbar::{Bar, Chrome, Panel, ScreenPicker, Strip, WindowPicker};

impl Flow {
    pub(crate) fn view(&self) -> View {
        let mut view = View {
            escape: Escape::Reported,
            ..View::default()
        };
        let selected = self.selection.as_ref().map(|s| s.rect);
        match &self.stage {
            Stage::Pick {
                press, dragging, ..
            } => {
                view.magnifier = (self.mode != Mode::Screen).then_some(self.pointer);
                if self.mode == Mode::Screen {
                    view.cursor = Cursor::Arrow;
                }
                if !self.delay_menu
                    && !(self.mode == Mode::Screen && !self.screen_ticked.is_empty())
                {
                    view.escape = Escape::Closes;
                }
                match press {
                    Some(start) if *dragging => {
                        view.selection = Some(Box {
                            rect: Rect::spanning(*start, self.pointer),
                            handles: Handles::Hidden,
                        });
                    }
                    _ => {
                        if self.mode == Mode::Screen && !self.screen_ticked.is_empty() {
                            view.outlines = self.ticked_outlines();
                            view.outline = self.extra_screen_outline();
                        } else {
                            view.outline = self.outline();
                        }
                    }
                }
            }
            Stage::Selected { drag } => {
                view.selection = selected.map(|rect| Box {
                    rect,
                    handles: self.handles(rect),
                });
                view.masked = self.hidden_monitors();
                view.magnifier = matches!(drag, Some(Drag::Resize(_))).then_some(self.pointer);
                view.cursor = self.selected_cursor(*drag);
            }
            Stage::Annotate => {
                let editor = self.editor.as_ref();
                view.selection = editor
                    .and_then(Editor::cropping)
                    .or(selected)
                    .map(|rect| Box {
                        rect,
                        handles: Handles::Hidden,
                    });
                view.masked = self.hidden_monitors();
                view.outline = editor.and_then(Editor::marked).map(|rect| Outline {
                    rect,
                    label: String::new(),
                });
                view.cursor = editor.map_or(Cursor::Cross, Editor::cursor);
            }
        }
        if self.discard.is_some() {
            view.cursor = Cursor::Arrow;
            view.magnifier = None;
        }
        view
    }

    fn ticked_outlines(&self) -> Vec<Outline> {
        self.screen_ticked
            .iter()
            .filter_map(|&i| self.screen_map.tiles.get(i))
            .map(|tile| Outline {
                rect: tile.bounds(),
                label: format!("Screen {} \u{b7} {}", tile.number, tile.size_text()),
            })
            .collect()
    }

    /// Outline for a hovered or focused screen that is not already ticked.
    fn extra_screen_outline(&self) -> Option<Outline> {
        match self.screen_hover.unwrap_or(self.screen_focus) {
            ScreenPick::Monitor(i) if !self.screen_ticked.contains(&i) => {
                let tile = self.screen_map.tiles.get(i)?;
                Some(Outline {
                    rect: tile.bounds(),
                    label: format!("Screen {} \u{b7} {}", tile.number, tile.size_text()),
                })
            }
            ScreenPick::All if self.screen_hover == Some(ScreenPick::All) => Some(Outline {
                rect: self.bounds,
                label: format!("All screens \u{b7} {}", self.screen_map.all_size_text()),
            }),
            _ => None,
        }
    }

    fn outline(&self) -> Option<Outline> {
        if self.mode == Mode::Screen {
            return match self.screen_hover.unwrap_or(self.screen_focus) {
                ScreenPick::Monitor(i) => {
                    let tile = self.screen_map.tiles.get(i)?;
                    Some(Outline {
                        rect: tile.bounds(),
                        label: format!("Screen {} \u{b7} {}", tile.number, tile.size_text()),
                    })
                }
                ScreenPick::All => Some(Outline {
                    rect: self.bounds,
                    label: format!("All screens \u{b7} {}", self.screen_map.all_size_text()),
                }),
            };
        }
        let window = if self.mode == Mode::Window {
            self.window_hover
                .and_then(|id| self.window_by_id(id))
                .or_else(|| self.window_at(self.pointer))
        } else {
            self.window_at(self.pointer)
        }?;
        let rect = window.bounds.intersect(self.bounds)?;
        let size = format!("{} \u{d7} {}", rect.width, rect.height);
        let label = if window.title.is_empty() {
            size
        } else {
            let title: String = window.title.chars().take(48).collect();
            format!("{title} \u{b7} {size}")
        };
        Some(Outline { rect, label })
    }

    fn handles(&self, rect: Rect) -> Handles {
        if self.locked() {
            Handles::Hidden
        } else if rect.width.min(rect.height) < self.scaled(CORNERS_ONLY_BELOW, rect.origin) {
            Handles::Corners
        } else {
            Handles::All
        }
    }

    fn selected_cursor(&self, drag: Option<Drag>) -> Cursor {
        use tt_core::capture::geometry::Handle;
        let inside = self
            .selection
            .as_ref()
            .is_some_and(|s| s.rect.contains(self.pointer));
        if self.locked() {
            return Cursor::Arrow;
        }
        let handle = match drag {
            Some(Drag::Resize(handle)) => Some(handle),
            Some(Drag::Move { .. }) => return Cursor::Move,
            None => self.handle_under(self.pointer),
        };
        match handle {
            Some(Handle::Top | Handle::Bottom) => Cursor::SizeNorthSouth,
            Some(Handle::Left | Handle::Right) => Cursor::SizeWestEast,
            Some(Handle::TopLeft | Handle::BottomRight) => Cursor::SizeNorthWestSouthEast,
            Some(Handle::TopRight | Handle::BottomLeft) => Cursor::SizeNorthEastSouthWest,
            None if inside => Cursor::Move,
            None => Cursor::Cross,
        }
    }

    pub(crate) fn chrome(&self) -> Chrome {
        let mut chrome = Chrome::default();
        match &self.stage {
            Stage::Pick { press, .. } => {
                // Out of the way while an area is being dragged (Screen mode never drags).
                if press.is_none() || self.mode == Mode::Screen {
                    chrome.strip = Some(self.strip());
                    if self.mode != Mode::Screen {
                        let hovered = if self.mode == Mode::Window {
                            self.window_hover
                                .and_then(|id| self.window_by_id(id))
                                .or_else(|| self.window_at(self.pointer))
                        } else {
                            self.window_at(self.pointer)
                        };
                        chrome.panel = self.panel(hovered.filter(|w| w.blocked));
                    }
                    if self.mode == Mode::Screen
                        && self.screen_map.tiles.len() > 1
                        && let Some(thumbs) = &self.screen_thumbs
                    {
                        chrome.screen_picker = Some(ScreenPicker {
                            monitor: self.monitor(self.pointer),
                            map: self.screen_map.clone(),
                            active: self.screen_hover.unwrap_or(self.screen_focus),
                            ticked: self.screen_ticked.clone(),
                            thumbs: std::sync::Arc::clone(thumbs),
                        });
                    }
                    if self.mode == Mode::Window {
                        let active = self
                            .window_hover
                            .or_else(|| self.window_at(self.pointer).map(|w| w.id));
                        chrome.window_picker = Some(WindowPicker {
                            monitor: self.monitor(self.pointer),
                            windows: filter_windows(self.desk.windows(), &self.gone, ""),
                            active,
                        });
                    }
                }
                if self.delay_menu {
                    chrome.delay_menu = Some(self.monitor(self.pointer));
                }
            }
            Stage::Selected { drag } => {
                if let (None, Some(selection)) = (drag, &self.selection) {
                    let anchor = self.anchor(selection.rect);
                    chrome.bar = Some(if self.mode == super::Mode::Record {
                        Bar::Record(anchor, self.choices, self.video)
                    } else {
                        Bar::Selected(anchor, self.hidden_monitors().is_empty())
                    });
                    if selection.blocked {
                        chrome.panel = Some(Panel::protected(self.anchor(selection.rect)));
                    }
                }
            }
            Stage::Annotate => {
                if let (Some(editor), Some(selection)) = (&self.editor, &self.selection) {
                    if !editor.dragging() {
                        chrome.bar = Some(Bar::Annotate(
                            self.anchor(selection.rect),
                            editor.controls(),
                        ));
                    }
                    chrome.text = editor.text_box();
                }
            }
        }
        if let (Some(message), None) = (self.message, &chrome.panel) {
            let monitor = self.monitor(self.pointer);
            chrome.panel = Some(Panel::message(message, monitor));
        }
        if self.discard.is_some() {
            let rect = self.selection.as_ref().map_or(self.bounds, |s| s.rect);
            chrome.dialog = Some(self.anchor(rect));
        }
        chrome
    }

    /// `rect` with the monitor its bottom right corner is on.
    fn anchor(&self, rect: Rect) -> crate::toolbar::Anchor {
        let corner = tt_core::capture::Point {
            x: (rect.right() - 1) as i32,
            y: (rect.bottom() - 1) as i32,
        };
        crate::toolbar::Anchor {
            rect,
            monitor: self.monitor(corner),
        }
    }

    fn strip(&self) -> Strip {
        Strip {
            mode: self.mode,
            monitor: self.monitor(self.pointer),
            avoid: self.by_keys.then_some(self.pointer),
            has_last: self.last_region.is_some(),
            show_settings: true,
        }
    }

    fn panel(&self, blocked: Option<super::WindowInfo>) -> Option<Panel> {
        let window = blocked?;
        let rect = window.bounds.intersect(self.bounds)?;
        Some(Panel::protected(self.anchor(rect)))
    }

    /// The area to remember as the last region, including any masked screen set.
    pub(crate) fn region(&self) -> Option<LastRegion> {
        self.selection.as_ref().map(|s| LastRegion {
            rect: s.rect,
            screens: s.screens.clone(),
        })
    }

    /// The selection with its drawings, to hand to the output.
    pub(crate) fn shot(&mut self, taken: Stamp) -> Result<Shot, Failure> {
        if let Some(editor) = &mut self.editor {
            editor.end_text();
        }
        let selection = self.selection.as_ref().ok_or(Failure::Memory)?;
        let rect = selection.rect;
        let monitor = self.monitor(rect.origin);
        let place = Place {
            work: monitor.work,
            dpi: monitor.dpi,
        };
        let shot = if let Some(editor) = &mut self.editor {
            editor.shot(rect, taken, place)?
        } else {
            let base = match (&selection.window, &selection.screens) {
                (Some(window), _) => window.clone(),
                (None, Some(allowed)) => self.desk.picture_from(rect, allowed)?,
                (None, None) => self.desk.picture(rect)?,
            };
            Shot::new(base, taken, place).ok_or(Failure::Memory)?
        };
        Ok(Shot {
            at: Some(rect),
            ..shot
        })
    }
}
