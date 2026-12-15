//! 第四节第 2 条最后一项：灌一万个片段、一万段字，心脏里留着的不超过上限。

use voice_hear::{Confidence, Who};

use super::stage::{Stage, named_config};
use crate::{
    EngineConfig, Entry, GIVEN_MAX, HeartHeld, LINES_MAX, Lost, Msg, SPEECH_MAX, SPLIT_MAX, Thought,
};

/// 每一刻留着的东西都和上一刻比，留下最多的。
fn most(a: HeartHeld, b: HeartHeld) -> HeartHeld {
    HeartHeld {
        pieces: a.pieces.max(b.pieces),
        speech: a.speech.max(b.speech),
        split: a.split.max(b.split),
        given: a.given.max(b.given),
        clips: a.clips.max(b.clips),
        lines: a.lines.max(b.lines),
        stopped: a.stopped.max(b.stopped),
        floor: voice_floor::Held {
            queued: a.floor.queued.max(b.floor.queued),
            ..b.floor
        },
        whom: (a.whom.0.max(b.whom.0), a.whom.1.max(b.whom.1)),
    }
}

#[test]
fn ten_thousand_pieces_nobody_recognizes_keep_at_most_eight_waiting() {
    let mut stage = Stage::new(EngineConfig::default());
    let mut peak = HeartHeld::default();
    for n in 0..10_000_u64 {
        let who = Some(Who::Auto(1));
        stage.piece(n * 10, (n * 10, n * 10 + 5), who, Confidence::Sure);
        peak = most(peak, stage.heart.held());
    }
    assert!(peak.pieces <= 8, "{peak:?}");
    let lost: usize = stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .map(|entry| match entry {
            Entry::Lost {
                what: Lost::Piece,
                count,
            } => *count,
            _ => 0,
        })
        .sum();
    assert_eq!(lost, 10_000 - 8);
    // 留下的是最新的 8 段：它们认完了照常记台本；丢掉的那些晚到的结果是过期的。
    let waiting = stage.recognizing.split_off(10_000 - 8);
    stage.heard(200_000, 1, "早就丢了的", true);
    for (index, piece) in waiting.into_iter().enumerate() {
        let at = 200_001 + u64::try_from(index).unwrap();
        stage.heard(at, piece, "留下的", true);
    }
    let records = stage
        .calls()
        .iter()
        .filter(|call| matches!(call, super::stage::Call::Record(_)))
        .count();
    assert_eq!(records, 8);
}

#[test]
fn ten_thousand_recognized_pieces_keep_the_line_book_bounded() {
    let mut stage = Stage::new(EngineConfig::default());
    let mut peak = HeartHeld::default();
    for n in 0..10_000_u64 {
        let who = Some(Who::Auto(u32::try_from(n % 5).unwrap() + 1));
        let piece = stage.piece(n * 10, (n * 10, n * 10 + 5), who, Confidence::Sure);
        stage.heard(n * 10 + 1, piece, "说了一句", true);
        peak = most(peak, stage.heart.held());
    }
    assert!(peak.lines <= LINES_MAX, "{peak:?}");
    assert!(peak.pieces <= 1, "{peak:?}");
    assert!(
        peak.whom.1 <= voice_floor::Config::default().turns_max,
        "{peak:?}"
    );
}

#[test]
fn ten_thousand_texts_keep_the_speech_line_and_the_split_bounded() {
    // 没有人合成：流水线不超过上限，挤掉的告诉头脑没说出来。
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说吧");
    let round = stage.round();
    let mut peak = HeartHeld::default();
    for n in 0..10_000_u64 {
        let text = format!("第{n}句。");
        stage.think(2_000 + n, Thought::Text { round, text });
        peak = most(peak, stage.heart.held());
    }
    assert!(peak.speech <= SPEECH_MAX, "{peak:?}");
    assert!(
        stage.logged(|e| matches!(
            e,
            Entry::Lost {
                what: Lost::Sentence,
                ..
            }
        )) > 0
    );

    // 一万个字没有句号：切句攒着的不超过上限。
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，说吧");
    let round = stage.round();
    let mut peak = HeartHeld::default();
    for n in 0..10_000_u64 {
        let text = "啊".to_string();
        stage.think(2_000 + n, Thought::Text { round, text });
        peak = most(peak, stage.heart.held());
    }
    assert!(peak.split <= SPLIT_MAX, "{peak:?}");
}

#[test]
fn ten_thousand_synthesized_sentences_nobody_plays_stay_bounded() {
    // 嘴不报开始、不报播完：场控按时长再等一会儿当作播完；句子一直来、一直合成好。
    let mut stage = Stage::new(named_config()).manual_mouth();
    stage.say(0, "小满，说吧");
    let round = stage.round();
    let mut peak = HeartHeld::default();
    for n in 0..10_000_u64 {
        let text = format!("第{n}句。");
        let at = 2_000 + n;
        stage.think(at, Thought::Text { round, text });
        stage.synth_all(at, 1_000);
        peak = most(peak, stage.heart.held());
    }
    assert!(peak.speech <= SPEECH_MAX, "{peak:?}");
    assert!(peak.given <= GIVEN_MAX, "{peak:?}");
    assert!(peak.clips <= voice_floor::QUEUE_MAX + 1, "{peak:?}");
    assert!(peak.floor.queued <= voice_floor::QUEUE_MAX, "{peak:?}");
    // 播完了的句子可以作为消息交进来，不会让心脏再留更多。
    stage.at(20_000, Msg::Tick);
    assert!(stage.heart.held().given <= GIVEN_MAX);
}
