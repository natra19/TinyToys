//! Which windows of the app may be written to a picture when a scenario fails.
//!
//! A picture must never show the user's screen, so this is an allow-list: a window is
//! photographed only if it draws nothing but the app's own content and what the test put
//! into it. The capture overlay, the color picker, the loupe and color details, the
//! recording countdown, frame and bar, pins, cards, previews, the text and QR panels, the
//! trim window, the popups that list the user's history, apps or windows, the Performance
//! window and the file dialogs are all left out by not being named.

const PHOTOGRAPHABLE: [&str; 7] = [
    "TinyToys",
    "TinyToys notice",
    "HTTP Client",
    "Compare & Format",
    "Converter",
    "Note",
    "All notes - Desk Notes",
];

pub(crate) fn may_photograph(title: &str) -> bool {
    PHOTOGRAPHABLE.contains(&title)
}

#[cfg(test)]
mod tests {
    use super::may_photograph;

    #[test]
    fn only_windows_with_the_apps_own_content_are_photographed() {
        for title in ["TinyToys", "HTTP Client", "TinyToys notice", "Note"] {
            assert!(may_photograph(title), "{title}");
        }
        for title in [
            // the overlay and the chrome, frame, bar and countdown of a capture
            "TinyToys screen capture",
            "TinyToys screen recording",
            // what shows captured or picked content
            "Pinned picture",
            "Last capture",
            "Last recording",
            "Trim recording",
            "Making the GIF",
            "TinyToys color picker",
            "Color details",
            // what lists the user's own things
            "TinyToys paste",
            "Quick Switch",
            "Quick Access",
            "Performance",
            // unknown and untitled windows, the overlay's among them
            "",
            "Open",
        ] {
            assert!(!may_photograph(title), "{title}");
        }
    }
}
