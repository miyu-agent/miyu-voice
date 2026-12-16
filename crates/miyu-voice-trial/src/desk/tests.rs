//! 会话那一层对着假的核心（开发包的 `FakeCore`，照语音助手测试的写法）：行号和序号的对应、调用的先后、会话被删了重开。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use miyu_ext::{Core, Extension, FakeCore};
use serde_json::{Map, Value, json};
use voice_engine::{Brain, Heard, Line, Thought};
use voice_floor::{Mode, Previous, Reason, Situation, Start, To};
use voice_hear::Confidence;

use super::{Desk, Shared, TalkBrain, Work};
use crate::journal::Journal;

mod direct;
mod people;
mod scene;

/// 一个假核心和连着它的 `Core`：`venue.session` 先交 `s1`，`session.send` 交递增的序号（从 10 起）。
fn rig() -> (FakeCore, Core, Arc<AtomicU64>) {
    let mut ext = Extension::new("t", "0");
    let (ready, client) = mpsc::channel::<Core>();
    let ready = Mutex::new(ready);
    ext.ready(move |core| {
        let _ = ready.lock().unwrap().send(core.clone());
    });
    let core = FakeCore::start(ext, Map::new());
    let client = client.recv_timeout(Duration::from_secs(10)).unwrap();
    let opened = Arc::new(AtomicU64::new(0));
    let count = Arc::clone(&opened);
    core.answer("venue.session", move |_| {
        let n = count.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(json!({"session": format!("s{n}"), "created": true}))
    });
    core.answer("venue.plugins", |_| Ok(json!({})));
    core.answer("subscribe", |_| Ok(json!({"persona": "teacher"})));
    core.answer("session.note", |_| Ok(json!({"events": [1]})));
    let seq = AtomicU64::new(10);
    core.answer("session.send", move |_| {
        Ok(json!({"events": [seq.fetch_add(1, Ordering::SeqCst)]}))
    });
    core.answer("session.respond", |_| Ok(json!({"events": [99]})));
    core.answer("session.interrupt", |_| {
        Err(json!({"code": -32010, "message": "no", "data": {"reason": "not_running"}}))
    });
    (core, client, opened)
}

/// 起一个会话那一层，主人是「阿青」，头脑的事件记进交回的列表。
fn desk(core: &Core) -> (Desk, Arc<Shared>, Arc<Mutex<Vec<Thought>>>) {
    let shared = Arc::new(Shared::default());
    *shared.owners.lock().unwrap() = vec!["阿青".to_string()];
    let thoughts = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&thoughts);
    let _ = shared
        .sink
        .set(Box::new(move |thought| sink.lock().unwrap().push(thought)));
    let journal = Arc::new(Journal::new(None));
    let desk = Desk::new(
        core.clone(),
        Arc::clone(&shared),
        journal,
        String::new(),
        String::new(),
    );
    (desk, shared, thoughts)
}

/// 假核心收到的调用：方法名和参数，不算握手、登记那几样。
fn calls(core: &FakeCore) -> Vec<(String, Value)> {
    core.received()
        .into_iter()
        .filter_map(|line| {
            let method = line["method"].as_str()?.to_string();
            (!matches!(method.as_str(), "hello" | "provide" | "package.methods"))
                .then(|| (method, line["params"].clone()))
        })
        .collect()
}

fn line(speaker: &str, text: &str) -> Line {
    Line {
        speaker: speaker.to_string(),
        start: 0,
        end: 1000,
        text: text.to_string(),
        to: To::Ai,
        confidence: Confidence::Sure,
    }
}

fn start(round: u64, reason: Reason, lines: &[&str]) -> Start {
    Start {
        round,
        reason,
        lines: lines.iter().map(ToString::to_string).collect(),
        situation: Situation {
            mode: Mode::Active,
            hot: false,
            previous: Previous::Nothing,
            since_ai: None,
            since_voice: Some(45_000),
            quiet: 45_000,
            waiting: 0,
        },
    }
}

/// 头脑马上交回行号，事情照先后排着；做的那一头先记旁听、拿到序号，再照序号开始一轮。
#[test]
fn lines_are_recorded_before_the_round_that_answers_them() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = desk(&client);
    let (work, queue) = sync_channel(16);
    let mut brain = TalkBrain::new(work, Arc::new(Journal::new(None)));
    let first = brain.record(&line("阿青", "三点开会。"));
    let second = brain.record(&line("#2", "我也去。"));
    assert_eq!((first.as_str(), second.as_str()), ("L1", "L2"));
    brain.start(&start(1, Reason::Addressed, &["L1", "L2"]));
    desk.handle(Work::Open);
    while let Ok(next) = queue.try_recv() {
        desk.handle(next);
    }
    let got = calls(&core);
    let methods: Vec<&str> = got.iter().map(|(method, _)| method.as_str()).collect();
    assert_eq!(
        methods,
        [
            "venue.plugins",
            "venue.session",
            "session.note",
            "subscribe",
            "session.send",
            "session.send",
            "session.respond"
        ]
    );
    assert_eq!(
        got[1].1,
        json!({"venue": "talk:local", "kind": "group", "images": false, "sandbox": false})
    );
    assert!(
        got[2].1["facts"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("Replies in this session are spoken aloud")
    );
    let owner = &got[4].1;
    assert_eq!(owner["as"], json!({"external": "talk:owner"}));
    assert_eq!(owner["venue"]["ambient"], true);
    assert_eq!(owner["venue"]["name"], "阿青");
    assert_eq!(got[5].1["as"], json!({"external": "talk:#2"}));
    assert_ne!(owner["venue"]["msg"], got[5].1["venue"]["msg"]);
    assert_eq!(
        got[6].1,
        json!({"session": "s1", "to": [10, 11], "tail": "#2 just spoke to you."})
    );
    assert_eq!(shared.persona.lock().unwrap().as_deref(), Some("teacher"));
}

/// 没有行可回（安静了很久）：当前情况那一句作为事实开始这一轮，不另带 `tail`。并进的不带 `tail`。
#[test]
fn a_round_without_lines_starts_from_a_fact_and_a_merge_has_no_tail() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    desk.handle(Work::Start(start(4, Reason::Silence, &[])));
    desk.handle(Work::Record {
        id: "L7".to_string(),
        line: line("阿青", "对了。"),
    });
    desk.handle(Work::Merge {
        round: 4,
        lines: vec!["L7".to_string(), "L404".to_string()],
    });
    let responds: Vec<Value> = calls(&core)
        .into_iter()
        .filter(|(method, _)| method == "session.respond")
        .map(|(_, params)| params)
        .collect();
    assert_eq!(
        responds,
        [
            json!({"session": "s1", "facts": [{"kind": "voice", "text":
                "Nobody has spoken for 45 seconds. Calling stay_silent keeps you silent this turn."}]}),
            json!({"session": "s1", "to": [10]}),
        ]
    );
}

/// 会话被删了：记旁听时核心说没有这个会话，重开一个（再记一次「念出来的」、再订阅），这一句发进新的会话；之后的轮
/// 用新会话里的序号。
#[test]
fn a_deleted_session_is_opened_again_and_the_line_resent() {
    let (core, client, opened) = rig();
    let (mut desk, shared, _) = desk(&client);
    desk.handle(Work::Open);
    let gone = Arc::new(AtomicU64::new(1));
    let seq = AtomicU64::new(20);
    core.answer("session.send", move |params| {
        if params["session"] == "s1" && gone.swap(0, Ordering::SeqCst) == 1 {
            return Err(json!({"code": -32010, "message": "gone",
                              "data": {"reason": "session_not_found"}}));
        }
        Ok(json!({"events": [seq.fetch_add(1, Ordering::SeqCst)]}))
    });
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "还在吗？"),
    });
    desk.handle(Work::Start(start(1, Reason::Addressed, &["L1"])));
    assert_eq!(opened.load(Ordering::SeqCst), 2);
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("s2"));
    let got = calls(&core);
    let sends: Vec<&Value> = got
        .iter()
        .filter(|(method, _)| method == "session.send")
        .map(|(_, params)| params)
        .collect();
    assert_eq!(sends.len(), 2);
    assert_eq!(
        (&sends[0]["session"], &sends[1]["session"]),
        (&json!("s1"), &json!("s2"))
    );
    assert_eq!(sends[0]["venue"]["msg"], sends[1]["venue"]["msg"]);
    let last = got.last().unwrap();
    assert_eq!(last.0, "session.respond");
    assert_eq!(last.1["session"], "s2");
    assert_eq!(last.1["to"], json!([20]));
    let subscribed = got
        .iter()
        .filter(|(method, _)| method == "subscribe")
        .count();
    assert_eq!(subscribed, 2);
}

/// 打断：先 `session.interrupt`（排着的留着），已经结束了的照样记听到了哪里；没说出来的记一笔。开始一轮被拒的，
/// 告诉引擎这一轮结束了。
#[test]
fn interruptions_notes_and_refusals() {
    let (core, client, _) = rig();
    let (mut desk, _, thoughts) = desk(&client);
    desk.handle(Work::Open);
    core.answer("session.respond", |_| {
        Err(json!({"code": -32010, "message": "x", "data": {"reason": "already_answered"}}))
    });
    desk.handle(Work::Interrupt {
        round: 2,
        heard: Heard {
            done: vec!["第一句。".to_string()],
            cut: Some("第二".to_string()),
        },
    });
    desk.handle(Work::Unsaid {
        round: 2,
        texts: vec!["第三句。".to_string()],
    });
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "嗯。"),
    });
    desk.handle(Work::Start(start(3, Reason::Addressed, &["L1"])));
    let got = calls(&core);
    let after_open: Vec<(String, Value)> = got.into_iter().skip(4).collect();
    assert_eq!(after_open[0].0, "session.interrupt");
    assert_eq!(after_open[0].1, json!({"session": "s1", "queued": "keep"}));
    assert_eq!(after_open[1].0, "session.note");
    assert_eq!(
        after_open[1].1["facts"][0]["text"],
        "The person cut in while you were speaking. They heard your reply up to: \u{201c}第一句。第二\u{201d} The rest was not read aloud."
    );
    assert_eq!(after_open[2].0, "session.note");
    assert_eq!(
        after_open[2].1["facts"][0]["text"],
        "These sentences were prepared but not spoken: \u{201c}第三句。\u{201d}"
    );
    // 回的是主人对它说的一行：先告诉引擎这一轮是主人直接说的（施工 LV-19），开始被拒以后告诉引擎结束了。
    assert_eq!(
        *thoughts.lock().unwrap(),
        [Thought::Direct { round: 3 }, Thought::Ended { round: 3 }]
    );
}

/// 施工 LV-19：收住一轮调 `session.interrupt`（排着的留着、记在开始它的会话里），不往会话里记任何话；头脑把它排给做事的一头。
#[test]
fn a_cancel_interrupts_without_noting_anything() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    desk.handle(Work::Text {
        id: "T40".to_string(),
        seq: 40,
        from: "样本观众".to_string(),
        words: Vec::new(),
    });
    desk.handle(Work::Start(start(1, Reason::Plain, &["T40"])));
    let before = calls(&core).len();
    desk.handle(Work::Cancel { round: 1 });
    let after: Vec<(String, Value)> = calls(&core).into_iter().skip(before).collect();
    assert_eq!(
        after,
        [(
            "session.interrupt".to_string(),
            json!({"session": "s1", "queued": "keep"})
        )]
    );
    let (work, queue) = sync_channel(4);
    let mut brain = TalkBrain::new(work, Arc::new(Journal::new(None)));
    brain.cancel(7);
    assert!(matches!(queue.try_recv(), Ok(Work::Cancel { round: 7 })));
}

/// 排着的满了：头脑照样马上回，丢掉的记一笔，不卡住引擎。
#[test]
fn a_full_queue_drops_instead_of_blocking() {
    let (work, _queue) = sync_channel(2);
    let journal = Arc::new(Journal::new(None));
    let mut brain = TalkBrain::new(work, Arc::clone(&journal));
    for _ in 0..10 {
        brain.record(&line("阿青", "嗯。"));
    }
    assert!(
        journal
            .recent()
            .iter()
            .any(|entry| entry.contains("dropped"))
    );
}

/// 施工 LV-6：认人的把握是「可能」的，会话里名字后面加 `?`，身份不加；确定的、认不出的照旧。
#[test]
fn a_likely_speaker_is_written_with_a_question_mark_but_keeps_the_identity() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    let likely = |speaker: &str, text: &str| Line {
        confidence: Confidence::Likely,
        ..line(speaker, text)
    };
    for (id, line) in [
        ("L1", likely("阿青", "三点开会。")),
        ("L2", likely("#2", "我也去。")),
        ("L3", line("阿青", "好的。")),
        (
            "L4",
            Line {
                confidence: Confidence::Unsure,
                ..line("?", "嗯。")
            },
        ),
    ] {
        desk.handle(Work::Record {
            id: id.to_string(),
            line,
        });
    }
    desk.handle(Work::Start(start(1, Reason::Addressed, &["L1"])));
    let got = calls(&core);
    let sent: Vec<(Value, Value)> = got
        .iter()
        .filter(|(method, _)| method == "session.send")
        .map(|(_, params)| {
            (
                params["venue"]["name"].clone(),
                params["as"]["external"].clone(),
            )
        })
        .collect();
    assert_eq!(
        sent,
        [
            (json!("阿青?"), json!("talk:owner")),
            (json!("#2?"), json!("talk:#2")),
            (json!("阿青"), json!("talk:owner")),
            (json!("?"), json!("talk:?")),
        ]
    );
    let respond = got
        .iter()
        .find(|(method, _)| method == "session.respond")
        .map(|(_, params)| params["tail"].clone());
    assert_eq!(respond, Some(json!("阿青? just spoke to you.")));
}
