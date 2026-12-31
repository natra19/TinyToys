//! A request that is out while its environment is renamed or deleted.

// a lock guard has to end before the window it borrows from
#![allow(clippy::let_and_return)]

use tt_http::cookies::JarKey;
use tt_http::store::local::SecretName;

use super::trust_tests::Shop;
use crate::jobs::fake::Answer;

/// Sends with a capture, changes the environment, then lets the answer in. Gives the cookie
/// count and whether the value was captured, under `local` and under `dev`.
fn answered_after(change: impl FnOnce(&Shop)) -> (Shop, [(usize, bool); 2]) {
    let shop = Shop::new();
    shop.environment("local", vec![]);
    shop.refocus();
    shop.setup.act("env-choose", 0);
    shop.setup.act("capture-add", 0);
    shop.setup.edit("capture:0:path", "$.id");
    shop.setup.edit("capture:0:variable", "session");
    let answer = Answer::ok(
        200,
        &[
            ("Content-Type", "application/json"),
            ("Set-Cookie", "sid=1"),
        ],
        r#"{"id": 7}"#,
    );
    shop.setup.desktop.script.push(answer);
    shop.setup.act("send", 0);
    assert_eq!(shop.setup.desktop.requests.borrow().len(), 1, "it is out");
    shop.setup.act("environments", 0);
    change(&shop);
    shop.setup.answer();
    let key = shop.key();
    let kept = ["local", "dev"].map(|environment| {
        shop.setup.window(|w| {
            let inner = w.inner();
            let held = inner.local.lock();
            let jar = JarKey::Collection {
                key: key.clone(),
                environment: environment.to_owned(),
            };
            let name = SecretName::Captured {
                environment: environment.to_owned(),
                name: "session".to_owned(),
            };
            let found = (
                held.jars.cookies(&jar, 0).len(),
                held.session.value(&key, &name).is_some(),
            );
            found
        })
    });
    (shop, kept)
}

#[test]
fn what_comes_back_after_a_rename_goes_to_the_new_name() {
    let (_shop, kept) = answered_after(|shop| {
        shop.setup.act("env-rename", 0);
        shop.setup.edit("form-name", "dev");
        shop.setup.act("form-ok", 0);
    });
    assert_eq!(kept, [(0, false), (1, true)]);
}

#[test]
fn what_comes_back_after_a_delete_is_dropped() {
    let (shop, kept) = answered_after(|shop| {
        shop.setup.act("env-delete", 0);
        shop.setup.act("question", 0);
    });
    assert_eq!(kept, [(0, false), (0, false)]);
    let holder = shop.setup.window(|w| {
        let inner = w.inner();
        let state = inner.state.borrow();
        let found = state.current().holder.is_some();
        found
    });
    assert!(!holder);
}
