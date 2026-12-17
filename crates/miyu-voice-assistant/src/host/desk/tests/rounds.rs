//! 头脑的事交给在写的回答以后（施工 LV-43）：打断只打还在跑的那一轮，事实等主线空了再记；开轮一直被拒就收尾；说够了打断不记话。

use std::sync::Arc;
use std::sync::mpsc::sync_channel;

use serde_json::{Value, json};
use voice_engine::{Brain, Heard, Thought};
use voice_floor::Reason;

use super::{calls, desk, line, push, rig, start};
use crate::host::desk::{Shared, TalkBrain, Work};
use crate::host::journal::Journal;

/// 打断（施工 LV-43）：这一轮的活还在跑就打断它那条线（排着的留着），「听到了哪里」「没说出来」攒着，主线这一轮结束、空了
/// 才记。
#[test]
fn an_interruption_stops_the_running_turn_and_notes_wait_until_the_main_line_is_free() {
    let (core, client, _) = rig();
    let (mut desk, shared, thoughts) = desk(&client);
    desk.handle(Work::Open);
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "嗯。"),
    });
    desk.handle(Work::Start(start(3, Reason::Addressed, &["L1"])));
    push(
        &mut desk,
        &shared,
        "s1",
        json!({"kind": "turn.started", "seq": 20, "turn": 20, "body": {"triggers": [10]}}),
    );
    desk.handle(Work::Interrupt {
        round: 3,
        heard: Heard {
            done: vec!["第一句。".to_string()],
            cut: Some("第二".to_string()),
        },
    });
    desk.handle(Work::Unsaid {
        round: 3,
        texts: vec!["第三句。".to_string()],
    });
    let before: Vec<String> = calls(&core)
        .into_iter()
        .skip(5)
        .map(|(method, _)| method)
        .collect();
    assert_eq!(
        before,
        ["session.respond", "session.interrupt"],
        "主线还忙：事实攒着"
    );
    push(
        &mut desk,
        &shared,
        "s1",
        json!({"kind": "turn.ended", "seq": 30, "turn": 20, "body": {"reason": "interrupted"}}),
    );
    let got: Vec<(String, Value)> = calls(&core).into_iter().skip(5).collect();
    assert_eq!(got[1].1, json!({"session": "s1", "queued": "keep"}));
    assert_eq!(got[2].0, "session.note");
    assert_eq!(
        got[2].1["facts"][0]["text"],
        "The person cut in while you were speaking. They heard your reply up to: \u{201c}第一句。第二\u{201d} The rest was not read aloud."
    );
    assert_eq!(got[3].0, "session.note");
    assert_eq!(
        got[3].1["facts"][0]["text"],
        "These sentences were prepared but not spoken: \u{201c}第三句。\u{201d}"
    );
    assert_eq!(got.len(), 4);
    // 回的是主人对它说的一行：先告诉引擎这一轮是主人直接说的，再是核心那一轮开始了。
    assert_eq!(
        *thoughts.lock().unwrap(),
        [Thought::Direct { round: 3 }, Thought::Started { round: 3 }]
    );
}

/// 开轮一直被拒：重来三次，还不成就让这一轮收尾（告诉引擎结束了）。
#[test]
fn a_respond_refused_again_and_again_ends_the_round() {
    let (core, client, _) = rig();
    let (mut desk, _, thoughts) = desk(&client);
    desk.handle(Work::Open);
    core.answer("session.respond", |_| {
        Err(json!({"code": -32010, "message": "x", "data": {"reason": "already_answered"}}))
    });
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "嗯。"),
    });
    desk.handle(Work::Start(start(3, Reason::Addressed, &["L1"])));
    let responds = calls(&core)
        .iter()
        .filter(|(method, _)| method == "session.respond")
        .count();
    assert_eq!(responds, 4);
    assert_eq!(
        thoughts.lock().unwrap().last(),
        Some(&Thought::Ended { round: 3 })
    );
}

/// 说够了（施工 LV-23）：引擎先叫收住、再记下这一轮到头了；这一轮的活还在跑就打断它那条线，不往会话里记任何话。头脑把收住排给
/// 做事的一头。
#[test]
fn a_cancel_interrupts_without_noting_anything() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    desk.handle(Work::Start(start(1, Reason::Silence, &[])));
    let before = calls(&core).len();
    desk.handle(Work::Cancel { round: 1 });
    desk.handle(Work::Over {
        round: 1,
        cut: true,
        played: vec!["说了一句。".to_string()],
    });
    let after: Vec<(String, Value)> = calls(&core).into_iter().skip(before).collect();
    assert_eq!(
        after,
        [(
            "session.interrupt".to_string(),
            json!({"session": "s1", "queued": "keep"})
        )]
    );
    let (work, queue) = sync_channel(4);
    let mut brain = TalkBrain::new(
        work,
        Arc::new(Journal::new(None)),
        Arc::new(Shared::default()),
    );
    brain.cancel(7);
    assert!(matches!(queue.try_recv(), Ok(Work::Cancel { round: 7 })));
}
