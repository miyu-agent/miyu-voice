//! 规则 9：外面开的一轮。编号从 100 起，和库里开的不重。

use super::{Stage, answered, cut, interrupt, open, say, settle, stopped};
use crate::{Action, Event, Outcome, State, Step, WORK_MS};

/// 子代理的回报 `id` 开了一轮。
fn reported(stage: &mut Stage, round: u64, id: u64) -> Vec<Action> {
    stage.on(Event::Foreign {
        round,
        id,
        owner: false,
    })
}

/// 主人在网页上打了字 `id`。
fn typed(stage: &mut Stage, round: u64, id: u64) -> Vec<Action> {
    stage.on(Event::Foreign {
        round,
        id,
        owner: true,
    })
}

fn join(round: u64, id: u64) -> Action {
    Action::Join { round, id }
}

fn joined(stage: &mut Stage, round: u64, id: u64, joined: bool) -> Vec<Action> {
    stage.step(round, Step::Joined { id, joined })
}

#[test]
fn rule_9_a_report_is_read_out() {
    let mut stage = Stage::default();
    assert_eq!(reported(&mut stage, 100, 1), []);
    assert_eq!(stage.turn.state(), State::Work);
    assert_eq!(stage.wrote(100, 1, "查到了。"), [say(100, 1)]);
    assert_eq!(stage.step(100, Step::Ended), []);
    assert_eq!(stage.read(100, 1), [answered(1)]);
    assert_eq!(stage.turn.state(), State::Listen);
}

#[test]
fn rule_9_a_report_it_keeps_to_itself_is_silent() {
    let mut stage = Stage::default();
    reported(&mut stage, 100, 1);
    let out = stage.step(100, Step::Silent);
    assert_eq!(out, [settle(1, Outcome::Silent)]);
}

#[test]
fn rule_9_speech_joins_it_from_the_first_moment() {
    let mut stage = Stage::default();
    reported(&mut stage, 100, 1);
    assert_eq!(stage.says(2), [join(100, 2)], "没用工具也不打断");
    assert_eq!(stage.wrote(100, 1, "查到了。"), [], "等知道并进去没有");
    assert_eq!(joined(&mut stage, 100, 2, true), [say(100, 1)]);
    stage.wrote(100, 2, "还有一句。");
    assert_eq!(stage.voice(), [Action::Hush]);
    stage.hush();
    let out = stage.heard(3);
    assert_eq!(out, [cut(100, 1), join(100, 3)], "声音停，活不停");
    joined(&mut stage, 100, 3, true);
    let out = stage.step(100, Step::Ended);
    assert_eq!(out, [answered(1), answered(2), answered(3)]);
}

#[test]
fn rule_9_a_round_still_thinking_gives_way_and_its_words_join() {
    let mut stage = Stage::default();
    stage.voice();
    stage.text(1);
    stage.hush();
    assert_eq!(stage.heard(2), [open(1, &[1, 2])]);
    let out = reported(&mut stage, 100, 3);
    assert_eq!(out, [interrupt(1), join(100, 2)], "弹幕等下一次");
    joined(&mut stage, 100, 2, true);
    assert_eq!(stage.wrote(100, 1, "查到了。"), [say(100, 1)]);
    stage.step(100, Step::Ended);
    let out = stage.read(100, 1);
    assert_eq!(out, [answered(3), answered(2), open(2, &[1])]);
}

#[test]
fn rule_9_the_last_round_is_read_to_its_end_first() {
    let mut stage = Stage::default();
    stage.text(1);
    assert_eq!(stage.wrote(1, 1, "第一句。"), [say(1, 1)]);
    stage.wrote(1, 2, "第二句。");
    stage.step(1, Step::Ended);
    assert_eq!(reported(&mut stage, 100, 2), []);
    stage.wrote(100, 1, "查到了。");
    assert_eq!(stage.read(100, 1), [], "念完的不是这一句");
    assert_eq!(stage.read(1, 1), [say(1, 2)]);
    stage.step(100, Step::Ended);
    assert_eq!(stage.read(1, 2), [say(100, 1)]);
    assert_eq!(stage.read(100, 1), [answered(1), answered(2)]);
}

#[test]
fn rule_9_a_report_in_the_quiet_is_told_after_it() {
    let mut stage = Stage::default();
    stage.on(Event::Stop);
    assert_eq!(reported(&mut stage, 100, 1), [interrupt(100)]);
    assert_eq!(stage.wrote(100, 1, "晚到的。"), []);
    assert_eq!(stage.after(29_999), []);
    assert_eq!(stage.after(1), [open(1, &[1])]);
}

#[test]
fn rule_9_what_the_owner_types_ends_the_quiet() {
    let mut stage = Stage::default();
    stage.on(Event::Stop);
    stage.text(1);
    assert_eq!(typed(&mut stage, 100, 2), []);
    assert_eq!(stage.wrote(100, 1, "好的。"), [say(100, 1)]);
    stage.step(100, Step::Ended);
    assert_eq!(stage.read(100, 1), [answered(2), open(1, &[1])]);
}

#[test]
fn rule_9_a_report_that_fails_before_a_word_is_tried_again() {
    let mut stage = Stage::default();
    reported(&mut stage, 100, 1);
    assert_eq!(stage.step(100, Step::Failed), []);
    assert_eq!(stage.after(1_999), []);
    assert_eq!(stage.after(1), [open(1, &[1])]);
}

#[test]
fn rule_9_only_the_work_after_a_report_has_a_limit() {
    let mut stage = Stage::default();
    reported(&mut stage, 100, 1);
    assert_eq!(stage.after(WORK_MS), [], "还没用工具的不算");
    stage.step(100, Step::Working);
    assert_eq!(stage.after(WORK_MS), [interrupt(100), answered(1)]);
    typed(&mut stage, 101, 2);
    stage.step(101, Step::Working);
    assert_eq!(stage.after(WORK_MS * 10), []);
}

#[test]
fn rule_9_a_join_nobody_answered_is_made_again() {
    let mut stage = Stage::default();
    stage.text(1);
    stage.step(1, Step::Working);
    assert_eq!(stage.says(2), [join(1, 2)]);
    stage.step(1, Step::Ended);
    assert_eq!(reported(&mut stage, 100, 3), [join(100, 2)]);
    assert_eq!(joined(&mut stage, 1, 2, false), [], "上一轮的不算");
    stage.step(100, Step::Ended);
    let out = joined(&mut stage, 100, 2, true);
    assert_eq!(out.len(), 3, "三条都有结局：{out:?}");
}

#[test]
fn rule_9_stop_ends_it_like_any_other() {
    let mut stage = Stage::default();
    typed(&mut stage, 100, 1);
    let out = stage.on(Event::Stop);
    let over = settle(1, Outcome::Dropped);
    assert_eq!(out, [stopped(100, None), interrupt(100), over]);
}
