use tt_win::window_at::Picked;

use super::{Outcome, outcome};

#[test]
fn a_release_over_the_performance_window_does_nothing() {
    let picked = Picked::Window { window: 7, pid: 40 };
    assert_eq!(outcome(picked, Some(7)), Outcome::Own);
    assert_eq!(outcome(picked, Some(8)), Outcome::Show(40));
    assert_eq!(outcome(picked, None), Outcome::Show(40));
    assert_eq!(outcome(Picked::Ghost, Some(7)), Outcome::Ghost);
    assert_eq!(outcome(Picked::Nothing, Some(7)), Outcome::Nothing);
}
