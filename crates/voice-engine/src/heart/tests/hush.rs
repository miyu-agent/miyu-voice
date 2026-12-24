//! 施工 LV-47 乙：口头让它停。AI 在说、或者有留着的、排着的时，麦克风这一头的一句是那几种说法：照「让它停」（场控停下、
//! 头脑收拾），这一句照旧记进台本，但不为它开一轮；AI 没在说也没有排着的不认；名单不空时只认名单里的人。

use voice_floor::To;
use voice_hear::{Confidence, Who};

use super::stage::{Call, Stage, named_config};
use crate::{Control, Entry, Msg, Thought};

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

/// 超过 12 个字的一句不认：照普通的一句处理（旧的一轮作废，为这句话再开一轮，施工 LV-76；原来是之后接着说旧的）。
#[test]
fn a_long_sentence_with_a_hush_word_is_not_a_hush() {
    let (mut stage, _) = speaking();
    stage.say(2_500, "我觉得你应该先别说了，然后听我讲");
    stage.advance(30_000);
    assert_eq!(hushed(&stage), 0);
    assert_eq!(starts(&stage), 2, "照普通的一句，再开一轮");
    assert_eq!(stage.plays().len(), 1, "旧的不再说");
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

/// 阿青叫了小满，小满说完了第一句（3 秒）、第二句播了一秒：这时阿青接话算对它说的。交回舞台和现在的时刻。
fn one_sentence_finished() -> (Stage, u64) {
    let (mut stage, _) = speaking();
    let second = stage.plays()[0].0 + 3_000;
    stage.advance(second + 1_000);
    assert_eq!(stage.plays().len(), 2);
    (stage, second + 1_000)
}

/// 施工 LV-69：它说完了一整句以后让它停，接着说的一句不算接它的话（只有一个人在说话、离那一句说完不到 8 秒）：判成不确定，
/// 30 秒里不开轮，30 秒过了也不算。快捷键、`miyu listen stop` 是同一个控制，口头的走 [`Entry::HushHeard`]，都一样。
#[test]
fn after_a_hush_the_next_words_are_not_taken_as_a_reply_to_the_ai() {
    let said_to_ai = |stage: &Stage| {
        stage.logged(
            |e| matches!(e, Entry::Judged { text, verdict, .. } if text.starts_with("大家") && verdict.to == To::Ai),
        )
    };
    // 对照：没有让它停，同样的一句算接话。
    let (mut stage, now) = one_sentence_finished();
    stage.advance(now + 2_000);
    stage.say(now + 3_000, "大家看这里");
    assert_eq!(said_to_ai(&stage), 1);

    let (mut stage, now) = one_sentence_finished();
    stage.at(now, Msg::Control(Control::Hush));
    stage.say(now + 6_000, "大家看这里");
    stage.advance(now + 29_000);
    assert_eq!((said_to_ai(&stage), starts(&stage)), (0, 1));
    stage.say(now + 31_000, "大家再看这里");
    assert_eq!(said_to_ai(&stage), 0);

    let (mut stage, now) = one_sentence_finished();
    stage.say(now, "别说了");
    assert_eq!(hushed(&stage), 1);
    stage.say(now + 4_000, "大家看这里");
    stage.advance(now + 30_000);
    assert_eq!((said_to_ai(&stage), starts(&stage)), (0, 1));

    // 叫名字、打开「对它说」：照样回。
    let (mut stage, now) = one_sentence_finished();
    stage.at(now, Msg::Control(Control::Hush));
    stage.say(now + 6_000, "小满，你接着说");
    assert_eq!(starts(&stage), 2);
    let (mut stage, now) = one_sentence_finished();
    stage.at(now, Msg::Control(Control::Hush));
    stage.at(now + 5_000, Msg::Control(Control::Address(true)));
    stage.say(now + 6_000, "你接着说");
    assert_eq!(starts(&stage), 2);
}

/// 施工 LV-69：「让它停」以后的 30 秒里，一句没说清对谁说的不开轮；叫了 AI 的名字、按 `miyu listen` 打开「对它说」以后说的
/// 照样回。
#[test]
fn after_a_hush_only_the_name_or_the_address_switch_gets_an_answer() {
    let hushed = || {
        let (mut stage, _) = speaking();
        stage.at(2_500, Msg::Control(Control::Hush));
        stage
    };
    let mut stage = hushed();
    stage.say(4_000, "今天天气不错");
    stage.advance(32_000);
    assert_eq!(starts(&stage), 1, "不确定的不开");

    let mut stage = hushed();
    stage.say(4_000, "小满，今天天气怎么样");
    assert_eq!(starts(&stage), 2, "叫了名字");

    let mut stage = hushed();
    stage.at(3_500, Msg::Control(Control::Address(true)));
    stage.say(4_000, "今天天气怎么样");
    assert_eq!(starts(&stage), 2, "打开了「对它说」");
}
