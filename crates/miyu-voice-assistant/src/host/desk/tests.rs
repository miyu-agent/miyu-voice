//! 会话那一层对着假的核心（开发包的 `FakeCore`，照语音助手测试的写法）：行号和序号的对应、调用的先后、会话被删了重开。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, sync_channel};
use std::sync::{Arc, LockResult, Mutex, MutexGuard};
use std::time::Duration;

use miyu_ext::{Core, Extension, FakeCore};
use serde_json::{Map, Value, json};
use voice_engine::{Brain, Clip, Line, Thought};
use voice_floor::{Kind, Mode, Previous, Reason, Situation, Start, To};
use voice_hear::Confidence;

use super::{Desk, Shared, TalkBrain, Work};
use crate::host::engine::EngineSide;
use crate::host::journal::Journal;
use crate::host::writing::{Class, In, Text};

mod ask;
mod cut_off;
mod direct;
mod home;
mod lines;
mod look;
mod model;
mod people;
mod right_after;
mod rounds;
mod scene;

/// 记下交给引擎的：头脑的事件一份，别的（报好、撤掉、建后续、语音）写成一行字另一份。
#[derive(Default)]
pub(super) struct Recorder {
    thoughts: Mutex<Vec<Thought>>,
    pub(super) others: Mutex<Vec<String>>,
}

impl Recorder {
    /// 记下的头脑事件（写法同 `Mutex::lock`，测试里 `.lock().unwrap()`）。
    pub(super) fn lock(&self) -> LockResult<MutexGuard<'_, Vec<Thought>>> {
        self.thoughts.lock()
    }
}

impl EngineSide for Arc<Recorder> {
    fn think(&self, thought: Thought) {
        self.thoughts.lock().unwrap().push(thought);
    }

    fn ready(&self, id: &str) {
        self.others.lock().unwrap().push(format!("ready {id}"));
    }

    fn withdraw(&self, id: &str) {
        self.others.lock().unwrap().push(format!("withdraw {id}"));
    }

    fn follow(&self, id: &str, kind: Kind) {
        self.others
            .lock()
            .unwrap()
            .push(format!("follow {id} {kind:?}"));
    }

    fn voice(&self, round: u64, text: String, _: Clip) {
        self.others
            .lock()
            .unwrap()
            .push(format!("voice {round} {text}"));
    }
}

/// 核心推来一条事件（测试里自己推）：交给在写的回答，交回的调核心的事照先后做掉。
pub(super) fn push(desk: &mut Desk, shared: &Shared, session: &str, event: Value) {
    let todos = shared.input(
        crate::host::desk::now_ms(),
        In::Event {
            session: session.to_string(),
            event,
        },
    );
    for todo in todos {
        desk.handle(Work::Core(todo));
    }
}

/// 直播包交来一条文字（`conversation.write` 那一路），场控当场请写（施工 LV-70：原来一交来就写；主人自己打的不用请）。
pub(super) fn post(desk: &mut Desk, shared: &Shared, seq: u64, class: Class) {
    arrive(desk, shared, seq, class);
    if class != Class::Owner {
        desk.handle(Work::Invite {
            ids: vec![format!("T{seq}")],
        });
    }
}

/// 直播包交来一条文字，场控还没请写：行号对上，交给在写的回答，交回的调核心的事照先后做掉。
pub(super) fn arrive(desk: &mut Desk, shared: &Shared, seq: u64, class: Class) {
    desk.handle(Work::Text {
        id: format!("T{seq}"),
        seq,
        from: "样本观众".to_string(),
        words: vec!["样本观众".to_string()],
        owner: class == Class::Owner,
    });
    let text = Text {
        seq,
        class,
        msg: Some(format!("m{seq}")),
    };
    let todos = {
        let mut writing = shared.writing.lock().unwrap();
        let out = writing.text(crate::host::desk::now_ms(), text).unwrap();
        shared.apply(out)
    };
    for todo in todos {
        desk.handle(Work::Core(todo));
    }
}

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
    // 换场景时退订旧的会话。
    core.answer("unsubscribe", |_| Ok(json!({})));
    (core, client, opened)
}

/// 起一个会话那一层，主人是「阿青」，交给引擎的记下来。
fn desk(core: &Core) -> (Desk, Arc<Shared>, Arc<Recorder>) {
    let shared = Arc::new(Shared::default());
    *shared.owners.lock().unwrap() = vec!["阿青".to_string()];
    let thoughts = Arc::new(Recorder::default());
    let _ = shared.engine.set(Box::new(Arc::clone(&thoughts)));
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
        reply: false,
        confidence: Confidence::Sure,
    }
}

fn start(round: u64, reason: Reason, lines: &[&str]) -> Start {
    Start {
        round,
        reason,
        lines: lines.iter().map(ToString::to_string).collect(),
        cut: None,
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
    let mut brain = TalkBrain::new(
        work,
        Arc::new(Journal::new(None)),
        Arc::new(Shared::default()),
    );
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
            "session.configure",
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
        got[3].1["facts"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("Replies in this session are spoken aloud")
    );
    let owner = &got[5].1;
    assert_eq!(owner["as"], json!({"external": "talk:owner"}));
    assert_eq!(owner["venue"]["ambient"], true);
    assert_eq!(owner["venue"]["name"], "阿青");
    assert_eq!(got[6].1["as"], json!({"external": "talk:#2"}));
    assert_ne!(owner["venue"]["msg"], got[6].1["venue"]["msg"]);
    assert_eq!(
        got[7].1,
        json!({"session": "s1", "to": [10, 11], "tail": "<turn-note>#2 just spoke to you.</turn-note>"})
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
        quiet: false,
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
                "<turn-note>Nobody has spoken for 45 seconds. Calling stay_silent keeps you silent this turn.</turn-note>"}]}),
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

/// 排着的满了：头脑照样马上回，丢掉的记一笔，不卡住引擎。
#[test]
fn a_full_queue_drops_instead_of_blocking() {
    let (work, _queue) = sync_channel(2);
    let journal = Arc::new(Journal::new(None));
    let mut brain = TalkBrain::new(work, Arc::clone(&journal), Arc::new(Shared::default()));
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
    assert_eq!(
        respond,
        Some(json!("<turn-note>阿青? just spoke to you.</turn-note>"))
    );
}
