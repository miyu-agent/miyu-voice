//! 施工 LV-14：带了禁词的句子不合成、不播、不上字幕，记录里不写它的字；这一轮不是「它选择不说」；没念的照原来的先后告诉头脑。

use voice_turn::Outcome;

use super::stage::{Stage, named_config, plain};
use crate::{Clip, Control, Entry, Msg, RoundState, Speakable};

const WORD: &str = "样本禁词";

fn stage_with(speakable: Speakable) -> Stage {
    let mut stage = Stage::with(named_config(), speakable);
    stage.at(0, Msg::Banned(vec![WORD.to_string(), "  ".to_string()]));
    stage
}

fn answered(reply: &str) -> (Stage, u64) {
    let mut stage = stage_with(plain());
    stage.replies(&[reply]);
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    (stage, round)
}

#[test]
fn the_middle_sentence_is_withheld_and_only_noted_without_its_text() {
    let (mut stage, round) = answered("第一句。第二句带样本禁词。第三句。");
    stage.advance(20_000);
    assert_eq!(stage.synthesized(), ["第一句。", "第三句。"]);
    assert_eq!(stage.plays(), ["第一句。", "第三句。"]);
    assert_eq!(stage.shown(), ["第一句。", "第三句。"]);
    let withheld = Entry::Withheld {
        round,
        id: 2,
        word: 0,
    };
    assert_eq!(stage.logged(|e| *e == withheld), 1);
    assert_eq!(
        stage.states(round),
        [RoundState::Started, RoundState::Ended]
    );
    assert_eq!(stage.unspeakable(), ["第二句带样本禁词。"]);
    let logged = format!("{:?}", stage.entries());
    assert!(!logged.contains(WORD) && !logged.contains("第二句"));
}

/// 比的是原文和「念得出来」转换以后的字；词表换成空的就不过滤了。
#[test]
fn the_cleaned_text_counts_too_and_an_empty_list_filters_nothing() {
    let mut stage = stage_with(Box::new(|text: &str| Some(text.replace('*', ""))));
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.text(2_000, round, "样*本*禁词在这里。干净的一句。还有");
    assert_eq!(stage.synthesized(), ["干净的一句。"]);
    stage.at(2_100, Msg::Banned(Vec::new()));
    assert_eq!(stage.logged(|e| *e == Entry::Banned { words: 0 }), 1);
    stage.text(2_200, round, "样本禁词又来了。结束");
    assert_eq!(
        stage.synthesized(),
        ["干净的一句。", "还有样本禁词又来了。"]
    );
}

#[test]
fn a_round_of_only_withheld_sentences_is_not_silent() {
    let (mut stage, round) = answered("样本禁词一。样本禁词二。");
    stage.advance(10_000);
    assert!(stage.plays().is_empty());
    assert_eq!(
        stage.states(round),
        [RoundState::Started, RoundState::Ended]
    );
    assert_eq!(stage.unspeakable(), ["样本禁词一。", "样本禁词二。"]);
}

/// 被停下的时候：拿掉的和没念的合成一条，照原来的先后；停在半句上的那一句不算没念。
#[test]
fn an_interruption_merges_withheld_and_unread_in_order() {
    let (mut stage, _) = answered("第一句很长。第二句样本禁词。第三句。");
    stage.clip_ms = 6_000;
    stage.advance(5_100);
    // 1.9 秒开轮，2.9 秒写好，3 秒合成好第一句。
    stage.press(5_100, Control::Stop);
    assert_eq!(stage.heard(), [(vec![], "第一".to_string())]);
    assert_eq!(stage.unsaid(), ["第二句样本禁词。", "第三句。"]);
}

/// 付费的名字只在被拿掉的那一句里：没念到，再来一轮补。
#[test]
fn a_name_only_in_a_withheld_sentence_is_still_owed() {
    let mut stage = stage_with(plain());
    stage.replies(&["谢谢阿花的样本禁词。祝你开心。", "谢谢阿花！"]);
    let id = stage.paid(1_000, &["阿花"]);
    stage.advance(20_000);
    assert_eq!(stage.opened().len(), 2);
    assert_eq!(stage.names(), [vec![], vec!["阿花".to_string()]]);
    assert_eq!(stage.settled(), [(id, Outcome::Answered)]);
}

#[test]
fn a_voice_with_a_banned_word_is_withheld() {
    let mut stage = stage_with(plain());
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    for (at, text) in [(2_000, "念样本禁词"), (2_100, "念干净的")] {
        let clip = Clip {
            audio: text.as_bytes().to_vec(),
            duration: 1_000,
        };
        let text = text.to_string();
        stage.at(at, Msg::Voice { round, text, clip });
    }
    stage.end(2_200, round);
    stage.advance(10_000);
    assert_eq!(stage.plays(), ["念干净的"]);
    assert_eq!(stage.unspeakable(), ["念样本禁词"]);
}
