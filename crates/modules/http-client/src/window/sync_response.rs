//! The response side of the window, its find bar and its dialogs.

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use tt_win::http::Phase;

use super::Inner;
use super::state::{Dialog, Response, Session, State};
use super::sync::strings;
use crate::jobs::exchange::version_text;
use crate::jobs::timeline::{Step, Trace};
use crate::response::{size_text, time_text};
use crate::trust::text;
use crate::ui::{ActionButton, HttpData};

fn phase_text(phase: Option<Phase>, received: u64) -> String {
    if received > 0 {
        return format!("Downloading… {}", size_text(received));
    }
    match phase {
        Some(Phase::Resolving) => "Looking up the name…",
        Some(Phase::Connecting) | None => "Connecting…",
        Some(Phase::Securing) => "Securing…",
        Some(Phase::Sending) => "Sending…",
        Some(Phase::Waiting) => "Waiting for the server…",
    }
    .to_owned()
}

fn events(count: u64) -> String {
    match count {
        1 => "1 event".to_owned(),
        n => format!("{n} events"),
    }
}

/// The words of the status block and what stands under it.
struct Block {
    state: i32,
    title: String,
    sentence: String,
    detail: String,
    code: String,
    actions: Vec<ActionButton>,
}

fn block(response: &Response) -> Block {
    let mut actions = Vec::new();
    let mut code = String::new();
    let (state, title, sentence, detail) = match response {
        Response::NotSent => (
            0,
            "Not sent".to_owned(),
            "Press Ctrl+Enter or Send.".to_owned(),
            "The response appears here.".to_owned(),
        ),
        Response::Cancelled => (
            4,
            "Cancelled.".to_owned(),
            "Press Ctrl+Enter or Send.".to_owned(),
            "Nothing of it was kept.".to_owned(),
        ),
        Response::Waiting(waiting) if waiting.watch.live().streaming => (
            5,
            "Streaming".to_owned(),
            format!(
                "{:.1} s · {}",
                waiting.since.elapsed().as_secs_f32(),
                events(waiting.watch.live().events)
            ),
            String::new(),
        ),
        Response::Waiting(waiting) => (
            1,
            "Waiting".to_owned(),
            format!(
                "{:.1} s · {}",
                waiting.since.elapsed().as_secs_f32(),
                phase_text(waiting.phase, waiting.received)
            ),
            format!("Sent to {}. Press Esc to cancel.", waiting.host),
        ),
        Response::Failed(error) => {
            actions = error
                .actions
                .iter()
                .map(|a| ActionButton {
                    label: a.label().into(),
                    id: a.id().into(),
                })
                .collect();
            if let Some(number) = error.code {
                code = format!("Windows error {number}");
            }
            (
                3,
                error.title.clone(),
                error.sentence.clone(),
                String::new(),
            )
        }
        Response::Done(outcome) => {
            let title = format!("{} {}", outcome.status, text::name(&outcome.reason));
            (2, title.trim().to_owned(), String::new(), String::new())
        }
    };
    Block {
        state,
        title,
        sentence,
        detail,
        code,
        actions,
    }
}

impl Inner {
    pub(crate) fn sync_response(&self, data: &HttpData<'_>, tab: &Session) {
        data.set_res_tab(tab.res_tab as i32);
        data.set_view_mode(tab.view as i32);
        data.set_pristine(tab.draft.is_pristine() && matches!(tab.response, Response::NotSent));
        let Block {
            state,
            title,
            sentence,
            detail,
            code,
            actions,
        } = block(&tab.response);
        data.set_res_state(state);
        // a reason phrase, an encoding or a name of a file may be part of each
        data.set_res_title(text::shown(&title, 200).into());
        data.set_res_sentence(text::shown(&sentence, 1_000).into());
        data.set_res_detail(text::shown(&detail, 1_000).into());
        data.set_res_actions(ModelRc::new(VecModel::from(actions)));
        data.set_res_code(code.into());
        if state == 3 {
            let (phase, found) = last_step(tab);
            data.set_res_phase(phase.into());
            if let Some(found) = found {
                data.set_res_sentence(text::shown(&found, 300).into());
            }
        }
        let outcome = tab.outcome();
        data.set_res_kind(outcome.map_or(0, |o| match o.status {
            300..400 => 1,
            400.. => 2,
            _ => 0,
        }));
        let text = |value: Option<String>| SharedString::from(value.unwrap_or_default());
        data.set_res_time(text(outcome.map(|o| time_text(o.elapsed))));
        data.set_res_size(text(outcome.map(|o| size_text(o.body.len()))));
        data.set_res_protocol(text(outcome.map(|o| version_text(o.version).to_owned())));
        data.set_res_redirects(text(outcome.map(|o| match o.chain.len() {
            0 => String::new(),
            1 => "1 redirect".to_owned(),
            n => format!("{n} redirects"),
        })));
        data.set_res_notes(text(outcome.map(|o| {
            let notes: Vec<String> = o.notes.iter().map(|n| text::shown(n, 500)).collect();
            notes.join("\n")
        })));
        data.set_res_headers_label(text(Some(outcome.map_or_else(
            || "Headers".to_owned(),
            |o| format!("Headers {}", o.headers.len()),
        ))));
        data.set_json_shown(outcome.is_some_and(|o| {
            let media = o.header("Content-Type").unwrap_or_default();
            media.to_ascii_lowercase().contains("json")
                && o.body.len() <= crate::response::show::PRETTY_LIMIT
        }));
        data.set_pretty_available(
            outcome.is_some_and(|o| o.body.len() <= crate::response::show::PRETTY_LIMIT),
        );
    }

    pub(crate) fn sync_find(&self, data: &HttpData<'_>, state: &State) {
        data.set_find_open(state.find.open);
        data.set_find_serial(state.find.serial);
        data.set_find_text(state.find.text.as_str().into());
        let rendered = state.rendered.as_ref();
        let note = rendered.map_or("", |r| r.note.as_str());
        data.set_view_note(text::shown(note, 500).into());
        let count = match rendered {
            Some(r) if !state.find.text.is_empty() => match r.hits.len() {
                0 => "No matches".to_owned(),
                n => format!(
                    "{} of {}{}",
                    r.current + 1,
                    if r.more {
                        "10,000".to_owned()
                    } else {
                        n.to_string()
                    },
                    if r.more { "+" } else { "" }
                ),
            },
            _ => String::new(),
        };
        data.set_find_count(count.into());
    }

    pub(crate) fn sync_dialog(&self, data: &HttpData<'_>, dialog: &Dialog) {
        let mut card = (String::new(), Vec::new());
        let id = match dialog {
            Dialog::None => 0,
            Dialog::Question(_) | Dialog::Form(_) => return,
            Dialog::ClearHistory => 2,
            Dialog::Cookies(form) => {
                self.sync_cookie_paste(form);
                10
            }
            Dialog::Import(form) => {
                self.sync_import(form);
                7
            }
            Dialog::Report(form) => {
                self.sync_report(form);
                8
            }
            Dialog::Export(form) => {
                self.sync_export(form);
                9
            }
            Dialog::Curl(curl) => {
                data.set_curl_shell(curl.shell as i32);
                data.set_curl_secrets(curl.secrets);
                data.set_curl_preview(curl.shown.as_str().into());
                data.set_curl_warning(curl.warning.as_str().into());
                3
            }
            Dialog::Method(error) => {
                let hint = "Type a method and press Enter.";
                let body = if error.is_empty() { hint } else { error };
                data.set_dialog_body(body.into());
                4
            }
            Dialog::Card { title, lines } => {
                // certificate names, addresses of a redirect chain: the server's words
                let lines = lines.iter().map(|line| text::shown(line, 600)).collect();
                card = (title.clone(), lines);
                0
            }
        };
        self.ui
            .global::<crate::ui::CookieData<'_>>()
            .set_paste_open(id == 10);
        data.set_dialog(id);
        data.set_card_title(card.0.into());
        data.set_card_lines(strings(card.1.into_iter()));
    }
}

/// The last step a failed Send was measured in, with its time; and a better sentence where
/// the steps say more than the error: the name was found, then the connection failed.
fn last_step(tab: &Session) -> (String, Option<String>) {
    let Some(timeline) = tab.trace.as_ref().map(Trace::snapshot) else {
        return (String::new(), None);
    };
    let Some(exchange) = timeline.exchanges.last() else {
        return (String::new(), None);
    };
    let Some(step) = exchange.failed else {
        return (String::new(), None);
    };
    let name = match step {
        Step::Tls => "TLS".to_owned(),
        step => step.name().to_ascii_lowercase(),
    };
    let time = exchange.end.map(time_text).unwrap_or_default();
    let found = step == Step::Connect
        && exchange
            .spans
            .iter()
            .any(|s| s.step == Step::Lookup && s.took.is_some())
        && matches!(&tab.response, Response::Failed(f) if f.title == "Couldn't connect");
    let sentence = found.then(|| {
        let url = exchange.url.split_once("://").map_or("", |(_, rest)| rest);
        let host = url.split(['/', '?']).next().unwrap_or(url);
        format!("Windows found {host} but couldn't connect.")
    });
    (format!("during {name} · {time}"), sentence)
}
