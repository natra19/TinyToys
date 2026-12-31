use super::*;

#[test]
fn reads_the_current_colours_without_changing_anything() {
    accent().expect("accent");
    app_theme().expect("theme");
    high_contrast().expect("high contrast");
    taskbar_theme().expect("taskbar theme");
    let colors = contrast_colors();
    assert_ne!(colors.window, colors.text);
}
