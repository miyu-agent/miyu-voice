//! 规则 6 到 8。

use super::{
    Stage, again, answered, cut, dropped, interrupt, open, open_with, say, settle, stopped,
};
use crate::{Action, Event, Outcome, State, Step};

#[test]
fn rule_6_stop_ends_everything_and_30_s_of_quiet_follow() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.wrote(1, 1, "第一句。");
    stage.text(2);
    let left_ms = 100;
    stage.step(1, Step::Reading { line: 1, left_ms });
    let out = stage.on(Event::Stop);
    let sound = [Action::Hush, stopped(1, Some(1)), interrupt(1)];
    assert_eq!(out[..3], sound, "快念完的也停");
    assert_eq!(out[3..], [dropped(1), dropped(2)]);
    assert_eq!(stage.turn.state(), State::Listen);
    assert_eq!(stage.text(3), []);
    assert_eq!(stage.after(29_999), []);
    assert_eq!(stage.after(1), [open(2, &[3])]);
}

#[test]
fn rule_6_stop_ends_thinking_and_work_too() {
    for working in [false, true] {
        let mut stage = Stage::default();
        stage.says(1);
        if working {
            stage.step(1, Step::Working);
        }
        let over = [stopped(1, None), interrupt(1), dropped(1)];
        assert_eq!(stage.on(Event::Stop), over);
    }
}

#[test]
fn rule_6_words_that_mean_stop_are_dropped_themselves() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.voice();
    stage.hush();
    let out = stage.on(Event::Heard {
        voice: stage.voice,
        id: 2,
        owner: true,
        named: true,
        same: false,
        stop: true,
    });
    let over = [dropped(2), stopped(1, None), interrupt(1), dropped(1)];
    assert_eq!(out, over);
    assert_eq!(stage.after(60_000), []);
}

#[test]
fn rule_6_the_paid_one_in_hand_waits_until_the_quiet_is_over() {
    let mut stage = Stage::default();
    stage.paid(1, "小明");
    stage.wrote(1, 1, "谢谢小明。");
    stage.paid(2, "小红");
    let out = stage.on(Event::Stop);
    assert_eq!(out, [Action::Hush, stopped(1, Some(1)), interrupt(1)]);
    assert_eq!(stage.after(10_000), []);
    // 安静期里新来的付费的马上可以想，手上那几条还不算。
    assert_eq!(stage.paid(3, "小刚"), [open(2, &[3])]);
    assert_eq!(stage.answers(2, "谢谢小刚。"), [say(2, 1), answered(3)]);
    let out = stage.after(20_000);
    assert_eq!(out, [open_with(3, &[1, 2], false, &["小明"])]);
}

#[test]
fn rule_6_a_paid_one_already_thanked_does_not_come_back() {
    let mut stage = Stage::default();
    stage.paid(1, "小明");
    stage.wrote(1, 1, "谢谢小明。");
    stage.wrote(1, 2, "还有。");
    stage.read(1, 1);
    let out = stage.on(Event::Stop);
    assert_eq!(out[3..], [answered(1)]);
    assert_eq!(stage.after(60_000), []);
}

#[test]
fn rule_6_only_the_owner_calling_its_name_is_answered_in_the_quiet() {
    let mut stage = Stage::default();
    stage.on(Event::Stop);
    assert_eq!(stage.says(1), []);
    stage.voice();
    stage.hush();
    let mut named = |id, owner| {
        let voice = stage.voice;
        stage.on(Event::Heard {
            voice,
            id,
            owner,
            named: true,
            same: false,
            stop: false,
        })
    };
    assert_eq!(named(2, false), []);
    assert_eq!(named(3, true), [open(1, &[1, 2, 3])]);
}

#[test]
fn rule_6_talking_to_it_ends_the_quiet() {
    let mut stage = Stage::default();
    stage.paid(1, "小明");
    stage.on(Event::Stop);
    stage.text(2);
    let out = stage.on(Event::Talk);
    assert_eq!(out, [open_with(2, &[1, 2], false, &["小明"])]);
}

#[test]
fn rule_6_another_scene_keeps_nothing_and_has_no_quiet() {
    let mut stage = Stage::default();
    stage.paid(1, "小明");
    stage.text(2);
    stage.paid(3, "小红");
    let out = stage.on(Event::Scene);
    assert_eq!(out, [interrupt(1), dropped(1), dropped(2), dropped(3)]);
    assert_eq!(stage.text(4), [open(2, &[4])]);
    stage.on(Event::Stop);
    stage.on(Event::Scene);
    assert_eq!(stage.text(5), [open(3, &[5])]);
}

#[test]
fn rule_7_a_paid_one_comes_back_until_its_name_is_read() {
    let mut stage = Stage::default();
    assert_eq!(stage.paid(1, "小明"), [open(1, &[1])]);
    let again = |round| open_with(round, &[1], false, &["小明"]);
    assert_eq!(stage.answers(1, "谢谢。"), [say(1, 1), again(2)]);
    assert_eq!(
        stage.answers(2, "谢谢小明的礼物。"),
        [say(2, 1), answered(1)]
    );
}

#[test]
fn rule_7_it_comes_back_twice_at_most() {
    let mut stage = Stage::default();
    stage.paid(1, "小明");
    let again = |round| open_with(round, &[1], false, &["小明"]);
    assert_eq!(stage.step(1, Step::Silent), [again(2)]);
    assert_eq!(stage.step(2, Step::Silent), [again(3)]);
    assert_eq!(stage.step(3, Step::Silent), [dropped(1)]);
}

#[test]
fn rule_7_a_line_that_was_cut_does_not_count() {
    let mut stage = Stage::default();
    stage.paid(1, "小明");
    stage.text(2);
    stage.wrote(1, 1, "谢谢小明。");
    let out = stage.says(3);
    let next = again(2, &[1, 2, 3], &[1], &["小明"]);
    assert_eq!(out, [Action::Hush, cut(1, 1), interrupt(1), next]);
}

/// 念着第一句被一句话打断，直到再来的次数用完；付费的没有名字可念的和弹幕一样。
#[test]
fn rule_7_a_text_cut_in_its_first_line_comes_back_twice_at_most() {
    for event in [
        Event::Text { id: 1 },
        Event::Paid {
            id: 1,
            names: vec![],
        },
    ] {
        let mut stage = Stage::default();
        assert_eq!(stage.on(event), [open(1, &[1])]);
        for (round, id) in [(1, 11), (2, 12)] {
            stage.wrote(round, 1, "念到一半。");
            let next = again(round + 1, &[1, id], &[1], &[]);
            let end = stage.says(id);
            assert_eq!(end.last(), Some(&next), "{end:?}");
            assert!(!end.contains(&answered(1)));
        }
        stage.wrote(3, 1, "念到一半。");
        let end = stage.says(13);
        assert!(end.contains(&dropped(1)));
        assert_eq!(end.last(), Some(&open_with(4, &[13], true, &[])));
    }
}

#[test]
fn rule_7_one_whole_line_is_enough() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.wrote(1, 1, "第一句。");
    stage.wrote(1, 2, "第二句。");
    stage.read(1, 1);
    let next = open_with(2, &[2], true, &[]);
    let over = [Action::Hush, cut(1, 2), interrupt(1), answered(1), next];
    assert_eq!(stage.says(2), over);
}

/// 几条一起回的一起回来，排在新来的前面；人说的话不再交，它在会话里看得到。
#[test]
fn rule_7_all_the_texts_of_a_round_come_back_together() {
    let mut stage = Stage::default();
    stage.voice();
    stage.text(1);
    stage.text(2);
    stage.hush();
    assert_eq!(stage.heard(3), [open(1, &[1, 2, 3])]);
    stage.wrote(1, 1, "一起回。");
    stage.text(4);
    let out = stage.says(5);
    let next = again(2, &[1, 2, 4, 5], &[1, 2], &[]);
    assert_eq!(out[1..], [cut(1, 1), interrupt(1), answered(3), next]);
}

/// 做的时候写好、还没出声就作废的：并没并进去都一样；宿主那一头还没报「写好了一句」就作废的，另报一声。
#[test]
fn rule_7_what_was_written_at_work_and_never_read_does_not_count() {
    for reported in [true, false] {
        for joined in [true, false] {
            let mut stage = Stage::default();
            stage.text(1);
            stage.step(1, Step::Working);
            stage.voice();
            stage.hush();
            if reported {
                stage.wrote(1, 1, "查到了。");
            } else {
                stage.step(1, Step::Scrapped);
            }
            let join = Action::Join { round: 1, id: 2 };
            assert_eq!(stage.heard(2), [join]);
            let mut out = stage.step(1, Step::Joined { id: 2, joined });
            out.extend(stage.step(1, Step::Ended));
            if joined {
                assert_eq!(out, [answered(2), again(2, &[1], &[1], &[])]);
            } else {
                assert_eq!(out, [again(2, &[1, 2], &[1], &[])]);
            }
        }
    }
}

/// 写好的作废了，它听到了那句话再选的不说，是它的决定。
#[test]
fn rule_7_a_text_it_chose_not_to_answer_does_not_come_back() {
    let mut stage = Stage::default();
    stage.text(1);
    assert_eq!(stage.step(1, Step::Silent), [settle(1, Outcome::Silent)]);
    stage.text(2);
    stage.step(2, Step::Working);
    stage.voice();
    stage.hush();
    stage.step(2, Step::Scrapped);
    stage.heard(3);
    let id = 3;
    stage.step(2, Step::Joined { id, joined: true });
    let out = stage.step(2, Step::Silent);
    assert_eq!(out, [answered(2), answered(3)]);
    assert_eq!(stage.after(60_000), []);
}

/// 话并进来以后写好的又作废了，它还不知道：那时候不说的，是以为念过了，照样再交，写明没有人听到。
#[test]
fn rule_7_it_did_not_choose_silence_when_it_thought_it_had_spoken() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.step(1, Step::Working);
    stage.says(2);
    stage.step(
        1,
        Step::Joined {
            id: 2,
            joined: true,
        },
    );
    stage.voice();
    stage.step(1, Step::Scrapped);
    assert_eq!(stage.step(1, Step::Silent), [answered(2)]);
    stage.hush();
    assert_eq!(stage.unheard(), [again(2, &[1], &[1], &[])]);
    assert_eq!(stage.step(2, Step::Silent), [settle(1, Outcome::Silent)]);
}

#[test]
fn rule_7_a_text_that_was_stopped_does_not_come_back() {
    for (stop, cut) in [
        (Event::Stop, stopped(1, Some(1))),
        (Event::Scene, cut(1, 1)),
    ] {
        let mut stage = Stage::default();
        stage.text(1);
        stage.wrote(1, 1, "念到一半。");
        let out = stage.on(stop);
        let over = [Action::Hush, cut, interrupt(1), dropped(1)];
        assert_eq!(out, over);
        assert_eq!(stage.after(60_000), []);
    }
}

#[test]
fn rule_7_a_paid_one_without_a_name_is_like_any_other() {
    let mut stage = Stage::default();
    stage.on(Event::Paid {
        id: 1,
        names: vec![],
    });
    let out = stage.step(1, Step::Silent);
    assert_eq!(out, [settle(1, Outcome::Silent)]);
}

#[test]
fn rule_8_an_error_is_tried_again_once_after_2_s() {
    let mut stage = Stage::default();
    stage.text(1);
    assert_eq!(stage.step(1, Step::Failed), []);
    assert_eq!(stage.text(2), []);
    assert_eq!(stage.after(1_999), []);
    assert_eq!(stage.after(1), [open(2, &[1, 2])]);
    assert_eq!(stage.step(2, Step::Failed), [answered(1), answered(2)]);
    // 下一次出错又可以重试。
    stage.text(3);
    assert_eq!(stage.step(3, Step::Failed), []);
    assert_eq!(stage.after(2_000), [open(4, &[3])]);
}

#[test]
fn rule_8_after_a_line_or_a_tool_nothing_is_done_twice() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.wrote(1, 1, "第一句。");
    stage.wrote(1, 2, "第二句。");
    assert_eq!(stage.step(1, Step::Failed), []);
    assert_eq!(stage.read(1, 1), [say(1, 2)]);
    assert_eq!(stage.read(1, 2), [answered(1)]);
    assert_eq!(stage.after(10_000), []);

    let mut stage = Stage::default();
    stage.text(1);
    stage.step(1, Step::Working);
    assert_eq!(stage.step(1, Step::Failed), [answered(1)]);
    assert_eq!(stage.after(10_000), []);
}
