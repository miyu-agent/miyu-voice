//! 规则 2：写好了要开口时，想的时候有人说过它没听到的话，不念，重新想；要回的弹幕写明它写过回答，没有人听到。

use super::{Stage, again, answered, cut, dropped, interrupt, open, say, stopped};
use crate::{AGAIN_MAX, Action, Event, Step};

#[test]
fn rule_2_a_line_written_without_hearing_the_talk_is_thought_over() {
    for paid in [false, true] {
        let mut stage = Stage::default();
        if paid {
            stage.paid(1, "小明");
        } else {
            stage.text(1);
        }
        assert_eq!(stage.says(2), [], "没写好的接着想");
        let over = [interrupt(1), again(2, &[1, 2], &[1], &[])];
        assert_eq!(stage.wrote(1, 1, "写好了。"), over);
        assert_eq!(stage.wrote(2, 1, "谢谢小明。"), [say(2, 1)]);
        stage.step(2, Step::Ended);
        assert_eq!(stage.read(2, 1), [answered(1), answered(2)]);
    }
}

/// 写完了、只等人说完的也一样：没有要打断的。后来的弹幕一起交。
#[test]
fn rule_2_a_finished_round_waiting_for_the_end_of_the_talk_too() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.voice();
    stage.wrote(1, 1, "写好了。");
    stage.step(1, Step::Ended);
    stage.text(2);
    stage.hush();
    assert_eq!(stage.heard(3), [again(2, &[1, 2, 3], &[1], &[])]);
}

/// 用过工具、写完了，等人说完才能念的也一样：活已经结束，那句话并不进去，它没听到。
#[test]
fn rule_2_a_round_that_has_finished_its_work_too() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.step(1, Step::Working);
    stage.voice();
    stage.wrote(1, 1, "查到了。");
    stage.step(1, Step::Ended);
    stage.hush();
    assert_eq!(stage.heard(2), [again(2, &[1, 2], &[1], &[])]);
}

/// 没有认出字的不算；想以前就说完的，它听到了。
#[test]
fn rule_2_only_words_it_did_not_hear_count() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.coughs();
    assert_eq!(stage.wrote(1, 1, "写好了。"), [say(1, 1)]);
    let mut stage = Stage::default();
    stage.voice();
    stage.text(1);
    stage.hush();
    assert_eq!(stage.heard(2), [open(1, &[1, 2])]);
    assert_eq!(stage.wrote(1, 1, "写好了。"), [say(1, 1)]);
}

/// 一直有人说话：重新想的次数用完就照念，弹幕不丢；没念完再交（规则 7）的次数另外数，一次没少。
#[test]
fn rule_2_after_two_more_thoughts_it_speaks() {
    let mut stage = Stage::default();
    stage.text(1);
    let mut items = vec![1];
    for round in 1..=u64::from(AGAIN_MAX) {
        let id = 10 + round;
        items.push(id);
        assert_eq!(stage.says(id), []);
        let over = [interrupt(round), again(round + 1, &items, &[1], &[])];
        assert_eq!(stage.wrote(round, 1, "写好了。"), over);
    }
    let round = u64::from(AGAIN_MAX) + 1;
    stage.says(20);
    assert_eq!(stage.wrote(round, 1, "写好了。"), [say(round, 1)]);
    // 念到一半被打断：弹幕照规则 7 再来，不因为想过几次就丢。
    let out = stage.says(21);
    let next = again(round + 1, &[1, 20, 21], &[1], &[]);
    let over = [Action::Hush, cut(round, 1), interrupt(round)];
    assert_eq!(out[..3], over);
    assert_eq!(out[3..], [answered(11), answered(12), next]);
}

/// 要补的名字只看上一次念过没有，重新想的不算没念到名字；让它停照旧全停。
#[test]
fn rule_2_thinking_again_owes_no_name_and_can_be_stopped() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.says(2);
    stage.wrote(1, 1, "写好了。");
    let over = [stopped(2, None), interrupt(2), dropped(1), dropped(2)];
    assert_eq!(stage.on(Event::Stop), over);
}
