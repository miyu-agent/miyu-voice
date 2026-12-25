//! 灌一万个片段、一万段字，心脏里留着的不超过上限。

use voice_hear::{Confidence, Who};

use super::stage::{Call, Stage};
use crate::{Entry, GIVEN_MAX, HeartHeld, Lost, Msg, Piece, SPEECH_MAX, SPLIT_MAX};

/// 每一刻留着的东西都和上一刻比，留下最多的。
fn most(a: HeartHeld, b: HeartHeld) -> HeartHeld {
    HeartHeld {
        pieces: a.pieces.max(b.pieces),
        speech: a.speech.max(b.speech),
        split: a.split.max(b.split),
        given: a.given.max(b.given),
        clips: a.clips.max(b.clips),
        chats: a.chats.max(b.chats),
    }
}

fn lost(stage: &Stage, wanted: Lost) -> usize {
    let counts = stage.entries().into_iter().map(|entry| match entry {
        Entry::Lost { what, count } if what == wanted => count,
        _ => 0,
    });
    counts.sum()
}

#[test]
fn ten_thousand_pieces_nobody_recognizes_keep_at_most_eight_waiting() {
    let mut stage = Stage::new();
    stage.auto_ear = false;
    let mut peak = HeartHeld::default();
    for n in 1..=10_000_u64 {
        let piece = Piece {
            start: n * 10,
            end: n * 10 + 5,
            audio: vec![0.1; 16],
            speaker: Some(Who::Auto(1)),
            confidence: Confidence::Sure,
        };
        stage.at(n * 10, Msg::Piece(piece));
        peak = most(peak, stage.heart.held());
    }
    assert_eq!(peak.pieces, 8);
    assert_eq!(lost(&stage, Lost::Piece), 10_000 - 8);
    // 留下的是最新的 8 段；丢掉的晚到的结果是过期的。
    for piece in [1, 9_993, 9_994, 9_995, 9_996, 9_997, 9_998, 9_999, 10_000] {
        let result = Ok(crate::Transcript {
            text: "一句".to_string(),
            clear: true,
        });
        stage.at(200_000, Msg::Transcribed { piece, result });
    }
    let records = stage.pick(|call| matches!(call, Call::Record(_)).then_some(()));
    assert_eq!(records.len(), 8);
}

#[test]
fn ten_thousand_texts_keep_the_speech_line_and_the_split_bounded() {
    for (text, sentence) in [("说一句。", true), ("啊", false)] {
        let mut stage = Stage::new();
        stage.auto_synth = false;
        stage.say(0, "小满，说吧");
        let round = stage.round();
        let mut peak = HeartHeld::default();
        for n in 0..10_000 {
            stage.text(2_000 + n, round, text);
            peak = most(peak, stage.heart.held());
        }
        assert!(peak.speech <= SPEECH_MAX, "{peak:?}");
        assert!(peak.split <= SPLIT_MAX, "{peak:?}");
        assert_eq!(lost(&stage, Lost::Sentence) > 0, sentence);
        // 告诉头脑没念的也不会越来越多。
        stage.press(20_000, crate::Control::Stop);
        assert!(stage.unsaid().len() <= GIVEN_MAX + SPEECH_MAX);
    }
}

/// 句子一直来、一直合成好，嘴一直在播第一句。
#[test]
fn ten_thousand_synthesized_sentences_nobody_plays_stay_bounded() {
    let mut stage = Stage::new();
    stage.auto_synth = false;
    stage.auto_mouth = false;
    stage.say(0, "小满，说吧");
    let round = stage.round();
    let mut peak = HeartHeld::default();
    for n in 0..3_000 {
        stage.text(2_000 + n, round, "说一句。");
        while !stage.synthesizing.is_empty() {
            stage.synth(2_000 + n, Ok(60_000));
        }
        peak = most(peak, stage.heart.held());
    }
    assert!(peak.given <= GIVEN_MAX, "{peak:?}");
    assert!(peak.clips <= GIVEN_MAX, "{peak:?}");
    assert!(lost(&stage, Lost::Sentence) > 0);
}

/// 一直有人在说话，弹幕一直来：留着比的和规则留着的一样多，有了结局就不留。
#[test]
fn ten_thousand_chats_nobody_answers_stay_bounded() {
    let mut stage = Stage::new();
    stage.schedule(300, Msg::Onset { at: 0 });
    let mut peak = HeartHeld::default();
    for n in 0..10_000 {
        stage.chat_saying(1_000 + n, "那个动画能关掉吗");
        peak = most(peak, stage.heart.held());
    }
    assert_eq!(peak.chats, voice_turn::ITEMS_MAX);
}
