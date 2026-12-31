//! The menu, the name box and what a drag shows.

use slint::ComponentHandle;
use tt_core::quick_access::{BoardSlot, DropTarget, FolderDrop, ItemRef, Rect, Target};

use super::{Cache, LINE, View, hue, icon_px, picture, set_rows, small};
use crate::state::{Drop, Sel, Source, State, Subject};
use crate::ui::{DragData, Icons, MenuData, MenuLine, NameData, Qa, QuickWindow};

const MENU_WIDTH: f32 = 254.0;
const MENU_LINE: f32 = 36.0;
const NAME_WIDTH: f32 = 160.0;
const GHOST: f32 = 42.0;
/// From the pointer to the ghost, sideways and down.
const GHOST_OFFSET: (f32, f32) = (14.0, 16.0);
/// The views row ends here: the chip that says what a release does is never covered.
const GHOST_TOP: f32 = 120.0;
const EDGE: f32 = 12.0;

impl View {
    pub(super) fn render_overlays(
        &self,
        ui: &QuickWindow,
        state: &State,
        icons: &Cache,
        scale: f32,
    ) {
        self.render_menu(ui, state);
        self.render_name(ui, state);
        render_drag(ui, state, icons, scale);
    }

    fn render_menu(&self, ui: &QuickWindow, state: &State) {
        let qa = ui.global::<Qa>();
        let Some(menu) = &state.menu else {
            set_rows(&self.menu, Vec::new());
            qa.set_menu(MenuData::default());
            return;
        };
        let lines = menu.entries.iter().map(|entry| MenuLine {
            label: entry.label.as_str().into(),
            id: entry.id.as_str().into(),
            enabled: entry.enabled,
            checked: entry.checked,
            swatch: entry.color.is_some(),
            hue: entry.color.map_or_else(Default::default, hue),
        });
        set_rows(&self.menu, lines.collect());
        let (width, height) = (qa.get_width(), qa.get_height());
        let main = width - if state.show_tools { 58.0 } else { 0.0 };
        let h = (menu.entries.len() as f32 * MENU_LINE + 16.0).min(height - 2.0 * EDGE);
        let x = if menu.x + MENU_WIDTH > main - EDGE {
            menu.x - MENU_WIDTH
        } else {
            menu.x
        };
        let y = if menu.y + h > height - EDGE {
            menu.y - h
        } else {
            menu.y
        };
        qa.set_menu(MenuData {
            shown: true,
            x: x.clamp(EDGE, (main - MENU_WIDTH - EDGE).max(EDGE)),
            y: y.clamp(EDGE, (height - h - EDGE).max(EDGE)),
            h,
            selected: small(menu.selected),
        });
    }

    fn render_name(&self, ui: &QuickWindow, state: &State) {
        let qa = ui.global::<Qa>();
        let subject = state.rename.map(|naming| naming.subject);
        let Some(subject) = subject else {
            *self.naming.borrow_mut() = None;
            qa.set_name(NameData::default());
            return;
        };
        if self.naming.replace(Some(subject)) != Some(subject) {
            let name = match subject {
                Subject::Item(at) => state.item(at).map(|item| item.display_name().to_owned()),
                Subject::Group(g) => state.board().groups.get(g).map(|g| g.name.clone()),
            };
            qa.set_name_text(name.unwrap_or_default().into());
        }
        let (middle, y) = name_place(&qa, state, subject);
        let (left, right) = if state.listing() {
            (EDGE, qa.get_width() - EDGE)
        } else {
            let left = state.metrics().side;
            (left, left + state.board_width())
        };
        let w = NAME_WIDTH.min(right - left);
        qa.set_name(NameData {
            shown: true,
            x: (middle - w / 2.0).clamp(left, (right - w).max(left)),
            y: y.clamp(EDGE, qa.get_height() - 44.0),
            w,
        });
    }
}

/// Where the ghost of a drag goes: below and beside the pointer, inside the popup, and on
/// the other side of the pointer where there is no room.
pub(crate) fn ghost_place(x: f32, y: f32, width: f32, height: f32) -> (f32, f32) {
    let (dx, dy) = GHOST_OFFSET;
    let right = x + dx;
    let left = if right + GHOST > width - 4.0 {
        x - dx - GHOST
    } else {
        right
    };
    (
        left.max(4.0),
        (y + dy).max(GHOST_TOP).min(height - GHOST - 4.0),
    )
}

/// A tile or a member as it lies on the popup.
fn on_popup(state: &State, scroll: f32, rect: Rect) -> Rect {
    Rect::new(
        state.metrics().side + rect.x,
        state.board_y() + scroll + rect.y,
        rect.width,
        rect.height,
    )
}

fn name_place(qa: &Qa<'_>, state: &State, subject: Subject) -> (f32, f32) {
    if state.listing() {
        let sel = match subject {
            Subject::Item(at) => Sel::pin(at),
            Subject::Group(g) => Sel::folder(g),
        };
        let at = state
            .rows()
            .iter()
            .position(|row| row.sel() == Some(sel.clone()));
        let y = 125.0 + at.unwrap_or(0) as f32 * LINE + qa.get_list_scroll() + 6.0;
        return (70.0 + NAME_WIDTH / 2.0, y);
    }
    let in_panel = |at: ItemRef| {
        let (_, layout) = state.panel().filter(|(g, _)| state.open == Some(*g))?;
        let rect = *layout.tiles.get(at.item)?;
        let x = layout.panel.x + 12.0 + rect.x + rect.width / 2.0;
        let y = layout.panel.y + 54.0 + qa.get_folder_scroll() + rect.y + 58.0;
        Some((x, y))
    };
    match subject {
        Subject::Group(g) if state.open == Some(g) => state.panel().map_or((0.0, 0.0), |(_, l)| {
            (l.panel.x + 30.0 + NAME_WIDTH / 2.0, l.panel.y + 13.0)
        }),
        Subject::Item(at) if state.open == Some(at.group) => in_panel(at).unwrap_or_default(),
        subject => {
            let slot = match subject {
                Subject::Group(g) => BoardSlot::Folder(g),
                Subject::Item(at) => BoardSlot::Pin(at),
            };
            let tiles = state.tiles();
            let found = tiles.tiles.iter().find(|(s, _)| *s == slot);
            found.map_or((0.0, 0.0), |(_, rect)| {
                let rect = on_popup(state, qa.get_scroll(), *rect);
                let x = rect.x + rect.width / 2.0;
                (x, rect.y + state.metrics().text_y - 4.0)
            })
        }
    }
}

fn render_drag(ui: &QuickWindow, state: &State, icons: &Cache, scale: f32) {
    let qa = ui.global::<Qa>();
    let Some(drag) = state.drag.as_ref().filter(|drag| !drag.cancelled) else {
        qa.set_drag(DragData::default());
        return;
    };
    let glyphs = ui.global::<Icons>();
    let side = icon_px(state.metrics().icon, scale);
    let target = match &drag.source {
        Source::Tile(BoardSlot::Pin(at)) | Source::Member(at) => {
            state.item(*at).map(|item| item.target.clone())
        }
        Source::Tile(BoardSlot::Folder(g)) => state
            .board()
            .groups
            .get(*g)
            .and_then(|group| group.items.first())
            .map(|item| item.target.clone()),
        Source::App(id) => Some(Target::App(id.clone())),
    };
    let size = match drag.source {
        Source::App(_) => icon_px(super::ROW_ICON, scale),
        _ => side,
    };
    let (icon, _, colorize) = target.map_or_else(Default::default, |target| {
        picture(&glyphs, state, &target, icons, size)
    });
    let (x, y) = ghost_place(drag.x, drag.y, qa.get_width(), qa.get_height());
    let mut data = DragData {
        active: true,
        icon,
        colorize,
        x,
        y,
        on_pinned: drag.drop == Drop::Pinned,
        ..DragData::default()
    };
    let scroll = qa.get_scroll();
    match drag.drop {
        Drop::Board(
            DropTarget::InsertBefore {
                line_x,
                line_y,
                line_h,
                ..
            }
            | DropTarget::InsertAfter {
                line_x,
                line_y,
                line_h,
                ..
            },
        ) => {
            let at = on_popup(state, scroll, Rect::new(line_x, line_y, 0.0, line_h));
            (data.line, data.line_x, data.line_y, data.line_h) = (true, at.x, at.y, at.height);
        }
        Drop::Board(DropTarget::GroupWith { slot } | DropTarget::AddToFolder { slot }) => {
            if let Some((_, rect)) = state.tiles().tiles.get(slot) {
                let at = on_popup(state, scroll, *rect);
                data.rim = true;
                (data.rim_x, data.rim_y) = (at.x, at.y);
                (data.rim_w, data.rim_h) = (at.width, at.height);
            }
        }
        Drop::Folder(
            FolderDrop::InsertBefore {
                line_x,
                line_y,
                line_h,
                ..
            }
            | FolderDrop::InsertAfter {
                line_x,
                line_y,
                line_h,
                ..
            },
        ) => {
            (data.line, data.line_x, data.line_y, data.line_h) = (true, line_x, line_y, line_h);
        }
        _ => {}
    }
    qa.set_drag(data);
}
