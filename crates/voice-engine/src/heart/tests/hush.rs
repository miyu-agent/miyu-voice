//! 施工 LV-47 乙：口头让它停。只在那段人声开始的时候它在想、说、做才算；登记了主人的只认主人。这一句照旧记进台本，不为它开轮。
//! 之后 30 秒安静期：只有主人叫名字、付费的叫得动；按「对它说」结束安静期。

use voice_turn::Outcome;

use super::stage::{Call, Stage};
use crate::{Control, Entry, RoundState, Written};

/// 阿青叫了小满，小满回两句（各 3 秒），第一句从 3 秒起念。
fn speaking() -> (Stage, u64) {
    let mut stage = Stage::new();
    stage.clip_ms = 3_000;
    stage.replies(&["第一句说完了。第二句也说完了。"]);
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.advance(3_500);
    assert_eq!(stage.plays().len(), 1);
    (stage, round)
}

fn hushed(stage: &Stage) -> usize {
    stage.logged(|e| matches!(e, Entry::HushHeard { .. }))
}

#[test]
fn a_hush_word_while_speaking_stops_it_and_starts_nothing() {
    let (mut stage, round) = speaking();
    let line = stage.say(3_500, "闭嘴！");
    stage.advance(60_000);
    assert_eq!(hushed(&stage), 1);
    let recorded = |call: &Call| matches!(call, Call::Record(line) if line.text == "闭嘴！");
    assert!(stage.calls().iter().any(recorded));
    assert_eq!(stage.opened().len(), 1);
    assert_eq!(stage.plays().len(), 1, "不接着说");
    assert!(stage.settled().contains(&(line, Outcome::Dropped)));
    assert_eq!(
        stage.states(round),
        [RoundState::Started, RoundState::Interrupted]
    );
}

/// 想的时候也算；它没在想、说、做的时候开始说的不算，照普通的一句回。
#[test]
fn a_hush_word_counts_only_when_the_voice_began_while_it_was_busy() {
    let mut stage = Stage::new();
    stage.say(0, "小满，说点什么");
    stage.say(2_000, "别说了");
    assert_eq!(hushed(&stage), 1, "在想");

    let mut stage = Stage::new();
    stage.say(0, "你先停一下");
    stage.advance(30_000);
    assert_eq!((hushed(&stage), stage.opened().len()), (0, 1), "没在做什么");
}

#[test]
fn a_long_sentence_with_a_hush_word_is_not_a_hush() {
    let (mut stage, _) = speaking();
    stage.say(3_500, "我觉得你应该先别说了，然后听我讲");
    stage.advance(30_000);
    assert_eq!((hushed(&stage), stage.opened().len()), (0, 2));
}

/// 登记了主人的只认主人；一个都没有登记的谁说都认；主人私聊里谁说都认。
#[test]
fn only_an_owner_can_hush_when_there_is_one() {
    for (owners, counts) in [
        (Some(&["主人甲"][..]), 0),
        (Some(&["阿青"][..]), 1),
        (Some(&[][..]), 1),
        (None, 1),
    ] {
        let (mut stage, _) = speaking();
        stage.owners(owners);
        stage.say(3_500, "闭嘴");
        assert_eq!(hushed(&stage), counts, "{owners:?}");
    }
}

#[test]
fn the_owner_can_type_it_too() {
    let (mut stage, _) = speaking();
    let id = stage.book.id();
    let text = "别说了".to_string();
    stage.at(3_600, crate::Msg::Written(Written::Owner { id, text }));
    stage.advance(30_000);
    assert_eq!((hushed(&stage), stage.plays().len()), (1, 1));
}

/// 安静期里：弹幕、没叫名字的话不回；主人叫了名字、按了「对它说」的、付费的照样回；过了 30 秒都回。
#[test]
fn after_a_stop_only_a_name_the_talk_key_or_a_gift_gets_an_answer() {
    let stopped = || {
        let (mut stage, _) = speaking();
        stage.press(3_600, Control::Stop);
        stage
    };
    let opened = |stage: &Stage| stage.opened().len();

    let mut stage = stopped();
    stage.say(6_000, "今天天气不错");
    let chat = stage.chat(9_000);
    stage.advance(33_500);
    assert_eq!(opened(&stage), 1);
    stage.advance(33_700);
    assert_eq!(opened(&stage), 2);
    assert!(stage.opened()[1].1.contains(&chat));

    let mut stage = stopped();
    stage.say(6_000, "小满，今天天气怎么样");
    assert_eq!(opened(&stage), 2, "叫了名字");

    let mut stage = stopped();
    stage.press(5_500, Control::Talk(true));
    stage.say(6_000, "今天天气怎么样");
    assert_eq!(opened(&stage), 2, "按了「对它说」");

    let mut stage = stopped();
    stage.paid(6_000, &["阿花"]);
    assert_eq!(opened(&stage), 2, "付费的");
}
