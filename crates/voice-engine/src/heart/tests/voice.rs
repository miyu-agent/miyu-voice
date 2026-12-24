//! 施工 LV-12：声音已经有了的一句（朗读工具交出的语音）。排在这一轮已经写的句子后面、不合成；之后和合成好的句子一样；只有它的
//! 一轮不是「它选择不说」；那一轮已经结束、作废了的不播，文字告诉头脑没念。

use super::stage::{Stage, named_config};
use crate::{Clip, Control, Entry, Msg, RoundState, Stale, Thought};

fn voice(stage: &mut Stage, at: u64, round: u64, text: &str, duration: u64) {
    let clip = Clip {
        audio: text.as_bytes().to_vec(),
        duration,
    };
    let text = text.to_string();
    stage.at(at, Msg::Voice { round, text, clip });
}

fn begun() -> (Stage, u64) {
    let mut stage = Stage::new();
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    (stage, round)
}

/// 攒着的半句先交出去；照先后播，字幕是它的文字。
#[test]
fn a_voice_goes_after_the_text_already_given_and_is_not_synthesized() {
    let (mut stage, round) = begun();
    stage.text(2_000, round, "先说一句。还有");
    voice(&mut stage, 2_010, round, "念的这一句", 1_500);
    stage.end(2_020, round);
    stage.advance(20_000);
    assert_eq!(stage.synthesized(), ["先说一句。", "还有"]);
    let all = ["先说一句。", "还有", "念的这一句"];
    assert_eq!(stage.plays(), all);
    assert_eq!(stage.shown(), all);
}

#[test]
fn a_round_with_only_a_voice_is_not_silent() {
    let (mut stage, round) = begun();
    stage.think(2_000, Thought::Working { round });
    voice(&mut stage, 2_100, round, "", 1_000);
    stage.end(2_200, round);
    stage.advance(20_000);
    assert_eq!(stage.plays().len(), 1);
    assert_eq!(
        stage.states(round),
        [RoundState::Started, RoundState::Ended]
    );
}

/// 念着的时候有人出声就停；没有字的，用交来的那份声音从头再念。让它停的时候念到了哪里照它的文字算。
#[test]
fn a_voice_is_held_and_replayed_like_any_sentence() {
    let (mut stage, round) = begun();
    voice(&mut stage, 2_000, round, "一二三四五六七八九十", 4_000);
    stage.end(2_010, round);
    stage.voice(3_000, 500, &[("阿青", "")]);
    // 3.3 秒停下；4.1 秒认完，从头再念。
    stage.advance(6_500);
    let again = ["一二三四五六七八九十", "一二三四五六七八九十"];
    assert_eq!(stage.plays(), again);
    stage.press(6_500, Control::Stop);
    let (_, reached) = &stage.heard()[0];
    assert!("一二三四五六七八九十".starts_with(reached.as_str()));
    assert_eq!(reached.chars().count(), 5, "{reached}");
}

#[test]
fn a_late_voice_is_not_played_and_its_text_is_unsaid() {
    let (mut stage, round) = begun();
    stage.end(2_000, round);
    voice(&mut stage, 2_100, round, "晚到的一句", 1_000);
    voice(&mut stage, 2_200, round + 7, "别的轮", 1_000);
    voice(&mut stage, 2_300, round, "", 1_000);
    stage.say(5_000, "小满，再说点");
    let second = stage.round();
    assert_ne!(second, round);
    stage.press(7_000, Control::Stop);
    voice(&mut stage, 7_100, second, "停下以后才到", 1_000);
    stage.advance(20_000);
    assert!(stage.plays().is_empty());
    assert_eq!(stage.unsaid(), ["晚到的一句", "别的轮", "停下以后才到"]);
    let late = Entry::Stale { what: Stale::Voice };
    assert_eq!(stage.logged(|e| *e == late), 4);
}

/// 交给合成的是「念得出来」的转换以后的字，字幕照头脑写的原文。
#[test]
fn the_synthesizer_gets_the_cleaned_text_and_the_caption_keeps_the_original() {
    let clean = |text: &str| Some(text.chars().filter(|c| !"*🐸".contains(*c)).collect());
    let mut stage = Stage::with(named_config(), Box::new(clean));
    stage.replies(&["谢谢百***和ア***的小礼物🐸"]);
    stage.say(0, "小满，说点什么");
    stage.advance(10_000);
    assert_eq!(stage.synthesized(), ["谢谢百和ア的小礼物"]);
    assert_eq!(stage.shown(), ["谢谢百***和ア***的小礼物🐸"]);
}
