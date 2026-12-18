//! 施工 LV-59 甲：整段是数字静音的片段（麦克风被静音、门关着时交的零）不交给认字，当成没有字：不记台本、不推 `heard`
//! （没有 `Judged` 的记录）、不开轮；紧跟着有声音的片段照常认。认字的岔子（`Hitch`）只在识别器被调的时候才有，识别器只在
//! 心脏交回 `Job::Recognize` 时被调，所以这里看有没有 `Call::Recognize`。

use voice_hear::{Confidence, Who};

use super::stage::{Call, Stage, named_config};
use crate::{Entry, Msg, Piece};

fn ajing() -> Who {
    Who::Named("阿青".to_string())
}

/// 交一个声音是 `audio` 的片段（不经 `Stage::piece`：那个照认字的活取编号，静音的片段没有这件活）。
fn piece(stage: &mut Stage, at: u64, span: (u64, u64), audio: Vec<f32>) {
    let piece = Piece {
        start: span.0,
        end: span.1,
        audio,
        speaker: Some(ajing()),
        confidence: Confidence::Sure,
    };
    stage.at(at, Msg::Piece(piece));
}

fn recognized(stage: &Stage) -> Vec<u64> {
    stage
        .calls()
        .into_iter()
        .filter_map(|call| match call {
            Call::Recognize(piece) => Some(piece),
            _ => None,
        })
        .collect()
}

/// 门槛：16 位里的 2。
const PEAK: f32 = voice_common::audio::SILENT_PEAK;

#[test]
fn an_all_zero_piece_is_not_recognized_and_the_next_one_is() {
    let mut stage = Stage::new(named_config());
    // 整段是零；样本都不超过门槛（正负交替，刚好等于门槛的也算）。
    piece(&mut stage, 1_000, (0, 1_000), vec![0.0; 16_000]);
    let faint = (0..16_000)
        .map(|n| if n % 2 == 0 { PEAK } else { -PEAK / 2.0 })
        .collect();
    piece(&mut stage, 2_000, (1_000, 2_000), faint);
    stage.advance(5_000);
    assert!(recognized(&stage).is_empty(), "{:?}", stage.calls());
    assert!(
        stage.calls().is_empty(),
        "nothing recorded, no round: {:?}",
        stage.calls()
    );
    assert_eq!(stage.logged(|e| matches!(e, Entry::Judged { .. })), 0);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Unheard { .. })), 0);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Unclear { .. })), 2);

    // 紧跟着一段有声音的：照常认、记台本、开轮。
    stage.at(5_000, Msg::Onset { at: 5_000 });
    stage.at(6_000, Msg::Quiet { at: 6_000 });
    let voiced = stage.piece(6_010, (5_000, 6_000), Some(ajing()), Confidence::Sure);
    assert_eq!(voiced, 3, "the silent pieces still took their numbers");
    stage.heard(6_200, voiced, "小满，你好", true);
    assert_eq!(recognized(&stage), [3]);
    let calls = stage.calls();
    assert!(
        calls
            .iter()
            .any(|call| matches!(call, Call::Record(line) if line.text == "小满，你好")),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|call| matches!(call, Call::Start { .. })),
        "{calls:?}"
    );
    assert_eq!(stage.logged(|e| matches!(e, Entry::Judged { .. })), 1);
}

/// 静音的片段排在一段还没认完的后面：照片段的先后交出去，前面那段认完以前它也不越过去。
#[test]
fn a_silent_piece_behind_one_being_recognized_keeps_the_order() {
    let mut stage = Stage::new(named_config());
    let first = stage.piece(1_000, (0, 1_000), Some(ajing()), Confidence::Sure);
    piece(&mut stage, 2_000, (1_000, 2_000), vec![0.0; 8_000]);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Unclear { .. })), 0);
    stage.heard(2_100, first, "小满，在吗", true);
    assert_eq!(recognized(&stage), [first]);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Judged { .. })), 1);
    assert_eq!(stage.logged(|e| matches!(e, Entry::Unclear { .. })), 1);
}

/// 门槛以上的一点声音（16 位里的 3）照常交给认字：只跳过真的数字静音。
#[test]
fn a_faint_but_not_silent_piece_is_still_recognized() {
    let mut stage = Stage::new(named_config());
    piece(&mut stage, 1_000, (0, 1_000), vec![3.0 / 32768.0; 16_000]);
    assert_eq!(recognized(&stage), [1]);
}
