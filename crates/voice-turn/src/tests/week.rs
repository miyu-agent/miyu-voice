//! 这一周真实出过的问题，只照先后，不带内容。

use super::{Stage, answered, open_with};
use crate::{Action, Event, State, Step};

fn opened(out: &[Action]) -> Vec<u64> {
    let items = out.iter().filter_map(|action| match action {
        Action::Open { items, .. } => Some(items.clone()),
        _ => None,
    });
    items.flatten().collect()
}

fn said(out: &[Action]) -> usize {
    let say = |action: &&Action| matches!(action, Action::Say { .. });
    out.iter().filter(say).count()
}

#[test]
fn a_text_that_was_answered_is_not_answered_again() {
    let mut stage = Stage::default();
    assert_eq!(opened(&stage.text(1)), [1]);
    stage.wrote(1, 1, "回这条弹幕。");
    stage.wrote(1, 2, "再补一句。");
    stage.read(1, 1);
    // 念到第二句主人插话：念完过一整句，就算回过了。
    let out = stage.says(2);
    assert!(out.contains(&answered(1)));
    assert_eq!(opened(&out), [2]);
    let mut out = stage.answers(2, "回主人。");
    out.extend(stage.text(3));
    out.extend(stage.answers(3, "回下一条。"));
    out.extend(stage.after(600_000));
    assert_eq!(opened(&out), [3]);
}

#[test]
fn one_sentence_is_not_answered_twice() {
    // 做事的时候说的一句：并进去了，结束以后不再另开一轮。
    let mut stage = Stage::default();
    stage.says(1);
    stage.step(1, Step::Working);
    let mut out = stage.says(2);
    let joined = Step::Joined {
        id: 2,
        joined: true,
    };
    out.extend(stage.step(1, joined));
    out.extend(stage.answers(1, "都办好了。"));
    out.extend(stage.after(600_000));
    assert_eq!(opened(&out), []);
    assert_eq!(said(&out), 1);
    assert_eq!(out.iter().filter(|one| **one == answered(2)).count(), 1);

    // 念出来的声音收进了麦克风，没有认出字：不再写一遍。
    let mut stage = Stage::default();
    stage.says(1);
    let mut out = stage.answers(1, "好的。");
    out.extend(stage.coughs());
    out.extend(stage.after(600_000));
    assert_eq!(opened(&out), []);
    assert_eq!(said(&out), 1);
}

#[test]
fn a_correction_leaves_none_of_the_old_words() {
    let mut stage = Stage::default();
    stage.says(1);
    stage.wrote(1, 1, "旧的一。");
    stage.wrote(1, 2, "旧的二。");
    let mut out = stage.says(2);
    out.extend(stage.wrote(1, 3, "旧的三。"));
    out.extend(stage.step(1, Step::Ended));
    out.extend(stage.after(10_000));
    assert_eq!(said(&out), 0);
    assert!(out.contains(&open_with(2, &[2], true, &[])));
    let out = stage.wrote(2, 1, "新的。");
    assert_eq!(out, [Action::Say { round: 2, line: 1 }]);
}

#[test]
fn after_the_button_it_does_not_speak() {
    let mut stage = Stage::default();
    stage.paid(1, "小明");
    stage.text(2);
    stage.wrote(1, 1, "谢谢。");
    stage.wrote(1, 2, "再说一句。");
    stage.on(Event::Stop);
    // 那一头晚到的、还没想的、安静期里新来的，都不出声。
    let mut out = stage.wrote(1, 3, "晚到的。");
    out.extend(stage.step(1, Step::Ended));
    out.extend(stage.text(3));
    out.extend(stage.says(4));
    out.extend(stage.after(29_000));
    assert_eq!(out, []);
}

#[test]
fn nothing_is_written_ahead_when_a_text_arrives() {
    let mut stage = Stage::default();
    stage.voice();
    // 主播一直在说：一条都不写。
    let mut out = Vec::new();
    for id in 1..=20 {
        out.extend(stage.text(id));
        out.extend(stage.after(1_000));
    }
    assert_eq!(out, []);
    stage.hush();
    // 停下来才写，一次，都在里面。
    assert_eq!(opened(&stage.unheard()), (1..=20).collect::<Vec<_>>());
    stage.wrote(1, 1, "一起回。");
    assert_eq!(stage.text(21), [], "念的时候来的也不先写");
}

#[test]
fn one_line_is_not_read_ten_times() {
    // 每一次交给它都写同一句，每一遍都被打断：一轮最多念两遍，那条弹幕最多交给它三次（规则 7）。
    let mut stage = Stage::default();
    let mut out = stage.text(1);
    let mut round = 0;
    for _ in 0..10 {
        if opened(&out).len() as u64 > round {
            round += 1;
            out.extend(stage.wrote(round, 1, "这一句。"));
        }
        out.extend(stage.coughs());
        out.extend(stage.after(300));
    }
    assert_eq!(opened(&out), [1, 1, 1]);
    for round in 1..=3 {
        let say = Action::Say { round, line: 1 };
        assert_eq!(out.iter().filter(|one| **one == say).count(), 2);
    }
    assert_eq!(stage.turn.state(), State::Listen);
}

#[test]
fn texts_keep_getting_in_for_five_noisy_minutes() {
    // 每 5 秒一条弹幕，旁边一直有认不出字的杂音，有一半连「没认出」都不报。
    let mut stage = Stage::default();
    let mut taken = Vec::new();
    let mut round = 0;
    for id in 1..=60 {
        let mut out = stage.voice();
        out.extend(stage.after(700));
        out.extend(stage.hush());
        out.extend(stage.text(id));
        if id % 2 == 0 {
            out.extend(stage.unheard());
        }
        out.extend(stage.after(3_000));
        assert_eq!(opened(&out), [id], "4 秒以内就交给它");
        taken.extend(opened(&out));
        round += 1;
        stage.answers(round, "回一句。");
    }
    assert_eq!(taken.len(), 60);
    assert!(stage.now >= 300_000);
}
