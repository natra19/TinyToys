use super::*;

const V: u16 = 0x56;

#[test]
fn chord_releases_in_reverse_order() {
    let mods = Modifiers {
        ctrl: true,
        shift: true,
        ..Modifiers::NONE
    };
    let order: Vec<(u16, bool)> = chord_events(mods, V).iter().map(|e| (e.vk, e.up)).collect();
    assert_eq!(
        order,
        [
            (VK_CONTROL, false),
            (VK_SHIFT, false),
            (V, false),
            (V, true),
            (VK_SHIFT, true),
            (VK_CONTROL, true)
        ]
    );
}

#[test]
fn partial_send_releases_only_what_is_still_down() {
    let events = chord_events(Modifiers::CTRL, V);
    assert!(pending_releases(&events, 0).is_empty());
    let after_two: Vec<u16> = pending_releases(&events, 2).iter().map(|e| e.vk).collect();
    assert_eq!(after_two, [V, VK_CONTROL]);
    let after_three: Vec<u16> = pending_releases(&events, 3).iter().map(|e| e.vk).collect();
    assert_eq!(after_three, [VK_CONTROL]);
    assert!(pending_releases(&events, 4).is_empty());
}

#[test]
fn only_keys_never_seen_up_are_released_again() {
    let looks = std::cell::Cell::new(0);
    // Shift reads up at the second look and down again later (the user's own press);
    // Ctrl never reads up.
    let left = never_released(
        vec![VK_CONTROL, VK_SHIFT],
        |vk| {
            if vk == VK_CONTROL || looks.get() != 1 {
                Look::Down
            } else {
                Look::Up
            }
        },
        |blind| {
            assert!(!blind);
            looks.set(looks.get() + 1);
            looks.get() < 3
        },
    );
    assert_eq!(left.down, [VK_CONTROL]);
    assert!(left.unknown.is_empty() && !left.was_blind);
    let none = never_released(vec![VK_ALT], |_| Look::Up, |_| panic!("no wait needed"));
    assert_eq!(none, Unreleased::default());
}

#[test]
fn an_up_that_cannot_be_believed_does_not_count_as_released() {
    // An elevated window is in front for two looks; then the lost release shows.
    let looks = std::cell::Cell::new(0);
    let look = |_| {
        if looks.get() < 2 {
            Look::Unknown
        } else {
            Look::Down
        }
    };
    let mut told = Vec::new();
    let left = never_released(vec![VK_ALT], look, |blind| {
        told.push(blind);
        looks.set(looks.get() + 1);
        looks.get() < 3
    });
    assert_eq!((left.down, left.was_blind), (vec![VK_ALT], true));
    assert_eq!(told, [true, true, false]);

    // It never becomes readable: reported as unknown, not as released.
    let left = never_released(vec![VK_ALT], |_| Look::Unknown, |_| false);
    assert_eq!((left.down, left.unknown), (vec![], vec![VK_ALT]));
}
