//! 规则 1：安静得够久才开始想（施工 LV-92）。

use super::{Stage, interrupt, open, open_with};
use crate::{Action, Event, Patience, Step};

/// 直播里的数：没叫它的等 4 秒，有弹幕的等 1 秒。
fn patient() -> Stage {
    let mut stage = Stage::default();
    stage.turn.patience(Patience {
        talk_ms: 4_000,
        chat_ms: 1_000,
    });
    stage
}

/// 主人叫着它说了一句。
fn calls(stage: &mut Stage, id: u64) -> Vec<Action> {
    let mut out = stage.voice();
    out.extend(stage.after(300));
    out.extend(stage.hush());
    out.extend(stage.after(200));
    let voice = stage.voice;
    out.extend(stage.on(Event::Heard {
        voice,
        id,
        owner: true,
        named: true,
        same: false,
        stop: false,
    }));
    out
}

/// 2026-12-26 直播里的样子：一段话停很多次，每次两三秒。只在最后停够了问一次。
#[test]
fn rule_1_a_long_talk_with_pauses_opens_one_round() {
    let mut stage = patient();
    let mut out = Vec::new();
    for id in 1..=34 {
        out.extend(stage.says(id));
        out.extend(stage.after(2_500));
    }
    assert_eq!(out, []);
    let all: Vec<u64> = (1..=34).collect();
    // 说完到认出来 0.2 秒，已经等了 2.5 秒：再等 1.3 秒正好 4 秒。
    assert_eq!(stage.after(1_299), []);
    assert_eq!(stage.after(1), [open_with(1, &all, true, &[])]);
}

#[test]
fn rule_1_calling_it_does_not_wait_and_takes_the_rest_along() {
    let mut stage = patient();
    assert_eq!(stage.says(1), []);
    assert_eq!(calls(&mut stage, 2), [open_with(1, &[1, 2], true, &[])]);
}

/// 叫了它又接着说：作废，停够一秒再重来一次，不是每停一下重来一次。
#[test]
fn rule_1_going_on_after_calling_it_starts_over_once() {
    let mut stage = patient();
    calls(&mut stage, 1);
    assert_eq!(stage.says(2), [interrupt(1)]);
    assert_eq!(stage.after(500), []);
    assert_eq!(stage.says(3), []);
    assert_eq!(stage.after(799), []);
    assert_eq!(stage.after(1), [open_with(2, &[1, 2, 3], true, &[])]);
}

#[test]
fn rule_1_a_text_waits_one_second_of_quiet_at_most() {
    let mut stage = patient();
    assert_eq!(stage.text(1), [open(1, &[1])], "还没有人说过话，不等");
    stage.step(1, Step::Silent);
    stage.says(2);
    assert_eq!(stage.text(3), []);
    assert_eq!(stage.after(799), []);
    assert_eq!(stage.after(1), [open(2, &[2, 3])], "说过的话一起带上");
}

/// 换回不等的（关了场景）：攒着的到下一件事来就开。
#[test]
fn rule_1_without_patience_it_opens_at_once() {
    let mut stage = patient();
    stage.says(1);
    stage.turn.patience(Patience::default());
    assert_eq!(stage.after(0), [open_with(1, &[1], true, &[])]);
}
