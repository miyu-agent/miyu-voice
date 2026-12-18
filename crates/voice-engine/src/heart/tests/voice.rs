//! 施工 LV-12 第二节甲：声音已经有了的一句（朗读工具交出的语音）。排在这一轮已经交来的文字句子后面、不交给合成；之后和合成好
//! 的句子走同一条路（场控决定什么时候播、压低、打断、听到了哪里、开始播和播完）；有过这样一句的轮不是「它选择不说」；那一轮
//! 已经结束、被打断了的不播，文字告诉头脑没说出来。

use voice_floor::{Reason, What};

use super::stage::{Call, Stage, named_config};
use crate::{Clip, Control, Entry, Heard, Msg, RoundState, Stale, Thought};

fn clip(duration: u64) -> Clip {
    Clip {
        audio: vec![1, 2, 3],
        duration,
    }
}

fn voice(stage: &mut Stage, at: u64, round: u64, text: &str, duration: u64) {
    let text = text.to_string();
    stage.at(
        at,
        Msg::Voice {
            round,
            text,
            clip: clip(duration),
        },
    );
}

fn synthesized(stage: &Stage) -> Vec<String> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Synthesize { text, .. } => Some(text),
            _ => None,
        })
        .collect()
}

fn said(stage: &Stage) -> Vec<String> {
    stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|entry| match entry {
            Entry::Saying { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

fn unsaid(stage: &Stage) -> Vec<String> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Unsaid { texts, .. } => Some(texts),
            _ => None,
        })
        .flatten()
        .collect()
}

/// 第 3 条：排在已经交来的文字后面（攒着的半句先交出去），不合成；照先后播，字幕是它的文字。
#[test]
fn a_voice_goes_after_the_text_already_given_and_is_not_synthesized() {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.think(1_200, Thought::Started { round });
    stage.think(
        1_300,
        Thought::Text {
            round,
            text: "先说一句。还有".to_string(),
        },
    );
    voice(&mut stage, 1_400, round, "念的这一句", 1_500);
    stage.think(1_500, Thought::Ended { round });
    stage.synth_all(1_600, 1_000);
    stage.advance(20_000);
    assert_eq!(synthesized(&stage), ["先说一句。", "还有"]);
    assert_eq!(said(&stage), ["先说一句。", "还有", "念的这一句"]);
    let plays: Vec<u64> = stage.plays().into_iter().map(|(_, id)| id).collect();
    assert_eq!(plays, [1, 2, 3]);
}

/// 第 2 条：只有一句语音、文字是空的也照样播；第 4 条：这一轮不是「它选择不说」。
#[test]
fn a_round_with_only_a_voice_is_not_silent() {
    let mut stage = Stage::new(named_config());
    stage.say(0, "这个怎么弄");
    stage.advance(3_100);
    let round = stage.round();
    stage.think(3_200, Thought::Started { round });
    stage.think(3_300, Thought::ToolStarted { round });
    stage.think(3_400, Thought::ToolReturned { round });
    voice(&mut stage, 3_400, round, "", 1_000);
    stage.think(3_500, Thought::Ended { round });
    stage.advance(20_000);
    assert_eq!(stage.plays().len(), 1);
    assert_eq!(
        stage.logged(|entry| matches!(
            entry,
            Entry::Round {
                state: RoundState::Ended,
                ..
            }
        )),
        1
    );
    assert_eq!(
        stage.logged(|entry| matches!(
            entry,
            Entry::Round {
                state: RoundState::Silent,
                ..
            }
        )),
        0
    );
    assert_eq!(
        stage.logged(|entry| matches!(entry, Entry::Floor(note) if matches!(note.what, What::Double(Reason::Unsure, _)))),
        0
    );
}

/// 场控的路照旧：播着的时候有人开口就停（施工 LV-62，原来是先压低），攒够人声就留着这一轮（施工 LV-47：不打断）；人说完以后
/// 用朗读工具交来的那份声音从头再播（声音已经有了的一句，不经合成）。「让它停」时听到了哪里照它的文字算。
#[test]
fn a_voice_is_held_and_replayed_like_any_sentence() {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.think(1_200, Thought::Started { round });
    voice(&mut stage, 1_300, round, "一二三四五六七八九十", 4_000);
    stage.think(1_400, Thought::Ended { round });
    stage.advance(2_000);
    let first = stage.plays()[0].0;
    stage.at(first + 1_000, Msg::Onset { at: first + 1_000 });
    assert_eq!(stage.calls().last(), Some(&Call::Stop));
    assert!(!stage.calls().contains(&Call::Volume(0.25)));
    stage.advance(first + 2_000);
    assert!(
        !stage
            .calls()
            .iter()
            .any(|call| matches!(call, Call::Interrupt { .. }))
    );
    stage.at(first + 2_500, Msg::Quiet { at: first + 2_500 });
    stage.advance(first + 6_000);
    let ids: Vec<u64> = stage.plays().iter().map(|(_, id)| *id).collect();
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], ids[1], "同一句从头再播");
    *stage.position.lock().unwrap() = Some(2_000);
    stage.at(first + 6_100, Msg::Control(crate::Control::Hush));
    let heard = stage.calls().into_iter().find_map(|call| match call {
        Call::Interrupt { heard, .. } => Some(heard),
        _ => None,
    });
    assert_eq!(
        heard,
        Some(Heard {
            done: Vec::new(),
            cut: Some("一二三四五".to_string()),
        })
    );
}

/// 第 5 条：那一轮已经结束、被打断了，或者是别的轮的：不播，记一笔；文字不空的告诉头脑没说出来，空的不说。
#[test]
fn a_late_voice_is_not_played_and_its_text_is_unsaid() {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.think(1_200, Thought::Started { round });
    stage.think(1_300, Thought::Ended { round });
    voice(&mut stage, 1_400, round, "晚到的一句", 1_000);
    voice(&mut stage, 1_500, round + 7, "别的轮", 1_000);
    voice(&mut stage, 1_600, round, "", 1_000);
    stage.say(5_000, "小满，再说点");
    let second = stage.round();
    stage.think(6_200, Thought::Started { round: second });
    stage.at(6_300, Msg::Control(Control::Hush));
    voice(&mut stage, 6_400, second, "打断以后才到", 1_000);
    stage.advance(20_000);
    assert!(stage.plays().is_empty());
    assert_eq!(unsaid(&stage), ["晚到的一句", "别的轮", "打断以后才到"]);
    assert_eq!(
        stage.logged(|entry| *entry == Entry::Stale { what: Stale::Voice }),
        4
    );
}

/// 丙：交给合成的是「念得出来」的转换以后的字，字幕（开始播了的那一笔）照头脑写的原文。
#[test]
fn the_synthesizer_gets_the_cleaned_text_and_the_caption_keeps_the_original() {
    let speakable: crate::Speakable =
        Box::new(|text: &str| Some(text.chars().filter(|c| *c != '*' && *c != '🐸').collect()));
    let mut stage = Stage::with(named_config(), speakable);
    stage.say(0, "小满，说点什么");
    let round = stage.round();
    stage.think(1_200, Thought::Started { round });
    stage.think(
        1_300,
        Thought::Text {
            round,
            text: "谢谢百***和ア***的小礼物🐸".to_string(),
        },
    );
    stage.think(1_400, Thought::Ended { round });
    stage.synth_all(1_500, 1_000);
    stage.advance(10_000);
    assert_eq!(synthesized(&stage), ["谢谢百和ア的小礼物"]);
    assert_eq!(said(&stage), ["谢谢百***和ア***的小礼物🐸"]);
}
