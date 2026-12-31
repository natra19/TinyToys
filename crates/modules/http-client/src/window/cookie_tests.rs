//! Cookies typed into the request's tab, as the server receives them.

use slint::ComponentHandle;

use crate::jobs::fake::Answer;
use crate::module::tests::Setup;
use crate::ui::CookieData;

fn label(setup: &Setup) -> String {
    setup.window(|w| w.inner().ui.global::<CookieData<'_>>().get_label().into())
}

#[test]
fn pasted_cookies_are_previewed_added_and_sent() {
    let setup = Setup::opened();
    setup.edit("url", "https://api.example.com/v1");
    setup.act("section", 6);
    setup.act("cookie-paste", 0);
    setup.edit("cookie-paste", "Cookie: a=1; b=2");
    setup.act("cookie-add", 0);
    assert_eq!(label(&setup), "Cookies 2");

    setup.desktop.script.push(Answer::ok(200, &[], "ok"));
    setup.act("send", 0);
    setup.answer();
    let asked = setup.desktop.script.asked.lock().expect("asked");
    let cookie = asked[0].headers.iter().find(|(name, _)| name == "Cookie");
    assert_eq!(cookie.map(|(_, value)| value.as_str()), Some("a=1; b=2"));
}
