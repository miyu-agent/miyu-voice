//! 施工 LV-37：宿主的三个口子（报好、撤掉、建后续）交到场控、场控照做；宿主判第一句用的 `speaks`。施工 LV-43 起引擎不再
//! 替宿主报好（原来的开关 `ready_on_write` 拿掉了）：文字一到只建单位。

use voice_floor::{Kind, Reason, Written};

use super::stage::{Call, Stage, named_config};
use crate::{EngineConfig, Msg, speaks};

fn written(id: &str, kind: Kind) -> Msg {
    Msg::Written(Written {
        id: id.to_string(),
        from: "样本观众".to_string(),
        text: "今天玩什么".to_string(),
        kind,
    })
}

fn waiting() -> EngineConfig {
    named_config()
}

fn starts(stage: &Stage) -> Vec<(u64, Reason, Vec<String>)> {
    stage
        .timed()
        .into_iter()
        .filter_map(|(at, call)| match call {
            Call::Start { reason, lines, .. } => Some((at, reason, lines)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_written_line_waits_until_it_is_reported_ready() {
    let mut stage = Stage::new(waiting());
    stage.at(1_000, written("T1", Kind::Plain));
    stage.advance(20_000);
    assert!(starts(&stage).is_empty(), "文字一到不自动报好");
    stage.at(
        20_000,
        Msg::Ready {
            id: "T1".to_string(),
        },
    );
    assert_eq!(
        starts(&stage),
        [(20_000, Reason::Plain, vec!["T1".to_string()])]
    );
}

#[test]
fn a_withdrawn_head_lets_the_next_one_start() {
    let mut stage = Stage::new(waiting());
    stage.at(1_000, written("T1", Kind::Named));
    stage.at(1_100, written("T2", Kind::Named));
    stage.at(
        1_200,
        Msg::Ready {
            id: "T2".to_string(),
        },
    );
    stage.advance(5_000);
    assert!(starts(&stage).is_empty(), "队头没好：后面的等着");
    stage.at(
        5_000,
        Msg::Withdraw {
            id: "T1".to_string(),
        },
    );
    assert_eq!(
        starts(&stage),
        [(5_000, Reason::Named, vec!["T2".to_string()])]
    );
}

#[test]
fn a_follow_up_is_queued_and_starts_once_ready() {
    let mut stage = Stage::new(waiting());
    stage.at(
        1_000,
        Msg::Follow {
            id: "T1+1".to_string(),
            kind: Kind::Named,
        },
    );
    stage.advance(3_000);
    assert!(starts(&stage).is_empty());
    stage.at(
        3_000,
        Msg::Ready {
            id: "T1+1".to_string(),
        },
    );
    assert_eq!(
        starts(&stage),
        [(3_000, Reason::Named, vec!["T1+1".to_string()])]
    );
}

#[test]
fn speaks_is_false_for_a_sentence_that_is_only_an_aside() {
    assert!(!speaks("（不插话。）"));
    assert!(!speaks("（笑）……"));
    assert!(!speaks("？！"));
    assert!(speaks("（笑）好的。"));
    assert!(speaks("好的。"));
    assert!(speaks("(也就是那个)可以"));
}

/// 施工 LV-43：两个单位连着播，字幕的记录里后一个单位的 `Saying` 不排在前一个单位的 `Said` 前面（一次只播一轮）。
#[test]
fn the_next_unit_starts_saying_only_after_the_previous_one_said_its_last() {
    use crate::Entry;
    let mut stage = Stage::new(waiting());
    stage.at(1_000, written("T1", Kind::Named));
    stage.at(1_000, written("T2", Kind::Named));
    stage.at(
        1_000,
        Msg::Ready {
            id: "T1".to_string(),
        },
    );
    stage.at(
        1_000,
        Msg::Ready {
            id: "T2".to_string(),
        },
    );
    let first = stage.round();
    for (round, text) in [
        (first, "第一个单位的一句。"),
        (first + 1, "第二个单位的一句。"),
    ] {
        let at = stage.now.max(1_100);
        stage.think(at, crate::Thought::Started { round });
        stage.think(
            at,
            crate::Thought::Text {
                round,
                text: text.to_string(),
            },
        );
        stage.think(at + 10, crate::Thought::Ended { round });
        stage.synth_all(at + 20, 1_000);
        stage.advance(at + 10_000);
    }
    let captions: Vec<(u64, &str)> = stage
        .entries
        .lock()
        .unwrap()
        .iter()
        .filter_map(|entry| match entry {
            Entry::Saying { round, .. } => Some((*round, "saying")),
            Entry::Said { round, .. } => Some((*round, "said")),
            _ => None,
        })
        .collect();
    assert_eq!(
        captions,
        [
            (first, "saying"),
            (first, "said"),
            (first + 1, "saying"),
            (first + 1, "said")
        ]
    );
}
