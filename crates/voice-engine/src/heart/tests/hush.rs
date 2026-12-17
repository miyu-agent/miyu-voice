//! 施工 LV-47 乙：口头让它停。AI 在说、或者有留着的、排着的时，麦克风这一头的一句是那几种说法：照「让它停」（场控停下、
//! 头脑收拾），这一句照旧记进台本，但不为它开一轮；AI 没在说也没有排着的不认；名单不空时只认名单里的人。

use voice_hear::{Confidence, Who};

use super::stage::{Call, Stage, named_config};
use crate::{Entry, Msg, Thought};

/// 阿青叫了小满，小满回两句（各 3 秒）、第一句开播。交回舞台和轮。
fn speaking() -> (Stage, u64) {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.think(1_200, Thought::Started { round });
    stage.think(
        1_200,
        Thought::Text {
            round,
            text: "第一句说完了。第二句也说完了。".to_string(),
        },
    );
    stage.think(1_250, Thought::Ended { round });
    stage.synth_all(1_300, 3_000);
    stage.advance(2_000);
    assert_eq!(stage.plays().len(), 1);
    (stage, round)
}

fn hushed(stage: &Stage) -> usize {
    stage
        .calls()
        .iter()
        .filter(|call| **call == Call::Hushed)
        .count()
}

fn starts(stage: &Stage) -> usize {
    stage
        .calls()
        .iter()
        .filter(|call| matches!(call, Call::Start { .. }))
        .count()
}

/// 名单空：阿青说「闭嘴」。这一句照旧记进台本，场控「让它停」（留着的那一轮作废、交打断），头脑听说了，不为它开轮。
#[test]
fn a_hush_word_while_speaking_hushes_and_starts_nothing() {
    let (mut stage, round) = speaking();
    stage.say(2_500, "闭嘴！");
    stage.advance(30_000);
    assert_eq!(hushed(&stage), 1);
    assert_eq!(
        stage.logged(|e| matches!(e, Entry::HushHeard { line } if line == "L2")),
        1
    );
    assert!(
        stage
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Record(line) if line.text == "闭嘴！"))
    );
    assert!(
        stage
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Interrupt { round: r, .. } if *r == round))
    );
    assert_eq!(starts(&stage), 1, "只有原来那一轮");
    assert_eq!(stage.plays().len(), 1, "不接着说");
}

/// 什么都说完了以后说「停一下」：不认（平常聊天里说到这些词不算）。
#[test]
fn a_hush_word_when_nothing_is_left_is_not_a_hush() {
    let (mut stage, _) = speaking();
    stage.advance(20_000);
    stage.say(20_000, "停一下");
    stage.advance(30_000);
    assert_eq!(hushed(&stage), 0);
    assert_eq!(stage.logged(|e| matches!(e, Entry::HushHeard { .. })), 0);
}

/// 超过 12 个字的一句不认：照普通的一句处理（AI 被打断留着，之后接着说）。
#[test]
fn a_long_sentence_with_a_hush_word_is_not_a_hush() {
    let (mut stage, _) = speaking();
    stage.say(2_500, "我觉得你应该先别说了，然后听我讲");
    stage.advance(30_000);
    assert_eq!(hushed(&stage), 0);
    assert_eq!(stage.plays().len(), 3, "第一句从头再播，接着第二句");
}

/// 名单不空：名单外的人说不认；名单里的人、把握确定的认，不确定的不认。
#[test]
fn with_owners_only_a_sure_owner_can_hush() {
    let (mut stage, _) = speaking();
    stage.owners.lock().unwrap().push("主人甲".to_string());
    stage.say(2_500, "闭嘴");
    stage.advance(30_000);
    assert_eq!(hushed(&stage), 0, "阿青不是主人");
    let (mut stage, _) = speaking();
    stage.owners.lock().unwrap().push("阿青".to_string());
    stage.at(2_500, Msg::Onset { at: 2_500 });
    stage.at(3_500, Msg::Quiet { at: 3_500 });
    let piece = stage.piece(
        3_500,
        (2_500, 3_500),
        Some(Who::Named("阿青".to_string())),
        Confidence::Unsure,
    );
    stage.heard(3_600, piece, "闭嘴", true);
    assert_eq!(hushed(&stage), 0, "把握不确定");
    stage.say(4_000, "闭嘴");
    assert_eq!(hushed(&stage), 1);
}
