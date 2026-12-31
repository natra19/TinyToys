//! Data and callbacks of the groups in `ui/pages/http-client.slint`.

use std::rc::Rc;

use slint::ComponentHandle;
use tt_core::settings::{HttpClient, ProxyMode};
use tt_core::{ModuleId, Settings};

use super::folder;
use crate::app::App;
use crate::ui::{HttpClientState, MainWindow};

/// In the order of the choice.
const PROXIES: [ProxyMode; 3] = [ProxyMode::System, ProxyMode::None, ProxyMode::Manual];
/// What an empty folder setting stands for.
const COLLECTIONS: &str = r"Documents\TinyToys HTTP";
const BAD_PROXY: &str = "This is not a valid proxy address.";

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let weak = Rc::downgrade(app);
    window.global::<HttpClientState>().on_open(move || {
        if let Some(app) = weak.upgrade() {
            app.change(|controller| {
                controller.run_action(ModuleId::HttpClient, http_client::OPEN);
            });
        }
    });
    let weak = Rc::downgrade(app);
    wire_forget(window, move |action| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.run_action(ModuleId::HttpClient, action);
            });
        }
    });
    let weak = Rc::downgrade(app);
    wire_choices(window, move |change| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| change(&mut settings.http_client));
            });
        }
    });
}

type Change = Box<dyn FnOnce(&mut HttpClient)>;

/// `run` gets the module action of a confirmed question.
fn wire_forget(window: &MainWindow, run: impl Fn(&'static str) + Clone + 'static) {
    let state = window.global::<HttpClientState>();
    let forget = run.clone();
    state.on_forget_secrets(move || forget(http_client::FORGET_SECRETS));
    let forget = run.clone();
    state.on_forget_allowed(move || forget(http_client::FORGET_ALLOWED));
    state.on_forget_certificates(move || run(http_client::FORGET_CERTIFICATE_EXCEPTIONS));
}

fn wire_choices(window: &MainWindow, save: impl Fn(Change) + Clone + 'static) {
    let state = window.global::<HttpClientState>();
    let set = save.clone();
    state.on_set_timeout(move |value| {
        let seconds = within(value, HttpClient::TIMEOUT_SECONDS);
        set(Box::new(move |s| s.timeout_seconds = seconds));
    });
    let set = save.clone();
    state.on_set_follow_redirects(move |on| set(Box::new(move |s| s.follow_redirects = on)));
    let set = save.clone();
    let weak = window.as_weak();
    state.on_choose_proxy(move |at| {
        let proxy = usize::try_from(at).ok().and_then(|at| PROXIES.get(at));
        if let Some(proxy) = proxy.copied() {
            // the address field comes back with what is stored
            show_proxy_error(&weak, "");
            set(Box::new(move |s| s.proxy = proxy));
        }
    });
    let set = save.clone();
    let weak = window.as_weak();
    state.on_set_proxy_address(move |text| {
        let address = text.trim().to_owned();
        // nothing invalid is saved: it could hold a password
        if HttpClient::takes_proxy_address(&address) {
            show_proxy_error(&weak, "");
            set(Box::new(move |s| s.proxy_address = address));
        } else {
            show_proxy_error(&weak, BAD_PROXY);
        }
    });
    let set = save.clone();
    state.on_set_history(move |on| set(Box::new(move |s| s.history = on)));
    let set = save.clone();
    state.on_set_history_entries(move |value| {
        let entries = within(value, HttpClient::HISTORY_ENTRIES);
        set(Box::new(move |s| s.history_entries = entries));
    });
    let set = save.clone();
    state.on_set_history_bodies(move |on| set(Box::new(move |s| s.history_bodies = on)));
    let weak = window.as_weak();
    state.on_choose_folder(move || {
        folder::choose(&weak, |window, path| {
            let state = window.global::<HttpClientState>();
            state.invoke_folder_chosen(path.into());
        });
    });
    state.on_folder_chosen(move |path| {
        save(Box::new(move |s| s.collections_folder = path.into()));
    });
}

fn show_proxy_error(window: &slint::Weak<MainWindow>, error: &str) {
    if let Some(window) = window.upgrade() {
        window
            .global::<HttpClientState>()
            .set_proxy_error(error.into());
    }
}

fn within(value: i32, range: std::ops::RangeInclusive<u16>) -> u16 {
    let value = value.clamp((*range.start()).into(), (*range.end()).into());
    u16::try_from(value).unwrap_or(*range.start())
}

pub(crate) fn refresh(window: &MainWindow, settings: &Settings) {
    let state = window.global::<HttpClientState>();
    let settings = &settings.http_client;
    let folder = &settings.collections_folder;
    let folder = if folder.is_empty() {
        COLLECTIONS
    } else {
        folder
    };
    state.set_collections_folder(folder.into());
    state.set_timeout(settings.timeout_seconds.into());
    state.set_follow_redirects(settings.follow_redirects);
    let proxy = PROXIES.iter().position(|p| *p == settings.proxy);
    state.set_proxy(
        proxy
            .and_then(|at| i32::try_from(at).ok())
            .unwrap_or_default(),
    );
    state.set_proxy_address(settings.proxy_address.as_str().into());
    state.set_history(settings.history);
    state.set_history_entries(settings.history_entries.into());
    state.set_history_bodies(settings.history_bodies);
}

#[cfg(test)]
mod tests;
