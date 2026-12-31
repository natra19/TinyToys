use super::*;

#[test]
fn takes_the_glass_it_is_given_and_drops_it_again() {
    i_slint_backend_testing::init_no_event_loop();
    let ui = QuickWindow::new().expect("window");
    let tokens = ui.global::<Tokens<'_>>();
    tokens.set_dark(true);
    frost(&ui, 7, |window, dark| window == 7 && dark);
    assert!(tokens.get_glass());
    frost(&ui, 7, |_, _| false);
    assert!(!tokens.get_glass());
}
