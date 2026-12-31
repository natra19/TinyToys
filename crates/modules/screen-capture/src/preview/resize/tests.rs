use super::*;

fn typed(sizing: &mut Sizing, side: Side, text: &str) {
    sizing.typed(side, text.to_owned());
}

#[test]
fn the_lock_keeps_the_proportions_of_the_side_typed() {
    let mut s = Sizing::new((400, 300), (400, 300));
    assert!(s.lock, "on by default");
    typed(&mut s, Side::Width, "200");
    assert_eq!(s.target(), Ok((200, 150)));
    typed(&mut s, Side::Height, "90");
    assert_eq!(s.target(), Ok((120, 90)));
    s.set_lock(false);
    typed(&mut s, Side::Width, "500");
    assert_eq!(s.target(), Ok((500, 90)));
    // locking again follows the width, typed last
    s.set_lock(true);
    assert_eq!(s.target(), Ok((500, 375)));
    // a tiny side does not take the other to nothing
    let mut s = Sizing::new((3000, 10), (3000, 10));
    typed(&mut s, Side::Width, "1");
    assert_eq!(s.target(), Ok((1, 1)));
}

#[test]
fn quick_choices_are_shares_of_the_crop() {
    let mut s = Sizing::new((401, 301), (100, 75));
    for (percent, size) in [
        (25, (100, 75)),
        (50, (201, 151)),
        (75, (301, 226)),
        (100, (401, 301)),
    ] {
        s.percent(percent);
        assert_eq!(s.target(), Ok(size), "{percent}%");
    }
}

#[test]
fn what_cannot_be_made_is_said() {
    let mut s = Sizing::new((400, 300), (400, 300));
    for text in ["", "0", "-4", "12a"] {
        typed(&mut s, Side::Width, text);
        assert_eq!(s.target(), Err(TOO_SMALL), "{text:?}");
    }
    typed(&mut s, Side::Width, "99999999999999");
    assert_eq!(s.target(), Err(TOO_LARGE));
    typed(&mut s, Side::Width, "30001");
    assert_eq!(s.target(), Err(TOO_LARGE));
    typed(&mut s, Side::Width, "8000");
    assert_eq!(s.target(), Ok((8000, 6000)));
    assert_eq!(s.note(), PNG_ONLY);
    typed(&mut s, Side::Width, "800");
    assert_eq!(s.note(), "");
}
