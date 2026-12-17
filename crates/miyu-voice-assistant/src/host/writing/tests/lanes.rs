//! 支线（J7～J10、J15、J24、J25）：分叉、订阅、抄、开轮；继承来的旁听用主线序号，分叉点以后的抄进去用支线序号（探针第 2
//! 条）；失败重来；封存退订；并进。

use voice_engine::Thought;
use voice_floor::Reason;

use super::{MAIN, event, open_lane, post, respond, say, started, user, with, writing};
use crate::host::writing::{Ask, Class, Do, In, Limits, Line, Writing};

/// 主线被第 1 件（序号 10）占着，主线里记过 `heard` 这几条旁听；再交 `seq`，交回它分叉的那件活。
fn busy(heard: &[u64], seq: u64, limits: Limits) -> (Writing, u64) {
    let mut writing = with(limits);
    post(&mut writing, 0, 10, Class::Plain);
    for at in heard {
        event(
            &mut writing,
            0,
            MAIN,
            user(*at, &format!("旁听{at}"), &format!("live:u{at}")),
        );
    }
    let out = post(&mut writing, 1, seq, Class::Plain);
    assert_eq!(out, [Do::Fork { job: 2 }]);
    (writing, 2)
}

fn copied(out: &[Do]) -> Vec<u64> {
    out.iter()
        .find_map(|todo| match todo {
            Do::Copy { lines, .. } => Some(lines.iter().map(|line| line.seq).collect()),
            _ => None,
        })
        .unwrap_or_default()
}

#[test]
fn an_inherited_line_is_answered_by_its_main_number_after_copying_the_later_ones() {
    let (mut writing, job) = busy(&[12, 21, 22], 12, Limits::default());
    writing.handle(
        2,
        In::Forked {
            job,
            lane: "lane2".to_string(),
            upto: 20,
        },
    );
    let out = writing.handle(3, In::Subscribed { job, ok: true });
    assert_eq!(copied(&out), [21, 22], "分叉点以后的才抄，继承来的不抄");
    let out = writing.handle(
        4,
        In::Copied {
            job,
            pairs: vec![(21, 101), (22, 102)],
        },
    );
    assert_eq!(
        out,
        [Do::Respond {
            job,
            session: "lane2".to_string(),
            to: vec![12],
            msgs: vec!["m12".to_string()],
            ask: Ask::Text(Class::Plain),
            round: None,
            direct: false,
            join: false,
        }]
    );
}

#[test]
fn a_line_after_the_fork_point_is_copied_even_before_its_push_arrives() {
    let (mut writing, job) = busy(&[21, 22], 25, Limits::default());
    writing.handle(
        2,
        In::Forked {
            job,
            lane: "lane2".to_string(),
            upto: 20,
        },
    );
    let out = writing.handle(3, In::Subscribed { job, ok: true });
    let lines = out.iter().find_map(|todo| match todo {
        Do::Copy { lines, .. } => Some(lines.clone()),
        _ => None,
    });
    let lines = lines.unwrap_or_default();
    assert_eq!(
        lines.iter().map(|line| line.seq).collect::<Vec<_>>(),
        [21, 22, 25]
    );
    // 主线缓存里还没有 25：照 `conversation.write` 带来的抄。
    assert_eq!(
        lines[2],
        Line {
            seq: 25,
            text: "第25条弹幕".to_string(),
            external: "live:u25".to_string(),
            name: Some("观众25".to_string()),
            msg: Some("m25".to_string()),
        }
    );
    let out = writing.handle(
        4,
        In::Copied {
            job,
            pairs: vec![(21, 101), (22, 102), (25, 103)],
        },
    );
    assert_eq!(respond(&out), Some((job, "lane2".to_string(), vec![103])));
}

#[test]
fn only_the_latest_lines_are_copied_but_its_own_always_is() {
    let limits = Limits {
        copy_max: 3,
        ..Limits::default()
    };
    let heard: Vec<u64> = (21..=30).collect();
    let (mut writing, job) = busy(&heard, 22, limits);
    writing.handle(
        2,
        In::Forked {
            job,
            lane: "lane2".to_string(),
            upto: 20,
        },
    );
    let out = writing.handle(3, In::Subscribed { job, ok: true });
    assert_eq!(copied(&out), [22, 28, 29, 30]);
}

#[test]
fn nothing_to_copy_goes_straight_to_respond() {
    let (mut writing, job) = busy(&[12], 12, Limits::default());
    let out = open_lane(&mut writing, 2, job, "lane2", 20, 100);
    assert_eq!(respond(&out), Some((job, "lane2".to_string(), vec![12])));
}

#[test]
fn a_line_that_could_not_be_copied_drops_the_lane_and_forks_again() {
    let (mut writing, job) = busy(&[], 25, Limits::default());
    writing.handle(
        2,
        In::Forked {
            job,
            lane: "lane2".to_string(),
            upto: 20,
        },
    );
    writing.handle(3, In::Subscribed { job, ok: true });
    let out = writing.handle(
        4,
        In::Copied {
            job,
            pairs: Vec::new(),
        },
    );
    // 没开过轮的支线核心不会封存：退订以后删掉（施工 LV-43）。
    assert_eq!(
        out,
        [
            Do::Unsubscribe {
                session: "lane2".to_string()
            },
            Do::Delete {
                session: "lane2".to_string()
            },
            Do::Fork { job }
        ]
    );
}

#[test]
fn a_failed_fork_subscribe_or_respond_forks_again() {
    let (mut writing, job) = busy(&[12], 12, Limits::default());
    assert_eq!(
        writing.handle(2, In::ForkFailed { job }),
        [Do::Fork { job }]
    );
    writing.handle(
        3,
        In::Forked {
            job,
            lane: "lane2".to_string(),
            upto: 20,
        },
    );
    assert_eq!(
        writing.handle(4, In::Subscribed { job, ok: false }),
        [
            Do::Delete {
                session: "lane2".to_string()
            },
            Do::Fork { job }
        ],
        "没订阅上的不用退订，但要删（施工 LV-43）"
    );
    let out = open_lane(&mut writing, 5, job, "lane3", 20, 100);
    assert_eq!(respond(&out), Some((job, "lane3".to_string(), vec![12])));
    assert_eq!(
        writing.handle(
            6,
            In::Responded {
                job,
                ok: false,
                events: Vec::new()
            }
        ),
        [
            Do::Unsubscribe {
                session: "lane3".to_string()
            },
            Do::Delete {
                session: "lane3".to_string()
            },
            Do::Fork { job }
        ]
    );
}

#[test]
fn a_lane_turn_is_matched_by_the_lane_numbers_and_a_sealed_lane_is_unsubscribed() {
    let (mut writing, job) = busy(&[21], 25, Limits::default());
    writing.handle(
        2,
        In::Forked {
            job,
            lane: "lane2".to_string(),
            upto: 20,
        },
    );
    writing.handle(3, In::Subscribed { job, ok: true });
    writing.handle(
        4,
        In::Copied {
            job,
            pairs: vec![(21, 101), (25, 102)],
        },
    );
    writing.handle(
        5,
        In::Responded {
            job,
            ok: true,
            events: Vec::new(),
        },
    );
    // 支线里的 `triggers` 是抄进去的支线序号（探针第 2 条）。
    event(&mut writing, 6, "lane2", started(103, &[102]));
    let out = say(&mut writing, 7, "lane2", 103, "你好。再见");
    assert_eq!(
        out,
        [Do::Ready {
            id: "T25".to_string()
        }]
    );
    let out = event(
        &mut writing,
        8,
        "lane2",
        serde_json::json!({"kind": "session.sealed", "seq": 120, "body": {}}),
    );
    assert_eq!(
        out,
        [Do::Unsubscribe {
            session: "lane2".to_string()
        }]
    );
}

#[test]
fn speech_merged_into_a_floor_round_on_the_main_line_joins_it() {
    let mut writing = writing();
    let start = In::Start {
        round: 1,
        reason: Reason::Addressed,
        lines: vec!["L1".to_string()],
        seqs: vec![30],
        direct: true,
    };
    writing.handle(0, start);
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    let out = writing.handle(
        2,
        In::Merge {
            round: 1,
            seqs: vec![31],
            direct: true,
        },
    );
    // 主人直接说的并进先告诉引擎（施工 LV-43）。
    assert_eq!(out[0], Do::Think(Thought::Direct { round: 1 }));
    assert_eq!(
        out[1..],
        [Do::Respond {
            job: 1,
            session: MAIN.to_string(),
            to: vec![31],
            msgs: Vec::new(),
            ask: Ask::Floor(Reason::Addressed),
            round: Some(1),
            direct: true,
            join: true,
        }]
    );
}

#[test]
fn speech_merged_into_a_floor_round_on_a_lane_is_copied_first() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    let start = In::Start {
        round: 1,
        reason: Reason::Addressed,
        lines: vec!["L1".to_string()],
        seqs: vec![15],
        direct: true,
    };
    assert_eq!(writing.handle(1, start), [Do::Fork { job: 2 }]);
    let out = open_lane(&mut writing, 2, 2, "lane2", 20, 100);
    assert_eq!(out[0], Do::Think(Thought::Direct { round: 1 }));
    writing.handle(
        3,
        In::Responded {
            job: 2,
            ok: true,
            events: Vec::new(),
        },
    );
    event(
        &mut writing,
        4,
        MAIN,
        user(35, "主播又说了一句", "live:owner"),
    );
    let out = writing.handle(
        5,
        In::Merge {
            round: 1,
            seqs: vec![35],
            direct: true,
        },
    );
    assert_eq!(copied(&out), [35]);
    let out = writing.handle(
        6,
        In::Copied {
            job: 2,
            pairs: vec![(35, 110)],
        },
    );
    assert!(
        matches!(&out[..], [Do::Respond { session, to, join: true, .. }] if session == "lane2" && *to == [110]),
        "{out:?}"
    );
}
