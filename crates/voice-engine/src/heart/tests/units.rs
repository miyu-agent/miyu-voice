//! 施工 LV-37：宿主的三个口子（报好、撤掉、建后续）交到场控、场控照做；「文字一到马上报好」的开关；宿主判第一句用的
//! `speaks`。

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

/// 开关关着（宿主自己报好）。
fn waiting() -> EngineConfig {
    EngineConfig {
        ready_on_write: false,
        ..named_config()
    }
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
fn with_the_switch_off_a_written_line_waits_until_it_is_reported_ready() {
    let mut stage = Stage::new(waiting());
    stage.at(1_000, written("T1", Kind::Plain));
    stage.advance(20_000);
    assert!(starts(&stage).is_empty(), "开关关着：文字一到不自动报好");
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
fn with_the_switch_on_a_written_line_is_ready_at_once() {
    let mut stage = Stage::new(named_config());
    stage.at(1_000, written("T1", Kind::Plain));
    assert_eq!(
        starts(&stage),
        [(1_000, Reason::Plain, vec!["T1".to_string()])]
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
