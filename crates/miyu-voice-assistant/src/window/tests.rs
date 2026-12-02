use std::time::{Duration, Instant};

use super::Window;

#[test]
fn the_window_is_open_during_a_turn_and_for_a_while_after() {
    let mut window = Window::default();
    assert!(!window.open(), "closed at first");
    window.turn_started();
    assert!(window.open(), "she is thinking or talking: no timer");
    window.turn_ended(Duration::from_secs(30));
    assert!(window.open(), "follow-up window");
    window.until = Instant::now().checked_sub(Duration::from_millis(1));
    assert!(!window.open(), "timed out");
}

#[test]
fn closing_in_the_middle_of_a_turn_opens_no_follow_up_window() {
    let mut window = Window::default();
    window.turn_started();
    assert!(window.close(), "she was in the turn");
    assert!(
        window.open(),
        "the turn goes on: what she says is still read aloud"
    );
    window.turn_ended(Duration::from_secs(30));
    assert!(!window.open(), "no follow-up window");
    window.turn_started();
    window.turn_ended(Duration::from_secs(30));
    assert!(window.open(), "only that one turn");
    assert!(!window.close(), "not in a turn");
    assert!(!window.open());
}
