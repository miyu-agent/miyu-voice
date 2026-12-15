//! 施工单 LV-6 第二节丙第 1 条：耳朵把四种事件的采样位置换成毫秒，和片段同一个起点。

use super::super::heard;
use crate::Msg;

#[test]
fn the_ear_turns_sample_positions_into_milliseconds_from_the_same_origin() {
    use voice_hear::Event;
    // 采样位置 0 对应引擎的钟 500 毫秒；16 kHz 下 16000 个采样是 1 秒。
    let origin = 500;
    assert_eq!(
        heard(Event::Onset { at: 16_000 }, origin),
        Msg::Onset { at: 1_500 }
    );
    assert_eq!(
        heard(Event::Pause { at: 24_000 }, origin),
        Msg::Pause { at: 2_000 }
    );
    assert_eq!(
        heard(Event::Resume { at: 28_800 }, origin),
        Msg::Resume { at: 2_300 }
    );
    assert_eq!(
        heard(Event::Quiet { at: 40_000 }, origin),
        Msg::Quiet { at: 3_000 }
    );
    // 片段用同一个起点。
    let piece = voice_hear::Piece {
        start: 16_000,
        end: 40_000,
        audio: Vec::new(),
        speaker: None,
        confidence: voice_hear::Confidence::Unsure,
        similarity: None,
        runner_up: None,
        new_speaker: false,
        tail: false,
    };
    let Msg::Piece(piece) = heard(Event::Piece(piece), origin) else {
        panic!("not a piece");
    };
    assert_eq!((piece.start, piece.end), (1_500, 3_000));
}
