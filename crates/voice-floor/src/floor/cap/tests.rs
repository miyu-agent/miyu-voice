//! 施工 LV-23、LV-25：一轮最多说多久。一句播完、这一轮播出去的声音加起来不短于换会话时给的 `speak_max`，或者已经完整播过
//! 一句、排在最前面的那一句播了会超过它（严格大于），这一轮到此为止：排着的不播，正在播的那一句不在中间切；头一句不管多长都
//! 播；主人直接说的轮不管；没有闸（没给、0）时照旧；被闸住的轮说了话，间隔不翻倍；欠的致谢照完整播完的句子判断。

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
    stage.post(1_000, written("T1", Kind::Plain));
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

/// 施工 LV-25 验收 1 的头一个例子：闸 5000、五句各 2000。
#[test]
fn five_sentences_of_two_seconds_stop_after_the_second() {
    let mut stage = scene(Some(5_000), 2_000, 5);
    stage.until(40_000);
    // 第一句 1500 开始播，两句播到 5500：4000；再播一句会到 6000 > 5000，第三句不开始。
    assert_eq!(played(&stage), [1, 2]);
    assert_eq!(
        capped(&stage),
        [(
            5_500,
            Action::Capped {
                round: 1,
                spoken: 4_000
            }
        )]
    );
    // 没播的三句（3、4、5）落闸以前都交来了、排着，落闸以后不播。
    let delivered: Vec<u64> = stage
        .events
        .iter()
        .filter_map(|(at, event)| match event {
            Event::Sentence(sentence) if *at < 5_500 => Some(sentence.id),
            _ => None,
        })
        .collect();
    assert_eq!(delivered, [1, 2, 3, 4, 5]);
    let interrupts = stage.find(|action| matches!(action, Action::Interrupt { .. }));
    assert_eq!(interrupts.len(), 1);
    let (at, Action::Interrupt { round, reached }) = &interrupts[0] else {
        unreachable!()
    };
    assert_eq!((*at, *round), (5_500, 1));
    assert_eq!(reached.done, [1, 2]);
    assert_eq!(reached.cut, None);
    // 播完的一句以后才看，所以没有「停下」。
    assert_eq!(stops(&stage), 0);
    assert!(stage.notes().iter().any(|(at, note)| *at == 5_500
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

/// 施工 LV-25 验收 1：闸 10000、一句 15000（后面还有一句）：头一句不管多长都播，播完这一句为止。
#[test]
fn one_long_sentence_is_played_to_its_end() {
    let mut stage = scene(Some(10_000), 15_000, 2);
    // 落闸以后 40 秒会有一轮「安静了很久」，不在这里看。
    stage.until(50_000);
    assert_eq!(played(&stage), [1]);
    assert_eq!(stops(&stage), 0);
    assert!(
        stage
            .events
            .iter()
            .any(|(at, event)| *at == 16_500 && *event == Event::PlayEnded { id: 1 })
    );
    assert_eq!(
        capped(&stage),
        [(
            16_500,
            Action::Capped {
                round: 1,
                spoken: 15_000
            }
        )]
    );
}

/// 1000 来一条普通文字，1100 后端说开始，1200 一下子交来几句（编号从 1 起，时长照给的），1210 说结束；走到 `until`。
fn written_at_once(speak_max: u64, lengths: &[u64], until: u64) -> Stage {
    let mut stage = Stage::new(7).player();
    stage.at(
        0,
        Event::Switch {
            plain_after: None,
            speak_max: Some(speak_max),
        },
    );
    stage.post(1_000, written("T1", Kind::Plain));
    stage.at(1_100, Event::RoundStarted { round: 1 });
    for (id, length) in (1..).zip(lengths) {
        stage.plan(1_200, sentence(1, id, *length));
    }
    stage.plan(1_210, Event::RoundEnded { round: 1 });
    stage.until(until);
    stage
}

/// 施工 LV-25 验收 1：闸 10000、三句 9000、12000、3000：第一句 9000 没到数，第二句播了会到 21000，不开始，只播第一句。
#[test]
fn the_sentence_that_would_go_over_does_not_start() {
    let stage = written_at_once(10_000, &[9_000, 12_000, 3_000], 40_000);
    assert_eq!(played(&stage), [1]);
    assert_eq!(stops(&stage), 0);
    assert_eq!(
        capped(&stage),
        [(
            10_200,
            Action::Capped {
                round: 1,
                spoken: 9_000
            }
        )]
    );
    let interrupts = stage.find(|action| matches!(action, Action::Interrupt { .. }));
    let [(10_200, Action::Interrupt { round: 1, reached })] = interrupts.as_slice() else {
        panic!("{interrupts:?}")
    };
    assert_eq!(reached.done, [1]);
    assert_eq!(reached.cut, None);
}

/// 施工 LV-25 验收 1：闸 5000、两句 2000 和 3000：加起来正好等于闸，不算超（严格大于才拦），两句都播，照常收尾。
#[test]
fn a_round_that_reaches_the_cap_exactly_plays_both() {
    let stage = written_at_once(5_000, &[2_000, 3_000], 40_000);
    assert_eq!(played(&stage), [1, 2]);
    assert!(capped(&stage).is_empty());
    assert!(
        stage
            .find(|action| matches!(action, Action::Interrupt { .. }))
            .is_empty()
    );
    assert!(stage.noted(What::Finish(1)));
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

/// 闸 5000，1000 来一条普通文字，1100 后端说开始，1200 交来 3000 毫秒的第一句，走到 4100（第一句还在播）。
fn still_written() -> Stage {
    let mut stage = Stage::new(7).player();
    stage.at(
        0,
        Event::Switch {
            plain_after: None,
            speak_max: Some(5_000),
        },
    );
    stage.post(1_000, written("T1", Kind::Plain));
    stage.at(1_100, Event::RoundStarted { round: 1 });
    stage.at(1_200, sentence(1, 1, 3_000));
    stage.until(4_100);
    stage
}

/// 后端还没说结束（模型还在写）、排着的也都播完了：说够了一样收住。第二句 2000：3000 + 2000 正好等于闸，照常播；播完是
/// 5000，后端还没说结束，收住。
#[test]
fn a_round_still_being_written_is_capped_too() {
    let mut stage = still_written();
    assert!(capped(&stage).is_empty());
    stage.at(4_300, sentence(1, 2, 2_000));
    stage.until(20_000);
    assert_eq!(played(&stage), [1, 2]);
    assert_eq!(
        capped(&stage),
        [(
            6_300,
            Action::Capped {
                round: 1,
                spoken: 5_000
            }
        )]
    );
}

/// 模型还在写、第一句播完了：交来的第二句播了会超（3000 + 3000 > 5000），交来的那一刻就收住，不开始。
#[test]
fn a_sentence_that_arrives_late_and_would_go_over_does_not_start() {
    let mut stage = still_written();
    assert!(capped(&stage).is_empty());
    stage.at(4_300, sentence(1, 2, 3_000));
    stage.until(20_000);
    assert_eq!(played(&stage), [1]);
    assert_eq!(
        capped(&stage),
        [(
            4_300,
            Action::Capped {
                round: 1,
                spoken: 3_000
            }
        )]
    );
}

/// 被闸住的轮说了话：间隔不翻倍；之后来的普通文字照平常的规则（离 AI 说完 4 秒）开新的一轮。
#[test]
fn a_capped_round_does_not_double_and_the_next_plain_text_starts_as_usual() {
    let mut stage = scene(Some(5_000), 2_000, 5);
    stage.until(8_000);
    stage.post(8_500, written("T2", Kind::Plain));
    stage.until(40_000);
    assert!(!doubled(&stage));
    let starts = stage.starts();
    assert_eq!(starts.len(), 2, "{starts:?}");
    // 第一轮 5500 落闸：离 AI 说完 4 秒是 9500。
    assert_eq!(starts[1].0, 9_500);
    assert_eq!(starts[1].1.lines, ["T2"]);
    assert_eq!(starts[1].1.situation.previous, Previous::Capped);
    // 新的一轮也受这道闸管：第 6、7 句播了，第 8～10 句没播。
    assert_eq!(played(&stage), [1, 2, 6, 7]);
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
    stage.post(1_000, paid("P1", &["阿青"]));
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
    stage.post(1_000, paid("P1", &["阿青"]));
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
    stage.post(1_000, written("T1", Kind::Plain));
    stage.until(40_000);
    assert_eq!(played(&stage), [1, 2, 3, 4, 5]);
}
