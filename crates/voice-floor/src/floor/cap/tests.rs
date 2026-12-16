//! 施工 LV-23：一轮最多说多久。一句播完、这一轮播出去的声音加起来不短于换会话时给的 `speak_max`，这一轮到此为止：排着的
//! 不播，正在播的那一句不在中间切；主人直接说的轮不管；没有闸（没给、0）时照旧；被闸住的轮说了话，间隔不翻倍；欠的致谢照
//! 完整播完的句子判断。

use crate::floor::stage::{Stage, paid, sentence, written};
use crate::{Action, Event, Kind, Previous, Reason, What, Why};

/// 换会话时给 `speak_max`（`None` 是没给），1000 来一条普通文字；后端 500 毫秒后出第一句，每句 `length` 毫秒，一共 `count` 句。
fn scene(speak_max: Option<u64>, length: u64, count: u64) -> Stage {
    let mut stage = Stage::new(7).player().backend(500, length, count);
    stage.at(
        0,
        Event::Switch {
            plain_after: None,
            speak_max,
        },
    );
    stage.at(1_000, written("T1", Kind::Plain));
    stage
}

fn played(stage: &Stage) -> Vec<u64> {
    stage.plays().into_iter().map(|(_, id)| id).collect()
}

fn capped(stage: &Stage) -> Vec<(u64, Action)> {
    stage.find(|action| matches!(action, Action::Capped { .. }))
}

fn stops(stage: &Stage) -> usize {
    stage.find(|action| *action == Action::Stop).len()
}

fn doubled(stage: &Stage) -> bool {
    stage
        .notes()
        .iter()
        .any(|(_, note)| matches!(note.what, What::Double(..)))
}

#[test]
fn five_sentences_of_two_seconds_stop_after_the_third() {
    let mut stage = scene(Some(5_000), 2_000, 5);
    stage.until(40_000);
    // 第一句 1500 开始播，三句播到 7500：6000 ≥ 5000。
    assert_eq!(played(&stage), [1, 2, 3]);
    assert_eq!(
        capped(&stage),
        [(
            7_500,
            Action::Capped {
                round: 1,
                spoken: 6_000
            }
        )]
    );
    let interrupts = stage.find(|action| matches!(action, Action::Interrupt { .. }));
    assert_eq!(interrupts.len(), 1);
    let (at, Action::Interrupt { round, reached }) = &interrupts[0] else {
        unreachable!()
    };
    assert_eq!((*at, *round), (7_500, 1));
    assert_eq!(reached.done, [1, 2, 3]);
    assert_eq!(reached.cut, None);
    // 播完的一句以后才看，所以没有「停下」。
    assert_eq!(stops(&stage), 0);
    assert!(stage.notes().iter().any(|(at, note)| *at == 7_500
        && note.what == What::Interrupt(1)
        && note.why == Why::Capped));
    // 「Capped」紧挨在「打断这一轮」前头。
    let index = |pick: &dyn Fn(&Action) -> bool| {
        stage
            .actions
            .iter()
            .position(|(_, action)| pick(action))
            .unwrap()
    };
    let capped_at = index(&|action| matches!(action, Action::Capped { .. }));
    let interrupt_at = index(&|action| matches!(action, Action::Interrupt { .. }));
    assert_eq!(capped_at + 1, interrupt_at);
}

#[test]
fn a_direct_round_plays_all_five() {
    let mut stage = scene(Some(5_000), 2_000, 5);
    stage.at(1_000, Event::Direct { round: 1 });
    stage.until(40_000);
    assert_eq!(played(&stage), [1, 2, 3, 4, 5]);
    assert!(capped(&stage).is_empty());
}

#[test]
fn one_long_sentence_is_played_to_its_end() {
    let mut stage = scene(Some(5_000), 8_000, 2);
    stage.until(40_000);
    assert_eq!(played(&stage), [1]);
    assert_eq!(stops(&stage), 0);
    assert!(
        stage
            .events
            .iter()
            .any(|(at, event)| *at == 9_500 && *event == Event::PlayEnded { id: 1 })
    );
    assert_eq!(
        capped(&stage),
        [(
            9_500,
            Action::Capped {
                round: 1,
                spoken: 8_000
            }
        )]
    );
}

#[test]
fn without_a_cap_all_five_are_played() {
    for speak_max in [None, Some(0)] {
        let mut stage = scene(speak_max, 2_000, 5);
        stage.until(40_000);
        assert_eq!(played(&stage), [1, 2, 3, 4, 5], "{speak_max:?}");
        assert!(capped(&stage).is_empty());
    }
}

/// 后端还没说结束（模型还在写）、排着的也都播完了：说够了一样收住。
#[test]
fn a_round_still_being_written_is_capped_too() {
    let mut stage = Stage::new(7).player();
    stage.at(
        0,
        Event::Switch {
            plain_after: None,
            speak_max: Some(5_000),
        },
    );
    stage.at(1_000, written("T1", Kind::Plain));
    stage.at(1_100, Event::RoundStarted { round: 1 });
    stage.at(1_200, sentence(1, 1, 3_000));
    stage.until(4_100);
    assert!(capped(&stage).is_empty());
    stage.at(4_300, sentence(1, 2, 3_000));
    stage.until(20_000);
    assert_eq!(played(&stage), [1, 2]);
    assert_eq!(
        capped(&stage),
        [(
            7_300,
            Action::Capped {
                round: 1,
                spoken: 6_000
            }
        )]
    );
}

/// 被闸住的轮说了话：间隔不翻倍；之后来的普通文字照平常的规则（离 AI 说完 4 秒）开新的一轮。
#[test]
fn a_capped_round_does_not_double_and_the_next_plain_text_starts_as_usual() {
    let mut stage = scene(Some(5_000), 2_000, 5);
    stage.until(8_000);
    stage.at(8_500, written("T2", Kind::Plain));
    stage.until(40_000);
    assert!(!doubled(&stage));
    let starts = stage.starts();
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(starts[1].0, 11_500);
    assert_eq!(starts[1].1.lines, ["T2"]);
    assert_eq!(starts[1].1.situation.previous, Previous::Capped);
    // 新的一轮也受这道闸管：第 6～8 句播了，第 9、10 句没播。
    assert_eq!(played(&stage), [1, 2, 3, 6, 7, 8]);
    assert_eq!(capped(&stage).len(), 2);
}

/// 付费的一轮：名字在没播的第四句里，照完整播完的句子判断没说到，补谢一轮；补谢的那一轮也受闸管。名字在播了的第一句里的
/// 不补。
#[test]
fn owed_thanks_are_judged_by_what_was_played() {
    let texts = ["第一句。", "第二句。", "第三句。", "谢谢阿青！", "再见。"];
    let mut stage = Stage::new(7).player().backend(500, 2_000, 5).texts(&texts);
    let speak_max = Some(5_000);
    stage.at(
        0,
        Event::Switch {
            plain_after: None,
            speak_max,
        },
    );
    stage.at(1_000, paid("P1", &["阿青"]));
    // 40 秒以后会有一轮「安静了很久」，不在这里看。
    stage.until(30_000);
    let starts = stage.starts();
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(starts[1].1.reason, Reason::Thanks);
    assert_eq!(capped(&stage).len(), 2);

    let texts = ["谢谢阿青！", "第二句。", "第三句。", "第四句。", "再见。"];
    let mut stage = Stage::new(7).player().backend(500, 2_000, 5).texts(&texts);
    stage.at(
        0,
        Event::Switch {
            plain_after: None,
            speak_max,
        },
    );
    stage.at(1_000, paid("P1", &["阿青"]));
    stage.until(30_000);
    assert_eq!(stage.starts().len(), 1);
    assert_eq!(capped(&stage).len(), 1);
}

/// 换到没给这个数的会话：没有闸。
#[test]
fn switching_to_a_scene_without_the_number_removes_the_cap() {
    let mut stage = Stage::new(7).player().backend(500, 2_000, 5);
    let switch = |speak_max| Event::Switch {
        plain_after: None,
        speak_max,
    };
    stage.at(0, switch(Some(5_000)));
    stage.at(100, switch(None));
    stage.at(1_000, written("T1", Kind::Plain));
    stage.until(40_000);
    assert_eq!(played(&stage), [1, 2, 3, 4, 5]);
}
