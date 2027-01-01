//! Connects the window's callbacks to the session.

use slint::ComponentHandle;

use super::Session;
use crate::session::Close;
use crate::ui::{Pk, Qa};

fn index(value: i32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

impl Session {
    pub(in crate::session) fn wire(&self) {
        self.wire_board();
        self.wire_picker();
        self.wire_keys();
    }

    /// Runs on the session while it lasts; a panic closes the popup.
    fn caller(&self) -> impl Fn(&dyn Fn(&Session)) + Clone + 'static {
        let this = self.this.clone();
        move |run: &dyn Fn(&Session)| {
            if let Some(session) = this.upgrade() {
                session.contained(|| run(&session));
            }
        }
    }

    fn answerer(&self) -> impl Fn(&dyn Fn(&Session) -> bool) -> bool + Clone + 'static {
        let this = self.this.clone();
        move |run: &dyn Fn(&Session) -> bool| {
            let mut used = false;
            if let Some(session) = this.upgrade() {
                session.contained(|| used = run(&session));
            }
            used
        }
    }

    fn wire_board(&self) {
        let qa = self.ui.global::<Qa>();
        let with = self.caller();
        macro_rules! on {
            ($register:ident, |$s:ident $(, $arg:ident)*| $body:expr) => {
                let w = with.clone();
                qa.$register(move |$($arg),*| w(&|$s: &Session| $body));
            };
        }
        on!(on_filter_edited, |s, text| s.typed(&text));
        on!(on_clicked, |s, place, i, ctrl| s.clicked(place, i, ctrl));
        on!(on_pin_clicked, |s, row| s.pin_clicked(row));
        on!(on_context, |s, place, i, x, y| s.context(place, i, x, y));
        on!(on_drag_move, |s, place, i, x, y| s
            .drag_move(place, i, x, y));
        on!(on_drag_end, |s, cancel| s.drag_end(cancel));
        on!(on_view_chosen, |s, i| s.view_chosen(i));
        on!(on_letter_clicked, |s, i| s.letter_clicked(index(i)));
        on!(on_add_menu, |s| s.add_menu());
        on!(on_more_menu, |s| s.more_menu());
        on!(on_folder_menu, |s| s.folder_menu_clicked());
        on!(on_folder_add, |s| s.folder_add());
        on!(on_folder_rename, |s| s.folder_rename());
        on!(on_folder_close, |s| s.close_folder());
        on!(on_menu_chosen, |s, i| s.menu_chosen(index(i)));
        on!(on_menu_close, |s| s.close_menu());
        on!(on_named, |s| s.commit_name());
        on!(on_name_cancel, |s| s.cancel_name());
        on!(on_recent_clear_clicked, |s| s.recent_clear_asked());
        on!(on_recent_turn_off, |s| s.recent_off_asked());
        on!(on_empty_clicked, |s| s.empty_clicked());
        on!(on_settings_clicked, |s| s.open_settings());
        on!(on_open_app_clicked, |s| s.open_app_window());
        on!(on_invite_clicked, |s| s.invite_clicked());
        on!(on_import_clicked, |s| s.import());
        on!(on_rail_clicked, |s, row| s.rail_clicked(row));
        on!(on_card_cancel, |s| s.close_card());
        on!(on_card_primary, |s| s.card_primary());
        on!(on_card_remove, |s| s.card_remove());
        on!(on_card_window, |s, row| s.card_window(index(row)));
        on!(on_dismiss_error, |s| s.dismiss_error());
        on!(on_undo, |s| s.undo());
    }

    fn wire_picker(&self) {
        let pk = self.ui.global::<Pk>();
        let with = self.caller();
        macro_rules! on {
            ($register:ident, |$s:ident $(, $arg:ident)*| $body:expr) => {
                let w = with.clone();
                pk.$register(move |$($arg),*| w(&|$s: &Session| $body));
            };
        }
        on!(on_searched, |s, text| s.picker_search(&text));
        on!(on_step, |s, down| s.picker_step(down));
        on!(on_accept, |s| s.picker_choose(None));
        on!(on_row_clicked, |s, row| s.picker_choose(Some(index(row))));
        on!(on_target_chosen, |s, i| s.picker_target(index(i)));
        on!(on_browse, |s, folder| s.browse(folder));
        on!(on_done, |s| s.close_picker());
    }

    fn wire_keys(&self) {
        let qa = self.ui.global::<Qa>();
        let answer = self.answerer();
        let a = answer.clone();
        qa.on_filter_key(move |text, ctrl| a(&|s| s.filter_key(&text, ctrl)));
        let a = answer.clone();
        qa.on_board_key(move |text, ctrl| a(&|s| s.board_key(&text, ctrl)));
        let a = answer.clone();
        qa.on_shortcut(move |text, ctrl, alt, shift| a(&|s| s.shortcut(&text, ctrl, alt, shift)));
        qa.on_key(move |text, ctrl, other| answer(&|s| s.other_key(&text, ctrl, other)));
        let this = self.this.clone();
        self.ui.window().on_close_requested(move || {
            if let Some(session) = this.upgrade() {
                session.contained(|| session.close(Close::Restore));
            }
            slint::CloseRequestResponse::HideWindow
        });
    }
}
