//! The Export dialog through the window: the list before writing, secrets off each time, the
//! save dialog, and files beside the chosen one.

use std::fs;

use slint::Model;

use super::desktop::Reply;
use super::import_tests::Importing;
use crate::transfer::tests::{At, MARKER, POSTMAN, holds};

/// The imported shop, open, with an environment, and its Export dialog.
pub(super) fn exporting() -> Importing {
    let shop = Importing::new();
    shop.choose(1, &shop.file("shop.json", POSTMAN));
    shop.setup.act("imp-run", 0);
    let environments = shop.out().join("book-shop/environments");
    fs::create_dir_all(&environments).expect("folder");
    fs::write(
        environments.join("local.toml"),
        "format = 1\nname = \"local\"\n",
    )
    .expect("writes");
    shop.setup.act("rep-open", 0);
    export_again(&shop);
    shop
}

fn export_again(shop: &Importing) {
    // the row menu of the collection, and `Export…`
    shop.setup.act("tree-menu", 0);
    shop.setup.act("menu-pick", 6);
}

fn choose(shop: &Importing, name: &str) {
    shop.setup.act("exp-target", 0);
    let token = shop
        .setup
        .desktop
        .saves
        .borrow()
        .last()
        .expect("a dialog")
        .0;
    shop.setup.reply(Reply::Target {
        token,
        target: Some(Box::new(At(shop.folder.path().join(name)))),
    });
}

fn left(shop: &Importing) -> Vec<String> {
    shop.transfer(|t| t.get_export_rows().iter().map(|r| r.what.into()).collect())
}

#[test]
fn what_is_left_out_is_listed_first_and_secrets_are_off_every_time() {
    let shop = exporting();
    assert_eq!(shop.dialog(), 9);
    assert_eq!(shop.transfer(|t| t.get_export_title()), "Export Book shop");
    assert!(!shop.transfer(|t| t.get_secrets()));
    assert!(!shop.transfer(|t| t.get_ready()), "no file chosen yet");
    assert!(left(&shop).iter().any(|what| what == "secret values"));
    assert!(
        shop.transfer(|t| t.get_export_note())
            .contains("secrets included")
    );

    shop.setup.act("exp-secrets", 0);
    assert!(!left(&shop).iter().any(|what| what == "secret values"));
    choose(&shop, "with.json");
    assert_eq!(
        shop.setup
            .desktop
            .saves
            .borrow()
            .last()
            .expect("asked")
            .1
            .file_name,
        "book-shop.postman_collection.json"
    );
    shop.setup.act("exp-run", 0);
    assert_eq!(shop.dialog(), 0);
    let written = fs::read(shop.folder.path().join("with.json")).expect("written");
    assert!(holds(&written, MARKER));

    export_again(&shop);
    assert!(!shop.transfer(|t| t.get_secrets()), "off again");
    // the environment file is there from the first export: asked once, safe side first
    choose(&shop, "without.json");
    shop.setup.act("exp-run", 0);
    assert_eq!(shop.dialog(), 9);
    let asked = shop.transfer(|t| t.get_replace());
    assert!(asked.contains("local.postman_environment.json"), "{asked}");
    assert!(!shop.folder.path().join("without.json").exists());
    shop.setup.act("exp-cancel", 0);
    assert_eq!(shop.dialog(), 9, "Cancel answers the question");
    assert_eq!(shop.transfer(|t| t.get_replace()), "");
    shop.setup.act("exp-run", 0);
    shop.setup.act("exp-run", 0);
    assert_eq!(shop.dialog(), 0);
    let written = fs::read(shop.folder.path().join("without.json")).expect("written");
    assert!(!holds(&written, MARKER));
    assert!(
        shop.setup
            .desktop
            .script
            .asked
            .lock()
            .expect("asked")
            .is_empty()
    );
}

#[test]
fn a_change_of_format_asks_for_the_file_again_and_a_failed_save_is_shown() {
    let shop = exporting();
    choose(&shop, "one.json");
    assert!(shop.transfer(|t| t.get_ready()));
    shop.setup.act("exp-format", 1);
    assert_eq!(shop.transfer(|t| t.get_target()), "");
    assert!(!shop.transfer(|t| t.get_ready()));
    fs::create_dir_all(shop.folder.path().join("taken.http")).expect("folder");
    choose(&shop, "taken.http");
    shop.setup.act("exp-run", 0);
    assert_eq!(shop.dialog(), 9);
    assert!(
        shop.transfer(|t| t.get_error())
            .starts_with("Couldn't save")
    );
    shop.setup.act("exp-cancel", 0);
    assert_eq!(shop.dialog(), 0);
}

#[test]
fn after_files_were_replaced_the_file_is_asked_for_again_and_a_retry_works() {
    let shop = exporting();
    shop.setup.act("exp-secrets", 0);
    let folder = shop.folder.path();
    let beside = folder.join("local.postman_environment.json");
    // the environment file cannot be moved over a folder
    fs::create_dir_all(&beside).expect("folder");
    choose(&shop, "out.json");
    shop.setup.act("exp-run", 0);
    shop.setup.act("exp-run", 0);
    assert_eq!(shop.dialog(), 9);
    let error = shop.transfer(|t| t.get_error());
    assert!(error.contains("Already created: out.json."), "{error}");
    assert_eq!(shop.transfer(|t| t.get_target()), "");
    assert!(!shop.transfer(|t| t.get_ready()));

    fs::remove_dir(&beside).expect("removes");
    choose(&shop, "out.json");
    shop.setup.act("exp-run", 0);
    assert_eq!(shop.dialog(), 0);
    assert!(beside.is_file());
}
