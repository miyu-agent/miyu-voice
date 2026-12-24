//! 五条保证，一条条试。

use super::{
    Do, Stage, Tell, ended, foreign, into, joined, joins, open, respond, started, started_by, stop,
    tell, text, writes, wrote,
};
use crate::host::round::FOREIGN;

const OUTSIDE: u64 = FOREIGN + 1;

#[test]
fn promise_1_the_next_round_waits_until_the_interrupted_one_has_stopped() {
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    assert_eq!(stage.on(|one| one.interrupt(1)), [stop(1)]);
    // 打断的调用已经回来了，那一轮还没结束（正在改文件的工具要停稳）。
    assert_eq!(stage.asks(2, &[10, 11]), []);
    let out = stage.push(&ended(50, "interrupted"));
    assert_eq!(out, [respond(2, &[11])], "10 当过触发了");
}

#[test]
fn promise_1_the_interrupt_goes_to_the_session_of_that_round() {
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    let out = stage.on(|one| one.switch(Some("scene".into())));
    assert_eq!(out, [tell(1, Tell::Failed), stop(1)], "打断的是原来那个");
    let out = stage.asks(2, &[3]);
    let [Do::Respond(respond)] = &out[..] else {
        panic!("{out:?}");
    };
    assert_eq!(respond.session, "scene");
}

#[test]
fn promise_2_one_interrupted_while_it_waits_for_its_picture_is_not_opened() {
    let mut stage = Stage::new();
    let out = stage.on(|one| one.open(open(1, &[10])));
    let to = vec![10];
    assert_eq!(out, [Do::Look { round: 1, to }]);
    assert_eq!(stage.on(|one| one.interrupt(1)), []);
    assert_eq!(stage.on(|one| one.looked(1, Some(20))), []);
    // 画面晚到的也不算下一轮的。
    stage.on(|one| one.open(open(2, &[10])));
    assert_eq!(stage.on(|one| one.looked(1, Some(20))), []);
    let out = stage.on(|one| one.looked(2, Some(21)));
    assert_eq!(out, [respond(2, &[21, 10])]);
}

#[test]
fn promise_2_one_interrupted_before_its_turn_is_seen_is_stopped_once_it_is() {
    let mut stage = Stage::new();
    stage.asks(1, &[10]);
    stage.answers(&[50, 51]);
    assert_eq!(stage.on(|one| one.interrupt(1)), []);
    assert_eq!(stage.asks(2, &[10]), []);
    assert_eq!(stage.push(&started(50, &[10])), [stop(1)]);
    assert_eq!(stage.pushes(&writes(50, "不要了的。")), []);
    let out = stage.push(&ended(50, "interrupted"));
    assert_eq!(out.len(), 1, "停了才开下一轮：{out:?}");
}

#[test]
fn promise_2_a_foreign_turn_its_lines_went_into_is_not_stopped() {
    let mut stage = Stage::new();
    stage.asks(1, &[10]);
    stage.answers(&[51]);
    assert_eq!(stage.on(|one| one.interrupt(1)), []);
    let out = stage.pushes(&[started_by(50, 40), into(50, 51, &[10])]);
    assert_eq!(out, [foreign(OUTSIDE, 40, false)]);
    let out = stage.pushes(&writes(50, "查到了。"));
    assert_eq!(out, [text(OUTSIDE, "查到了。")]);
}

#[test]
fn promise_3_a_foreign_turn_is_let_finish_first() {
    let mut stage = Stage::new();
    let out = stage.push(&started_by(50, 40));
    assert_eq!(out, [foreign(OUTSIDE, 40, false)]);
    assert_eq!(stage.asks(1, &[10]), []);
    let out = stage.pushes(&writes(50, "查到了。"));
    assert_eq!(out, [text(OUTSIDE, "查到了。")]);
    let out = stage.push(&ended(50, "completed"));
    assert_eq!(out, [tell(OUTSIDE, Tell::Ended), respond(1, &[10])]);
}

#[test]
fn promise_3_a_foreign_turn_seen_after_the_call_takes_over_what_it_asked() {
    let told = [tell(1, Tell::Failed), foreign(OUTSIDE, 40, false)];
    let read = [text(OUTSIDE, "查到了。")];
    // 要回的并进了外面开的那一轮。
    let mut stage = Stage::new();
    stage.asks(1, &[10]);
    stage.answers(&[51]);
    assert_eq!(stage.push(&started_by(50, 40)), told);
    assert_eq!(stage.push(&into(50, 51, &[10])), []);
    assert_eq!(stage.pushes(&writes(50, "查到了。")), read);
    let out = stage.pushes(&[wrote(50, 51, &[]), ended(50, "completed")]);
    assert_eq!(out, [tell(OUTSIDE, Tell::Next), tell(OUTSIDE, Tell::Ended)]);
    // 外面开的那一轮早就结束了，开轮的另开了一轮：接着算外面那一轮的，都念得到。
    let mut stage = Stage::new();
    stage.asks(1, &[10]);
    stage.answers(&[60]);
    assert_eq!(stage.push(&started_by(50, 40)), told);
    assert_eq!(stage.pushes(&writes(50, "查到了。")), read);
    let out = stage.pushes(&[ended(50, "completed"), started(60, &[10])]);
    assert_eq!(out, []);
    let out = stage.pushes(&writes(60, "十点。"));
    assert_eq!(out, [text(OUTSIDE, "十点。")]);
    let out = stage.push(&ended(60, "completed"));
    assert_eq!(out, [tell(OUTSIDE, Tell::Ended)]);
}

#[test]
fn promise_4_what_an_old_turn_still_sends_is_ignored() {
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    stage.on(|one| one.interrupt(1));
    assert_eq!(stage.pushes(&writes(50, "还没停的时候。")), []);
    stage.push(&ended(50, "interrupted"));
    stage.runs(2, &[11], 60);
    assert_eq!(stage.pushes(&writes(50, "停了以后。")), []);
    assert_eq!(stage.push(&wrote(50, 49, &["web_search"])), []);
    assert_eq!(stage.push(&ended(50, "interrupted")), []);
    let out = stage.pushes(&writes(60, "新的。"));
    assert_eq!(out, [text(2, "新的。")]);
}

#[test]
fn promise_5_a_turn_opened_for_words_that_came_late_is_the_same_round() {
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    let out = stage.on(|one| one.join(1, 7, 11, false));
    assert_eq!(out, [joins(1, 7, 11)]);
    assert_eq!(stage.answers(&[51]), [joined(1, 7, true)]);
    stage.push(&into(50, 51, &[11]));
    // 那一次请求没看到 51 就写完了：核心另开一轮。
    stage.push(&wrote(50, 49, &[]));
    assert_eq!(stage.push(&ended(50, "completed")), [], "还没完");
    assert_eq!(stage.push(&started_by(60, 51)), []);
    let out = stage.pushes(&writes(60, "听到了。"));
    assert_eq!(out, [text(1, "听到了。")]);
    stage.push(&wrote(60, 59, &[]));
    let out = stage.push(&ended(60, "completed"));
    assert_eq!(out, [tell(1, Tell::Ended)]);
}

#[test]
fn promise_5_the_end_is_not_told_before_what_joined_is_seen() {
    let mut stage = Stage::new();
    stage.runs(1, &[10], 50);
    stage.on(|one| one.join(1, 7, 11, false));
    // 说的时候那一轮正好结束了：核心照这一句开了一轮新的。
    stage.answers(&[60]);
    stage.push(&wrote(50, 49, &[]));
    assert_eq!(stage.push(&ended(50, "completed")), []);
    assert_eq!(stage.push(&started(60, &[11])), []);
    let out = stage.pushes(&writes(60, "听到了。"));
    assert_eq!(out, [text(1, "听到了。")]);
    let out = stage.push(&ended(60, "completed"));
    assert_eq!(out, [tell(1, Tell::Ended)]);
}

#[test]
fn promise_5_the_turn_opened_for_a_round_nobody_wants_any_more_is_stopped_too() {
    // 去打断的时候，那一轮正好结束、核心接着为并进去得晚的话另开了一轮：停的就是它。
    for seen in [false, true] {
        let mut stage = Stage::new();
        stage.runs(1, &[10], 50);
        stage.on(|one| one.join(1, 7, 11, false));
        stage.answers(&[51]);
        stage.push(&into(50, 51, &[11]));
        if seen {
            assert_eq!(stage.push(&ended(50, "completed")), []);
        }
        assert_eq!(stage.on(|one| one.interrupt(1)), [stop(1)]);
        stage.asks(2, &[12]);
        if !seen {
            assert_eq!(stage.push(&ended(50, "completed")), []);
        }
        assert_eq!(stage.push(&started_by(60, 51)), [], "只停一次");
        let out = stage.push(&ended(60, "interrupted"));
        assert_eq!(out, [respond(2, &[12])]);
    }
}
