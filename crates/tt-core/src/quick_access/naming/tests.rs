use super::*;

#[test]
fn combined_name_uses_target_first_order_when_short_and_unique() {
    assert_eq!(
        propose_folder_name("Outlook", "Microsoft Edge", &["Pinned"]),
        "Outlook & Microsoft Edge"
    );
}

#[test]
fn falls_back_to_numbered_group_when_too_long_or_duplicate() {
    let long = propose_folder_name("JetBrains Rider 2024.3.7", "Visual Studio Code", &[]);
    assert_eq!(long, "Group 1");

    let dup = propose_folder_name("Word", "Excel", &["word & excel", "Group 1"]);
    assert_eq!(dup, "Group 2");
}

#[test]
fn folder_color_picks_first_unused_then_rotates() {
    assert_eq!(next_folder_color(&[], 0), Color::Lilac);
    assert_eq!(next_folder_color(&[Color::Lilac], 1), Color::Teal);
    assert_eq!(
        next_folder_color(&FOLDER_COLOR_ORDER, 2),
        FOLDER_COLOR_ORDER[2]
    );
}
