//! 唤醒词那一道门：等多久、放不放进去（施工 LV-91 补的）。

use super::*;

/// 叫醒以后等 8 秒：到 8 秒还等，过了就不等了。
#[test]
fn after_the_wake_word_it_waits_eight_seconds() {
    let woken = Instant::now();
    let mut gate = Gate::default();
    assert!(!gate.still_waits(woken, false), "没有叫醒过的不等");
    gate.wait(woken, AWAIT);
    assert!(gate.still_waits(woken + Duration::from_secs(8), false));
    assert!(!gate.still_waits(woken + Duration::from_millis(8_001), false));
    assert!(!gate.still_waits(woken, false), "不等了的不会又等起来");
}

/// 到点的时候正说着的，等这一句说完；说完又从那时起等 8 秒。
#[test]
fn somebody_talking_is_waited_for() {
    let woken = Instant::now();
    let mut gate = Gate::default();
    gate.wait(woken, AWAIT);
    let late = woken + Duration::from_secs(12);
    assert!(gate.still_waits(late, true));
    gate.wait(late, AWAIT);
    assert!(gate.still_waits(late + Duration::from_secs(8), false));
    assert!(!gate.still_waits(late + Duration::from_secs(9), false));
}

/// 门关着、主要是她自己的声音：交同样长的静音，一个采样都不少。
#[test]
fn a_closed_gate_and_her_own_voice_are_fed_as_silence() {
    let frame = [0.5, -0.25, 0.125];
    assert_eq!(let_in(true, false, &frame), frame);
    for (open, echo) in [(true, true), (false, false), (false, true)] {
        assert_eq!(
            let_in(open, echo, &frame),
            [0.0; 3],
            "门 {open} 回声 {echo}"
        );
    }
}
