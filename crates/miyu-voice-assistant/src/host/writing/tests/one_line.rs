//! 只有主线（施工 LV-60）：文字一个接一个在主线上开轮，主线那一轮结束就开下一个（不等播完）；场控开的活插在等着的文字前面；
//! 并进正在跑的那一轮；回报开的外来的轮占着主线，等着的文字照先后排在它后面。

use serde_json::json;
use voice_engine::Thought;
use voice_floor::Reason;

use super::{MAIN, ended, event, post, respond, say, started, started_by, writing};
use crate::host::writing::{Ask, Class, Do, In, Over};

fn ok(job: u64, events: Vec<u64>) -> In {
    In::Responded {
        job,
        ok: true,
        events,
    }
}

/// 施工 LV-60 验收 1：三条文字接连交来，主线上一个接一个开轮；第二条在第一条那一轮结束以后才开，不等第一条播完；先后照交来的。
#[test]
fn texts_take_turns_on_the_main_line_without_waiting_for_playback() {
    let mut writing = writing();
    let out = post(&mut writing, 0, 10, Class::Plain);
    assert_eq!(respond(&out), Some((1, MAIN.to_string(), vec![10])));
    assert!(
        post(&mut writing, 1, 11, Class::Named).is_empty(),
        "主线忙：等"
    );
    assert!(post(&mut writing, 2, 12, Class::Plain).is_empty());
    assert_eq!(writing.writing(), 1);
    writing.handle(3, ok(1, Vec::new()));
    event(&mut writing, 4, MAIN, started(20, &[10]));
    assert_eq!(
        say(&mut writing, 5, MAIN, 20, "第一条。还"),
        [Do::Ready {
            id: "T10".to_string()
        }]
    );
    assert!(
        say(&mut writing, 6, MAIN, 20, "在写").is_empty(),
        "那一轮没结束：第二条照旧等"
    );
    // 那一轮结束：第二条马上开（第一条报好了，场控还没为它开轮、一句都没播）。
    let out = event(&mut writing, 7, MAIN, ended(20));
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![11])));
    assert_eq!(writing.writing(), 1);
    assert_eq!(writing.unfinished(), 3);
    writing.handle(8, ok(2, Vec::new()));
    event(&mut writing, 9, MAIN, started(30, &[11]));
    say(&mut writing, 10, MAIN, 30, "第二条。");
    let out = event(&mut writing, 11, MAIN, ended(30));
    assert_eq!(respond(&out), Some((3, MAIN.to_string(), vec![12])));
    // 写比播超前：三条都报好、还没有一条开轮，没播完的照旧存着。
    writing.handle(12, ok(3, Vec::new()));
    event(&mut writing, 13, MAIN, started(40, &[12]));
    say(&mut writing, 14, MAIN, 40, "第三条。");
    event(&mut writing, 15, MAIN, ended(40));
    assert_eq!(writing.writing(), 0);
    assert_eq!(writing.unfinished(), 3);
    let out = writing.handle(
        16,
        In::Start {
            round: 1,
            reason: Reason::Plain,
            lines: vec!["T10".to_string()],
            seqs: Vec::new(),
            direct: false,
        },
    );
    assert_eq!(
        out,
        [
            Do::Think(Thought::Started { round: 1 }),
            Do::Think(Thought::Text {
                round: 1,
                text: "第一条。还在写".to_string()
            }),
            Do::Think(Thought::Ended { round: 1 })
        ]
    );
}

/// 施工 LV-60 验收 1：场控开的活（这里是安静太久）插在等着的文字前面，主线空了先开它。
#[test]
fn a_floor_round_goes_before_waiting_texts() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    post(&mut writing, 0, 11, Class::Plain);
    post(&mut writing, 0, 12, Class::Plain);
    let out = writing.handle(
        1,
        In::Start {
            round: 1,
            reason: Reason::Silence,
            lines: Vec::new(),
            seqs: Vec::new(),
            direct: false,
        },
    );
    assert!(out.is_empty(), "主线忙：场控开的也等 {out:?}");
    writing.handle(2, ok(1, Vec::new()));
    event(&mut writing, 3, MAIN, started(20, &[10]));
    let out = event(&mut writing, 4, MAIN, ended(20));
    assert!(
        matches!(&out[..], [.., Do::Respond { job: 4, to, ask: Ask::Floor(Reason::Silence), .. }] if to.is_empty()),
        "{out:?}"
    );
    writing.handle(5, ok(4, vec![40, 41]));
    assert_eq!(
        event(&mut writing, 6, MAIN, started_by(41, 40)),
        [Do::Think(Thought::Started { round: 1 })]
    );
    let out = event(&mut writing, 7, MAIN, ended(41));
    assert!(
        respond(&out).is_none(),
        "施工 LV-70：场控那一轮还没说完，不写文字的 {out:?}"
    );
    let out = writing.handle(
        8,
        In::Over {
            round: 1,
            how: Over::Ended,
        },
    );
    assert_eq!(respond(&out), Some((2, MAIN.to_string(), vec![11])));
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
    writing.handle(1, ok(1, Vec::new()));
    let out = writing.handle(
        2,
        In::Merge {
            round: 1,
            seqs: vec![31],
            direct: true,
            quiet: false,
        },
    );
    // 怎么接的先告诉场控（施工 LV-83）；主人直接说的并进先告诉引擎（施工 LV-43）。
    let how = voice_floor::Took::In;
    assert_eq!(
        out[..2],
        [
            Do::Think(Thought::Took { round: 1, how }),
            Do::Think(Thought::Direct { round: 1 })
        ]
    );
    assert_eq!(
        out[2..],
        [Do::Respond {
            job: 1,
            session: MAIN.to_string(),
            to: vec![31],
            msgs: Vec::new(),
            look: None,
            first: None,
            ask: Ask::Floor(Reason::Addressed),
            round: Some(1),
            direct: true,
            join: true,
        }]
    );
}

/// 施工 LV-60 验收 4：主线上有文字在等的时候来了子代理回报开的轮（核心先开了它，宿主开轮的回应后到）：主线算忙，后来交的文字
/// 也等；回报写的话报成普通的、照报好的先后排，回报那一轮结束以后主线还被第一条占着，第一条那一轮结束了才开下一条。
#[test]
fn a_report_turn_while_texts_wait_keeps_the_main_line_and_plays_in_order() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    let report = json!({"kind": "child.reported", "seq": 60, "by": {"kind": "session", "id": "child1"},
                        "body": {"job": "j1", "session": "child1", "reason": "done", "text": "做完了。"}});
    event(&mut writing, 1, MAIN, report);
    assert!(
        event(&mut writing, 2, MAIN, started_by(61, 60)).is_empty(),
        "开轮的回应还没到：先压着"
    );
    assert!(writing.handle(3, ok(1, vec![62])).is_empty());
    assert!(writing.main_busy());
    assert!(
        post(&mut writing, 4, 11, Class::Plain).is_empty(),
        "主线忙：等"
    );
    assert_eq!(
        say(&mut writing, 5, MAIN, 61, "子代理回来了。嗯"),
        [
            Do::Follow {
                id: "M61".to_string(),
                class: Class::Plain
            },
            Do::Ready {
                id: "M61".to_string()
            }
        ]
    );
    let out = event(&mut writing, 6, MAIN, ended(61));
    assert!(respond(&out).is_none(), "第一条还占着主线 {out:?}");
    event(&mut writing, 7, MAIN, started(63, &[10]));
    assert_eq!(
        say(&mut writing, 8, MAIN, 63, "第十条。嗯"),
        [Do::Ready {
            id: "T10".to_string()
        }]
    );
    let out = event(&mut writing, 9, MAIN, ended(63));
    assert_eq!(respond(&out), Some((3, MAIN.to_string(), vec![11])));
    assert_eq!(writing.unfinished(), 3, "回报的、第十条、第十一条");
}
