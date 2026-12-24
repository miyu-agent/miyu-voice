//! 施工 LV-59 甲：整段是数字静音的片段（麦克风被静音、门关着时交的零）不交给认字，当成没有字：不记台本、不开轮；紧跟着有声音的
//! 片段照常认，先后不乱。

use voice_hear::{Confidence, Who};

use super::stage::{Call, Stage};
use crate::{Entry, Msg, Piece, Transcript};

fn piece(stage: &mut Stage, at: u64, audio: Vec<f32>) {
    let piece = Piece {
        start: at - 1_000,
        end: at,
        audio,
        speaker: Some(Who::Named("阿青".to_string())),
        confidence: Confidence::Sure,
    };
    stage.at(at, Msg::Piece(piece));
}

fn recognized(stage: &Stage) -> Vec<u64> {
    stage.pick(|call| match call {
        Call::Recognize(piece) => Some(piece),
        _ => None,
    })
}

/// 门槛：16 位里的 2。
const PEAK: f32 = voice_common::audio::SILENT_PEAK;

#[test]
fn an_all_zero_piece_is_not_recognized_and_the_next_one_is() {
    let mut stage = Stage::new();
    // 整段是零；样本都不超过门槛（正负交替，刚好等于门槛的也算）。
    piece(&mut stage, 1_000, vec![0.0; 16_000]);
    let faint = [PEAK, -PEAK / 2.0].repeat(8_000);
    piece(&mut stage, 2_000, faint);
    stage.advance(5_000);
    assert!(stage.calls().is_empty(), "{:?}", stage.calls());
    assert_eq!(stage.logged(|e| matches!(e, Entry::Unclear { .. })), 2);
    stage.say(5_000, "小满，你好");
    assert_eq!(recognized(&stage), [3]);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Judged { .. })), 1);
    assert_eq!(stage.opened().len(), 1);
}

#[test]
fn a_silent_piece_behind_one_being_recognized_keeps_the_order() {
    let mut stage = Stage::new();
    stage.auto_ear = false;
    piece(&mut stage, 1_000, vec![0.5; 16]);
    piece(&mut stage, 2_000, vec![0.0; 8_000]);
    let unclear = |stage: &Stage| stage.logged(|e| matches!(e, Entry::Unclear { .. }));
    assert_eq!(unclear(&stage), 0);
    let result = Ok(Transcript {
        text: "小满，在吗".to_string(),
        clear: true,
    });
    stage.at(2_100, Msg::Transcribed { piece: 1, result });
    assert_eq!(recognized(&stage), [1]);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Judged { .. })), 1);
    assert_eq!(unclear(&stage), 1);
}

/// 门槛以上的一点声音（16 位里的 3）照常交给认字。
#[test]
fn a_faint_but_not_silent_piece_is_still_recognized() {
    let mut stage = Stage::new();
    piece(&mut stage, 1_000, vec![3.0 / 32768.0; 16_000]);
    assert_eq!(recognized(&stage), [1]);
}
