//! 施工 LV-21 甲：括号里的旁白不念。去掉以后还有要念的字的念剩下的、字幕也写剩下的；没有了的整句不合成、不念、不上字幕，不算被
//! 禁词拿掉；一轮全是这样的和交回空回答一样（它选择不说）。先去括号，再查禁词。朗读工具交来的语音不管。

use voice_turn::Outcome;

use super::stage::Stage;
use crate::{Clip, Entry, Msg, RoundState, speaks};

fn answered(reply: &str) -> (Stage, u64, u64) {
    let mut stage = Stage::new();
    stage.replies(&[reply]);
    let id = stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.advance(20_000);
    (stage, round, id)
}

#[test]
fn a_round_of_only_asides_is_handled_like_an_empty_answer() {
    for (reply, asides) in [("（不插话。）（这次就不插话了，先听着。）", 2), ("", 0)]
    {
        let (stage, round, id) = answered(reply);
        assert!(stage.synthesized().is_empty());
        assert!(stage.plays().is_empty());
        assert!(stage.unsaid().is_empty());
        assert_eq!(stage.logged(|e| matches!(e, Entry::Aside { .. })), asides);
        assert_eq!(stage.logged(|e| matches!(e, Entry::Withheld { .. })), 0);
        assert_eq!(
            stage.states(round),
            [RoundState::Started, RoundState::Silent]
        );
        assert_eq!(stage.settled(), [(id, Outcome::Silent)]);
        assert!(!format!("{:?}", stage.entries()).contains("插话"));
    }
}

#[test]
fn the_rest_outside_the_brackets_is_said_and_shown() {
    let (stage, round, _) =
        answered("（笑）弹幕挺热闹啊。（不插话。）这个(也就是那个)可以。他说（没说完。");
    let said = ["弹幕挺热闹啊。", "这个可以。", "他说（没说完。"];
    assert_eq!(stage.synthesized(), said);
    assert_eq!(stage.plays(), said);
    assert_eq!(stage.shown(), said);
    assert_eq!(stage.logged(|e| *e == Entry::Aside { round, chars: 6 }), 1);
    assert_eq!(
        stage.states(round),
        [RoundState::Started, RoundState::Ended]
    );
    assert!(stage.unsaid().is_empty());
}

/// 词只在括号里的照常念剩下的；括号外面带词的照样拿掉，告诉头脑的是去过括号的字。
#[test]
fn brackets_are_stripped_before_the_banned_words() {
    let mut stage = Stage::new();
    stage.at(0, Msg::Banned(vec!["样本禁词".to_string()]));
    stage.replies(&["（样本禁词）照常念。（旁白）样本禁词在外面。"]);
    stage.say(0, "小满，说点什么");
    stage.advance(20_000);
    assert_eq!(stage.plays(), ["照常念。"]);
    assert_eq!(stage.shown(), ["照常念。"]);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Withheld { .. })), 1);
    assert_eq!(stage.unspeakable(), ["样本禁词在外面。"]);
}

#[test]
fn a_voice_from_the_reading_tool_keeps_its_brackets() {
    let mut stage = Stage::new();
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    let text = "（笑）念这一段😀".to_string();
    let clip = Clip {
        audio: vec![1],
        duration: 1_000,
    };
    stage.at(2_000, Msg::Voice { round, text, clip });
    stage.end(2_100, round);
    stage.advance(10_000);
    assert_eq!(stage.plays().len(), 1);
    assert_eq!(stage.shown(), ["（笑）念这一段😀"]);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Aside { .. })), 0);
}

/// 一句里有没有要念的字，宿主照它判（施工 LV-37）。
#[test]
fn speaks_is_false_for_a_sentence_that_is_only_an_aside() {
    assert!(!speaks("（不插话。）"));
    assert!(!speaks("（笑）……"));
    assert!(!speaks("？！"));
    assert!(speaks("（笑）好的。"));
    assert!(speaks("好的。"));
    assert!(speaks("(也就是那个)可以"));
}
