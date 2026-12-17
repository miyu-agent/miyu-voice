//! 施工 LV-23、LV-25（经过心脏）：场景定了一轮最多说多久（`Control::Switch` 的 `speak_max`）。一句播完、这一轮说够了（或者
//! 完整播过一句以后，下一句播了会超），排着的、还在
//! 合成的都不念，叫头脑收住这一轮（不是打断），没念的句子告诉头脑，记一笔 `Capped`；主人直接说的轮不管；正在播的那一句不在
//! 中间切；被闸住的轮不是「它选择不说」。场控里的规则另有单元测试（`voice-floor` 的 `cap/tests.rs`）。

use voice_floor::{Kind, What, Written};

use super::stage::{Call, Stage, named_config};
use crate::{Control, Entry, Msg, RoundState, Thought};

const FIVE: &str = "第一句。第二句。第三句。第四句。第五句。";

/// 换会话时给 `speak_max`，1000 来一条普通文字，头脑说开始了。交回舞台和轮的编号。
fn plain_round(speak_max: Option<u64>) -> (Stage, u64) {
    let mut stage = Stage::new(named_config());
    let switch = Control::Switch {
        plain_after: None,
        speak_max,
    };
    stage.at(0, Msg::Control(switch));
    let written = Written {
        id: "T1".to_string(),
        from: "样本观众".to_string(),
        text: "随便".to_string(),
        kind: Kind::Plain,
    };
    stage.post(1_000, Msg::Written(written));
    let round = stage.round();
    stage.think(1_100, Thought::Started { round });
    (stage, round)
}

fn text(stage: &mut Stage, at: u64, round: u64, text: &str) {
    let text = text.to_string();
    stage.think(at, Thought::Text { round, text });
}

/// 头脑一下子写完五句、说结束了，每句合成成 `duration` 毫秒，走到 30 秒。
fn five(stage: &mut Stage, round: u64, duration: u64) {
    text(stage, 1_200, round, FIVE);
    stage.think(1_210, Thought::Ended { round });
    stage.synth_all(1_300, duration);
    stage.advance(30_000);
}

fn plays(stage: &Stage) -> usize {
    stage.plays().len()
}

fn count(stage: &Stage, test: impl Fn(&Call) -> bool) -> usize {
    stage.calls().iter().filter(|call| test(call)).count()
}

fn capped(stage: &Stage) -> Vec<(u64, u64, usize)> {
    stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|entry| match entry {
            Entry::Capped {
                round,
                spoken,
                dropped,
            } => Some((*round, *spoken, *dropped)),
            _ => None,
        })
        .collect()
}

/// 没念的第三到第五句。
fn three_to_five() -> Vec<String> {
    ["第三句。", "第四句。", "第五句。"]
        .map(str::to_string)
        .to_vec()
}

fn unsaid(stage: &Stage) -> Vec<(u64, Vec<String>)> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Unsaid { round, texts } => Some((round, texts)),
            _ => None,
        })
        .collect()
}

#[test]
fn the_round_stops_after_the_second_sentence_and_the_rest_is_handed_back() {
    let (mut stage, round) = plain_round(Some(5_000));
    five(&mut stage, round, 2_000);
    // 两句 4000，第三句播了会到 6000 > 5000（施工 LV-25），不开始。
    assert_eq!(plays(&stage), 2);
    assert_eq!(count(&stage, |call| *call == Call::Cancel(round)), 1);
    assert_eq!(
        count(&stage, |call| matches!(call, Call::Interrupt { .. })),
        0,
        "收住不是打断：不记听到了哪里"
    );
    assert_eq!(
        count(&stage, |call| *call == Call::Stop),
        0,
        "不在一句中间切"
    );
    assert_eq!(unsaid(&stage), [(round, three_to_five())]);
    assert_eq!(capped(&stage), [(round, 4_000, 3)]);
    let interrupted = |e: &Entry| matches!(e, Entry::Round { state: RoundState::Interrupted, round: r } if *r == round);
    assert_eq!(stage.logged(interrupted), 1);
    let silent = |e: &Entry| {
        matches!(
            e,
            Entry::Round {
                state: RoundState::Silent,
                ..
            }
        )
    };
    assert_eq!(stage.logged(silent), 0);
    // 记录里 Capped 在这一轮的 interrupted 前头。
    let entries = stage.entries.lock().unwrap().clone();
    let capped_at = entries
        .iter()
        .position(|e| matches!(e, Entry::Capped { .. }));
    let interrupted_at = entries.iter().position(interrupted);
    assert!(capped_at < interrupted_at, "{entries:?}");
}

#[test]
fn a_direct_round_plays_all_five() {
    let (mut stage, round) = plain_round(Some(5_000));
    stage.think(1_150, Thought::Direct { round });
    five(&mut stage, round, 2_000);
    assert_eq!(plays(&stage), 5);
    assert_eq!(count(&stage, |call| matches!(call, Call::Cancel(_))), 0);
    assert!(capped(&stage).is_empty());
}

#[test]
fn without_a_cap_all_five_are_played() {
    for speak_max in [None, Some(0)] {
        let (mut stage, round) = plain_round(speak_max);
        five(&mut stage, round, 2_000);
        assert_eq!(plays(&stage), 5, "{speak_max:?}");
        assert!(capped(&stage).is_empty());
    }
}

#[test]
fn a_sentence_longer_than_the_cap_is_played_to_its_end() {
    let (mut stage, round) = plain_round(Some(5_000));
    text(&mut stage, 1_200, round, "很长的一句。后面一句。");
    stage.think(1_210, Thought::Ended { round });
    stage.synth_all(1_300, 8_000);
    stage.advance(30_000);
    assert_eq!(plays(&stage), 1);
    assert_eq!(count(&stage, |call| *call == Call::Stop), 0);
    assert_eq!(capped(&stage), [(round, 8_000, 1)]);
    assert_eq!(unsaid(&stage), [(round, vec!["后面一句。".to_string()])]);
}

/// 还在合成的句子也不念、告诉头脑没说出来，合成的那一头丢掉这一轮排着的。
#[test]
fn sentences_still_being_synthesized_are_dropped_too() {
    let (mut stage, round) = plain_round(Some(5_000));
    text(&mut stage, 1_200, round, FIVE);
    stage.think(1_210, Thought::Ended { round });
    for _ in 0..3 {
        stage.synth(1_300, Ok(2_000));
    }
    stage.advance(30_000);
    // 排着的第三句和还在合成的第四、五句都不念。
    assert_eq!(plays(&stage), 2);
    assert_eq!(count(&stage, |call| *call == Call::Forget(round)), 1);
    assert_eq!(unsaid(&stage), [(round, three_to_five())]);
    assert_eq!(capped(&stage), [(round, 4_000, 3)]);
}

/// 模型还在写：写出来、切成句子的照常交回；还没写完的半句不管；之后迟到的字都过期，不再出声。
#[test]
fn a_round_still_being_written_is_cancelled_and_late_text_is_stale() {
    let (mut stage, round) = plain_round(Some(5_000));
    text(&mut stage, 1_200, round, "第一句。第二句。第三句。还没写完");
    stage.synth_all(1_300, 2_000);
    stage.advance(8_000);
    // 两句 4000，排着的第三句播了会超（施工 LV-25）：收住，第三句交回；还没写完的半句不管。
    assert_eq!(plays(&stage), 2);
    assert_eq!(count(&stage, |call| *call == Call::Cancel(round)), 1);
    assert_eq!(capped(&stage), [(round, 4_000, 1)]);
    assert_eq!(unsaid(&stage), [(round, vec!["第三句。".to_string()])]);
    text(&mut stage, 8_100, round, "的半句。第五句。");
    stage.think(8_200, Thought::Ended { round });
    stage.advance(30_000);
    assert_eq!(plays(&stage), 2);
    assert!(
        !stage
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Synthesize { id, .. } if *id > 3))
    );
}

/// 被闸住的轮说了话：间隔不翻倍；下一条普通文字照平常的规则开新的一轮。
#[test]
fn a_capped_round_is_not_silent_and_the_next_plain_text_starts_a_round() {
    let (mut stage, round) = plain_round(Some(5_000));
    five(&mut stage, round, 2_000);
    let written = Written {
        id: "T2".to_string(),
        from: "样本观众".to_string(),
        text: "第二条".to_string(),
        kind: Kind::Plain,
    };
    stage.post(31_000, Msg::Written(written));
    assert_eq!(stage.round(), round + 1);
    let doubled =
        |e: &Entry| matches!(e, Entry::Floor(note) if matches!(note.what, What::Double(..)));
    assert_eq!(stage.logged(doubled), 0);
}
