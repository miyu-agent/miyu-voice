//! 施工 LV-51：主线清空、压缩了交 `Cleared`（施工 LV-53 起压缩也交）；一轮被人从外面打断，它那一段跟着停（宿主自己打断的不走这条路）；只有
//! 人发话开的外来的轮算「主人」，子代理的回报开的照普通的文字单位。

use serde_json::{Value, json};
use voice_engine::Thought;
use voice_floor::Reason;

use super::{MAIN, event, post, say, started, started_by, typed, writing};
use crate::host::writing::{Class, Do, In, Over, Why, Writing};

fn compacted(seq: u64, trigger: &str) -> Value {
    json!({"kind": "context.compacted", "seq": seq, "turn": seq - 1,
           "body": {"upto": seq - 2, "summary": "", "trigger": trigger}})
}

fn interrupted(turn: u64) -> Value {
    json!({"kind": "turn.ended", "seq": turn + 50, "turn": turn, "by": {"kind": "person"},
           "body": {"reason": "interrupted"}})
}

fn start(writing: &mut Writing, round: u64, reason: Reason, id: &str) -> Vec<Do> {
    writing.handle(
        5,
        In::Start {
            round,
            reason,
            lines: vec![id.to_string()],
            seqs: Vec::new(),
            direct: false,
        },
    )
}

/// 施工 LV-53：清空、人压缩、自动压缩都交 `Cleared`，带 `trigger` 原样；别的事件不交。
#[test]
fn a_clear_or_any_compaction_asks_for_the_notes_again() {
    let mut writing = writing();
    for trigger in ["clear", "manual", "auto"] {
        assert_eq!(
            event(&mut writing, 1, MAIN, compacted(30, trigger)),
            [Do::Cleared {
                session: MAIN.to_string(),
                why: trigger.to_string()
            }]
        );
    }
    let other = json!({"kind": "session.meta_changed", "seq": 41, "body": {"title": "直播间"}});
    assert!(event(&mut writing, 2, MAIN, other).is_empty());
    // 别的会话的清空不管（只认主线）。
    assert!(event(&mut writing, 3, "other", compacted(50, "clear")).is_empty());
}

/// 主人在界面里发的一句开的轮，写了两段：头一段开了轮在播，后续报好了还没开轮。人按了停：开了轮的交 `Stopped`、后续撤掉，
/// 不交 `Ended`。
#[test]
fn an_outside_interrupt_stops_the_playing_round_and_withdraws_the_rest() {
    let mut writing = writing();
    event(&mut writing, 0, MAIN, typed(7, "说一段长的"));
    event(&mut writing, 1, MAIN, started(50, &[7]));
    say(&mut writing, 2, MAIN, 50, "第一句。第二");
    start(&mut writing, 9, Reason::Owner, "M50");
    super::tool(&mut writing, 3, MAIN, 50);
    let out = say(&mut writing, 4, MAIN, 50, "第三句。第四");
    assert!(out.contains(&Do::Ready {
        id: "M50+1".to_string()
    }));
    let out = event(&mut writing, 6, MAIN, interrupted(50));
    assert_eq!(
        out,
        [
            Do::Think(Thought::Stopped { round: 9 }),
            Do::Withdraw {
                id: "M50+1".to_string()
            }
        ]
    );
    assert!(!writing.main_busy(), "主线空了");
}

/// 一条弹幕的一轮开了轮在播，被人从外面打断（人在界面里按了停）：一样停下，主线空了接着开等着的下一条（施工 LV-60：原来测的是
/// 支线上的同一件事）。
#[test]
fn an_outside_interrupt_of_a_text_turn_stops_it_too() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    post(&mut writing, 1, 11, Class::Plain);
    writing.handle(
        2,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 5, MAIN, started(40, &[10]));
    say(&mut writing, 5, MAIN, 40, "这一句。还");
    start(&mut writing, 3, Reason::Plain, "T10");
    let out = event(&mut writing, 6, MAIN, interrupted(40));
    assert_eq!(out, [Do::Think(Thought::Stopped { round: 3 })]);
    // 施工 LV-70：引擎说那一轮停下了才写下一条。
    let out = writing.handle(
        7,
        In::Over {
            round: 3,
            how: Over::Cancelled,
        },
    );
    assert_eq!(super::respond(&out), Some((2, MAIN.to_string(), vec![11])));
}

/// 文字的一轮还没开轮就被人从外面打断：撤掉、推 `dropped`（`stopped`）。
#[test]
fn an_outside_interrupt_before_any_round_drops_the_text() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 2, MAIN, started(30, &[10]));
    say(&mut writing, 3, MAIN, 30, "第一句。第");
    let out = event(&mut writing, 4, MAIN, interrupted(30));
    assert_eq!(
        out,
        [
            Do::Withdraw {
                id: "T10".to_string()
            },
            Do::Dropped {
                seq: 10,
                why: Why::Stopped
            }
        ]
    );
}

/// 宿主自己打断的（场控收住了那一轮、钟到了）：推来的 `interrupted` 照旧收尾，不交 `Stopped`。
#[test]
fn an_interrupt_the_host_asked_for_takes_the_old_path() {
    // 场控收住（宿主交了 `Interrupt`，活记着 `cut`）。
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 2, MAIN, started(30, &[10]));
    say(&mut writing, 3, MAIN, 30, "第一句。第二");
    start(&mut writing, 4, Reason::Plain, "T10");
    let out = writing.handle(
        5,
        In::Over {
            round: 4,
            how: Over::Cancelled,
        },
    );
    assert!(out.contains(&Do::Interrupt {
        session: MAIN.to_string()
    }));
    let out = event(&mut writing, 6, MAIN, interrupted(30));
    assert!(
        !out.iter()
            .any(|todo| matches!(todo, Do::Think(Thought::Stopped { .. }))),
        "{out:?}"
    );
    // 钟（60 秒没动静，宿主收住、活失败了）。
    let mut writing = super::writing();
    post(&mut writing, 0, 10, Class::Plain);
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 2, MAIN, started(30, &[10]));
    let out = writing.handle(61_000, In::Tick);
    assert!(out.contains(&Do::Interrupt {
        session: MAIN.to_string()
    }));
    let out = event(&mut writing, 61_001, MAIN, interrupted(30));
    assert!(
        !out.iter()
            .any(|todo| matches!(todo, Do::Think(Thought::Stopped { .. }))),
        "{out:?}"
    );
}

/// 子代理的回报开的外来的轮：后续报成普通的（排在普通那一队的队尾），算进 `busy` 的数，钟照普通的管；人发话开的照旧是主人。
#[test]
fn a_turn_opened_by_a_report_is_a_plain_unit_and_a_typed_one_is_the_owner() {
    let mut writing = super::with(crate::host::writing::Limits::default());
    let report = json!({"kind": "child.reported", "seq": 60, "by": {"kind": "session", "id": "child1"},
                        "body": {"job": "j1", "session": "child1", "reason": "done", "text": "做完了。"}});
    event(&mut writing, 0, MAIN, report);
    event(&mut writing, 1, MAIN, started_by(61, 60));
    let out = say(&mut writing, 2, MAIN, 61, "子代理回来了。嗯");
    assert_eq!(
        out[0],
        Do::Follow {
            id: "M61".to_string(),
            class: Class::Plain
        }
    );
    assert_eq!(writing.unfinished(), 1, "回报的那一件算一个");
    post(&mut writing, 3, 70, Class::Plain);
    post(&mut writing, 3, 71, Class::Plain);
    assert!(
        writing.text(3, super::text(72, Class::Plain)).is_err(),
        "加上回报那一件到 3 个，第 4 条回 busy"
    );
    // 钟：回报的轮还在写、60 秒没动静，照普通的收住（主人的不收）。
    let out = writing.handle(62_002, In::Tick);
    assert!(out.contains(&Do::Interrupt {
        session: MAIN.to_string()
    }));
    // 人发话开的：主人。
    let mut writing = super::writing();
    event(&mut writing, 0, MAIN, typed(80, "放首歌"));
    event(&mut writing, 1, MAIN, started_by(81, 80));
    let out = say(&mut writing, 2, MAIN, 81, "好的。嗯");
    assert_eq!(
        out[0],
        Do::Follow {
            id: "M81".to_string(),
            class: Class::Owner
        }
    );
    let out = writing.handle(62_002, In::Tick);
    assert!(
        !out.iter().any(|todo| matches!(todo, Do::Interrupt { .. })),
        "{out:?}"
    );
}
