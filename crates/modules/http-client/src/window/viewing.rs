//! The response in the shared viewer: rendering and searching on the worker, copying and saving.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use slint::ComponentHandle;
use tt_http::decode::{self, Text};
use tt_win::file_dialog::{Filter, Request};

use super::desktop::{Reply, SaveTo};
use super::state::{RES_BODY, RES_COOKIES, RES_TIMELINE, Rendered, View};
use super::{Inner, SAVE_FAILED};
use crate::response::show::{self, PRETTY_LIMIT, ViewKind};
use crate::response::{Outcome, find};
use crate::ui::HttpData;
use crate::viewer::{Content, Document, Side};

fn kind(res_tab: usize, raw: bool) -> ViewKind {
    match res_tab {
        RES_BODY if raw => ViewKind::Raw,
        RES_BODY => ViewKind::Pretty,
        super::state::RES_HEADERS => ViewKind::Headers,
        _ => ViewKind::Sent,
    }
}

fn extension(outcome: &Outcome) -> &'static str {
    let media = outcome
        .header("Content-Type")
        .and_then(|t| t.split(';').next())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match media.as_str() {
        "text/html" => "html",
        "text/plain" => "txt",
        "text/csv" => "csv",
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        m if m.ends_with("json") => "json",
        m if m.ends_with("xml") => "xml",
        _ => "bin",
    }
}

impl Inner {
    pub(crate) fn wire_viewer(&self) {
        let ui = self.ui.as_weak();
        self.viewer.on_change(move |view| {
            if let Some(ui) = ui.upgrade() {
                ui.global::<HttpData<'_>>().set_view(view);
            }
        });
        let me = self.me.clone();
        self.viewer.on_copy(move |text| {
            Self::run(&me, |window| {
                let private = window
                    .state
                    .borrow()
                    .current()
                    .outcome()
                    .is_some_and(|o| o.holds_secret(&text));
                window.services.desktop.copy(text, private);
            });
        });
        let me = self.me.clone();
        self.viewer.on_background(move |job| {
            Self::run(&me, |window| {
                let cancelled = job.cancel_flag();
                let index = window.job(
                    move || {
                        (!cancelled.load(Ordering::Relaxed))
                            .then(|| job.run())
                            .flatten()
                    },
                    |window, indexed| {
                        if let Some(indexed) = indexed {
                            window.viewer.install(indexed);
                        }
                    },
                );
                window.services.desktop.run(index);
            });
        });
    }

    /// Builds the viewer's text when the tab, the response or the view changed.
    pub(crate) fn render(&self) {
        if self.render_stream() {
            return;
        }
        {
            // the stream is over: what the viewer holds is not the response
            let shown = self.state.borrow_mut().stream_shown.take();
            if shown.is_some() {
                self.viewer.set_content(None);
                self.ui.global::<HttpData<'_>>().set_stream_behind(false);
            }
        }
        if self.render_picture() {
            if self.state.borrow_mut().rendered.take().is_some() {
                self.viewer.set_content(None);
            }
            return;
        }
        let wanted = {
            let state = self.state.borrow();
            let tab = state.current();
            // the cookie table stands in the viewer's place
            tab.outcome()
                .filter(|_| !matches!(tab.res_tab, RES_COOKIES | RES_TIMELINE))
                .map(|outcome| {
                    let key = (tab.key, tab.serial, tab.res_tab, tab.view == View::Raw);
                    (key, outcome.clone())
                })
        };
        let Some((key, outcome)) = wanted else {
            if self.state.borrow_mut().rendered.take().is_some() {
                self.viewer.set_content(None);
            }
            return;
        };
        {
            let mut state = self.state.borrow_mut();
            if state.rendered.as_ref().is_some_and(|r| r.key == key) {
                return;
            }
            state.rendered = Some(Rendered {
                key,
                document: None,
                note: String::new(),
                hits: Arc::default(),
                more: false,
                current: 0,
            });
        }
        self.viewer.set_content(None);
        let kind = kind(key.2, key.3);
        let job = self.job(
            move || {
                let flag = AtomicBool::new(false);
                let shown = show::view(&outcome, kind, &flag);
                let text: Arc<str> = shown.text.into();
                (Document::new(text, shown.language, &flag), shown.note)
            },
            move |window, (document, note)| {
                {
                    let mut state = window.state.borrow_mut();
                    let Some(rendered) = state.rendered.as_mut().filter(|r| r.key == key) else {
                        return;
                    };
                    rendered.note = note;
                    rendered.document = document.clone();
                }
                window.viewer.set_content(
                    document
                        .filter(|d| !d.text().is_empty())
                        .map(Content::plain),
                );
                if window.state.borrow().find.open {
                    window.search();
                }
                window.sync();
            },
        );
        self.services.desktop.run(job);
    }

    pub(crate) fn open_find(&self) -> bool {
        let mut state = self.state.borrow_mut();
        if state.current().outcome().is_none() || state.history.open {
            return false;
        }
        state.find.open = true;
        state.find.serial += 1;
        state.pane = 1;
        true
    }

    /// Searches the shown text again and paints the hits.
    pub(crate) fn search(&self) {
        let (document, needle, key) = {
            let state = self.state.borrow();
            let Some(rendered) = &state.rendered else {
                return;
            };
            let Some(document) = rendered.document.clone() else {
                return;
            };
            (document, state.find.text.clone(), rendered.key)
        };
        let searched = needle.clone();
        let job = self.job(
            move || {
                let (hits, more) = find::search(&document, &searched, &AtomicBool::new(false));
                (document, Arc::new(hits), more)
            },
            move |window, (document, hits, more)| {
                {
                    let mut state = window.state.borrow_mut();
                    // a newer keystroke or another view has its own search
                    if state.find.text != needle {
                        return;
                    }
                    let Some(rendered) = state.rendered.as_mut().filter(|r| r.key == key) else {
                        return;
                    };
                    rendered.hits = hits.clone();
                    rendered.more = more;
                    rendered.current = 0;
                }
                if !document.text().is_empty() {
                    window
                        .viewer
                        .set_content(Some(find::content(document, hits)));
                }
                window.reveal_hit();
                window.sync();
            },
        );
        self.services.desktop.run(job);
    }

    fn reveal_hit(&self) {
        let found = {
            let state = self.state.borrow();
            state.rendered.as_ref().and_then(|r| {
                let document = r.document.as_ref()?;
                let hit = r.hits.get(r.current)?;
                Some((hit.0, find::column(document, hit)))
            })
        };
        if let Some((line, column)) = found {
            self.viewer.reveal(Side::Left, line, column);
        }
    }

    pub(crate) fn find_step(&self, by: isize) -> bool {
        {
            let mut state = self.state.borrow_mut();
            let Some(rendered) = &mut state.rendered else {
                return false;
            };
            let count = rendered.hits.len() as isize;
            if count == 0 {
                return true;
            }
            rendered.current = (rendered.current as isize + by).rem_euclid(count) as usize;
        }
        self.reveal_hit();
        true
    }

    pub(crate) fn copy_headers(&self) -> bool {
        let text = self.state.borrow().current().outcome().map(|outcome| {
            let text = show::headers_text(outcome);
            let private = outcome.holds_secret(&text);
            (text, private)
        });
        if let Some((text, private)) = text {
            self.services.desktop.copy(text, private);
        }
        true
    }

    pub(crate) fn copy_body(&self) -> bool {
        let Some(outcome) = self.state.borrow().current().outcome().cloned() else {
            return true;
        };
        if outcome.body.len() > PRETTY_LIMIT {
            self.toast("Too large to copy. Save it instead.");
            return true;
        }
        let job = self.job(
            move || {
                let bytes = outcome.body.read(usize::MAX).map_err(|_| ())?;
                match decode::text(&bytes, outcome.header("Content-Type")) {
                    Text::Binary => Ok(None),
                    Text::Text { text, .. } => {
                        let private = outcome.holds_secret(&text);
                        Ok(Some((text, private)))
                    }
                }
            },
            |window, read: Result<Option<(String, bool)>, ()>| match read {
                Ok(Some((text, private))) => window.services.desktop.copy(text, private),
                Ok(None) => window.toast("Binary data. Save it to look at it."),
                Err(()) => window.toast("Couldn't copy. Try again."),
            },
        );
        self.services.desktop.run(job);
        true
    }

    pub(crate) fn save_response(&self) -> bool {
        let Some(outcome) = self.state.borrow().current().outcome().cloned() else {
            return true;
        };
        let token = self.number();
        let extension = extension(&outcome);
        self.state.borrow_mut().saving = Some((token, outcome));
        let request = Request {
            filters: vec![Filter {
                name: "All files".to_owned(),
                pattern: "*.*".to_owned(),
            }],
            file_name: format!("response.{extension}"),
            default_extension: extension.to_owned(),
        };
        self.services
            .desktop
            .save_file(token, request, self.ui.window());
        true
    }

    pub(crate) fn save_to(&self, token: u64, target: Option<Box<dyn SaveTo>>) {
        let Err(target) = self.target_chosen(token, target) else {
            return;
        };
        let report_text = self
            .state
            .borrow_mut()
            .report_saving
            .take_if(|(wanted, _)| *wanted == token);
        if let Some((_, text)) = report_text {
            if let Some(target) = target {
                self.write_saved(move || target.write(text.as_bytes()));
            }
            return;
        }
        let saving = self
            .state
            .borrow_mut()
            .saving
            .take_if(|(wanted, _)| *wanted == token);
        let (Some((_, outcome)), Some(target)) = (saving, target) else {
            return;
        };
        self.write_saved(move || {
            outcome
                .body
                .read(usize::MAX)
                .and_then(|bytes| target.write(&bytes))
        });
    }

    /// Writes what the save dialog chose a place for, off the UI thread.
    fn write_saved(&self, write: impl FnOnce() -> std::io::Result<()> + Send + 'static) {
        let report = self.services.desktop.reporter();
        self.services.desktop.disk(Box::new(move || {
            let saved = write();
            report(Reply::Window(Box::new(move |window| match saved {
                Ok(()) => window.toast("Saved"),
                Err(error) => {
                    tracing::warn!(kind = %error.kind(), "not saved");
                    window.services.context.show_notice(SAVE_FAILED);
                }
            })));
        }));
    }
}
