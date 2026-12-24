//! 施工 LV-83：一轮还没出声人又说了一句。头脑说重来的，以前写的一句没有出声，合成一条告诉头脑没说出来，新的一轮回两句；说并
//! 进去了的，以前写的扣着，等它说还要不要。

use voice_floor::Took;

use super::stage::{Call, Stage, named_config};
use crate::{Entry, RoundState, Thought};

fn text(round: u64, text: &str) -> Thought {
    Thought::Text {
        round,
        text: text.to_string(),
    }
}

/// 阿青叫了小满，回答写了一句（合成好了）、一句（还在合成）、半句；他接着又说了一句。
fn again() -> (Stage, u64) {
    let mut stage = Stage::new(named_config());
    stage.say(0, "小满，你怎么看不见屏幕");
    let round = stage.round();
    stage.say(1_300, "小满，我不是给你开了吗");
    // 说话的时候写出来的。
    stage.think(2_320, Thought::Started { round });
    let merges = stage
        .calls()
        .into_iter()
        .filter(|call| matches!(call, Call::Merge { round: of, quiet: true, .. } if *of == round));
    assert_eq!(merges.count(), 1);
    stage.think(2_410, text(round, "画面进不来。我这边看不到。是不是"));
    stage.synth(2_500, Ok(1_000));
    (stage, round)
}

/// 告诉头脑没说出来的几条。
fn unsaid(stage: &Stage) -> Vec<Vec<String>> {
    let calls = stage.calls().into_iter();
    calls
        .filter_map(|call| match call {
            Call::Unsaid { texts, .. } => Some(texts),
            _ => None,
        })
        .collect()
}

fn said(stage: &Stage) -> Vec<String> {
    let entries = stage.entries.lock().unwrap();
    entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::Saying { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// 重来：还在写的、写完了的都一样。头脑先知道旧的收住了（不算人打断的）、哪些没说出来，再开新的一轮，回的是两行。
#[test]
fn starting_over_tells_the_brain_what_was_not_said_before_the_new_round() {
    for ended in [false, true] {
        let (mut stage, old) = again();
        if ended {
            stage.think(2_600, Thought::Ended { round: old });
        }
        let before = stage.calls().len();
        let how = Took::Restart;
        stage.think(2_700, Thought::Took { round: old, how });
        let new = stage.round();
        assert_ne!(new, old);
        let told = stage.calls().split_off(before);
        assert_eq!(told[0], Call::Cancel(old));
        assert!(
            matches!(&told[1], Call::Unsaid { round, texts } if *round == old && texts.len() >= 2),
            "{told:?}"
        );
        assert!(
            matches!(&told[2], Call::Start { round, lines, .. } if *round == new && lines.len() == 2),
            "{told:?}"
        );
        // 旧的一轮晚到的字、合成都不要了。
        stage.think(2_710, text(old, "你开了吗。"));
        stage.think(4_000, text(new, "看到了，现在能截图。"));
        stage.think(4_010, Thought::Ended { round: new });
        stage.synth_all(4_100, 1_000);
        stage.advance(20_000);
        assert_eq!(said(&stage), ["看到了，现在能截图。"]);
        assert!(
            !stage
                .calls()
                .iter()
                .any(|call| matches!(call, Call::Interrupt { .. }))
        );
    }
}

/// 并进去了（在调工具）：听过第二句又写了新的，以前写的合成一条告诉头脑没说出来，念新的。
#[test]
fn what_was_written_before_the_tool_is_dropped_when_something_newer_comes() {
    let (mut stage, round) = again();
    let how = Took::In;
    stage.think(2_600, Thought::Took { round, how });
    stage.advance(5_000);
    assert!(stage.plays().is_empty());
    stage.think(5_000, Thought::Revised { round, keep: false });
    stage.think(5_000, text(round, "看到了，现在能截图。"));
    stage.think(5_010, Thought::Ended { round });
    stage.synth_all(5_100, 1_000);
    stage.advance(20_000);
    assert_eq!(
        unsaid(&stage),
        [["画面进不来。", "我这边看不到。", "是不是"]]
    );
    assert_eq!(said(&stage), ["看到了，现在能截图。"]);
    let ended = Entry::Round {
        round,
        state: RoundState::Ended,
    };
    assert_eq!(stage.logged(|entry| *entry == ended), 1);
}

/// 并进去以后说这一轮结束了（让出场去调工具），过了很久说不会再写了：照旧念以前写的，一句不少。
#[test]
fn what_was_written_before_the_tool_is_said_when_nothing_newer_comes() {
    let (mut stage, round) = again();
    let how = Took::In;
    stage.think(2_600, Thought::Took { round, how });
    stage.think(2_610, Thought::Ended { round });
    stage.synth_all(2_700, 1_000);
    stage.advance(40_000);
    assert!(stage.plays().is_empty());
    stage.think(40_000, Thought::Revised { round, keep: true });
    stage.advance(60_000);
    assert_eq!(said(&stage), ["画面进不来。", "我这边看不到。", "是不是"]);
    assert!(unsaid(&stage).is_empty());
}
