//! 施工 LV-9：字幕用的几条记录，照先后。

use super::stage::{Stage, named_config, plain};
use crate::{Control, Entry};

fn captions(stage: &Stage) -> Vec<String> {
    let short = |entry| match entry {
        Entry::Judged { speaker, text, .. } => Some(format!("{speaker}: {text}")),
        Entry::Round { round, state } => Some(format!("round {round} {state:?}")),
        Entry::Saying { text, duration, .. } => Some(format!("saying {text} {duration}")),
        Entry::Said { id, finished, .. } => Some(format!("said {id} {finished}")),
        Entry::Held { id, .. } => Some(format!("held {id}")),
        _ => None,
    };
    stage.entries().into_iter().filter_map(short).collect()
}

#[test]
fn a_spoken_round_leaves_captions_in_order() {
    let mut stage = Stage::with(named_config(), plain());
    stage.replies(&["第一句。第二句。"]);
    stage.say(0, "小满，说点什么");
    stage.voice(2_900, 400, &[("阿青", "")]);
    stage.advance(20_000);
    let expected = [
        "阿青: 小满，说点什么",
        "round 1 Started",
        "saying 第一句。 1000",
        "held 1",
        "saying 第一句。 1000",
        "said 1 true",
        "saying 第二句。 1000",
        "said 2 true",
        "round 1 Ended",
    ];
    assert_eq!(captions(&stage), expected);
}

#[test]
fn silent_and_interrupted_rounds_are_told_apart() {
    let mut stage = Stage::new();
    stage.clip_ms = 5_000;
    stage.replies(&["", "很久以前。"]);
    stage.chat(0);
    stage.chat(10_000);
    stage.press(12_000, Control::Stop);
    let expected = [
        "round 1 Started",
        "round 1 Silent",
        "round 2 Started",
        "saying 很久以前。 5000",
        "said 1 false",
        "round 2 Interrupted",
    ];
    assert_eq!(captions(&stage), expected);
}

/// 交给嘴了、嘴还没报开始就停下的：没有「开始播」，也没有「播完」。
#[test]
fn a_sentence_stopped_before_it_started_leaves_no_said() {
    let mut stage = Stage::new();
    stage.auto_mouth = false;
    stage.replies(&["第一句。"]);
    stage.chat(0);
    stage.press(2_000, Control::Stop);
    assert_eq!(stage.plays().len(), 1);
    assert_eq!(captions(&stage), ["round 1 Started", "round 1 Interrupted"]);
}
