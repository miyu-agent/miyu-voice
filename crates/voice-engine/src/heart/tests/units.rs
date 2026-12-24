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
    // 施工 LV-70：场上空着，当场请头脑写；头脑报好以前不开。
    assert!(
        stage
            .calls()
            .contains(&Call::Invite(vec!["T1".to_string()]))
    );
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

/// 施工 LV-70：头一条在写的时候第二条不请（原来两条各写各的，第二条先好了也等头一条）；头一条撤掉，当场请第二条、写好就开。
#[test]
fn a_withdrawn_head_lets_the_next_one_start() {
    let mut stage = Stage::new(waiting());
    stage.at(1_000, written("T1", Kind::Named));
    stage.post(1_100, written("T2", Kind::Named));
    stage.advance(5_000);
    assert!(starts(&stage).is_empty(), "头一条没好：后面的等着");
    stage.at(
        5_000,
        Msg::Withdraw {
            id: "T1".to_string(),
        },
    );
    stage.advance(5_000);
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
    // 施工 LV-70：第二条等第一条说完才请（请了当场写好）。
    stage.post(1_000, written("T1", Kind::Named));
    stage.post(1_000, written("T2", Kind::Named));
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

/// 施工 LV-70：普通的开了轮、句子在合成，第一句还没播的时候来了攒够 800 毫秒的人声：先告诉头脑收回这个单位，再收住那一轮（不报
/// 「听到了哪里」），没说出来的字交回去；一句都没播、没有字幕。人说完以后再请，回答照新的一轮播。
#[test]
fn a_round_taken_back_before_its_first_sentence_is_cancelled_not_interrupted() {
    use crate::{Entry, RoundState, Thought};
    let mut stage = Stage::new(waiting());
    stage.post(1_000, written("T1", Kind::Plain));
    let round = stage.round();
    stage.think(1_100, Thought::Started { round });
    stage.at(1_150, Msg::Onset { at: 1_150 });
    stage.think(
        1_200,
        Thought::Text {
            round,
            text: "先写好的一句。还".to_string(),
        },
    );
    stage.synth_all(1_300, 1_000);
    stage.advance(2_000);
    let from = stage
        .calls()
        .iter()
        .position(|call| *call == Call::Recall("T1".to_string()))
        .unwrap();
    assert_eq!(
        stage.calls()[from..],
        [
            Call::Recall("T1".to_string()),
            Call::Cancel(round),
            Call::Unsaid {
                round,
                texts: vec!["先写好的一句。".to_string()]
            },
        ]
    );
    assert!(stage.plays().is_empty());
    assert_eq!(
        stage.logged(|entry| matches!(entry, Entry::Round { round: of, state: RoundState::Interrupted } if *of == round)),
        1
    );
    stage.at(3_000, Msg::Quiet { at: 3_000 });
    let piece = stage.piece(3_000, (1_150, 3_000), None, voice_hear::Confidence::Unsure);
    stage.heard(3_500, piece, "这个我来回答", true);
    stage.advance(4_500);
    assert_eq!(
        starts(&stage)[1..],
        [(4_500, Reason::Plain, vec!["T1".to_string()])]
    );
}

/// 施工 LV-70：等得太久的交给头脑（宿主推 `dropped`）。
#[test]
fn a_text_that_waited_too_long_is_told_to_the_brain() {
    let mut stage = Stage::new(waiting());
    stage.at(0, Msg::Onset { at: 0 });
    stage.at(1_000, written("T1", Kind::Plain));
    stage.advance(61_000);
    assert!(stage.calls().contains(&Call::Late(vec!["T1".to_string()])));
}

/// 施工 LV-70：主播说完，认字 2.5 秒才回来：那一句先交头脑记进台本，再请写那条普通的文字（两件事头脑照先后做，所以写的时候
/// 会话里已经有主播刚说的那一句）。认不清的一声没有判断，人声结束 3 秒以后才请。
#[test]
fn a_plain_text_is_asked_for_only_after_what_the_host_just_said_is_recorded() {
    let run = |clear: bool| {
        let mut stage = Stage::new(waiting());
        stage.at(0, Msg::Onset { at: 0 });
        stage.at(500, written("T1", Kind::Plain));
        stage.at(2_000, Msg::Quiet { at: 2_000 });
        let piece = stage.piece(2_000, (0, 2_000), None, voice_hear::Confidence::Unsure);
        stage.heard(4_500, piece, "这个我来回答", clear);
        stage.advance(10_000);
        let at = |test: &dyn Fn(&Call) -> bool| {
            stage
                .timed()
                .iter()
                .position(|(_, call)| test(call))
                .map(|index| (index, stage.timed()[index].0))
        };
        (
            at(&|call| matches!(call, Call::Record(_))),
            at(&|call| *call == Call::Invite(vec!["T1".to_string()])).unwrap(),
        )
    };
    let (recorded, invited) = run(true);
    let recorded = recorded.unwrap();
    assert_eq!((recorded.1, invited.1), (4_500, 4_500));
    assert!(recorded.0 < invited.0, "先记、再请");
    assert_eq!(run(false), (None, (run(false).1.0, 5_000)));
}
