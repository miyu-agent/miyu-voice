//! 会话那一层对着假的核心（开发包的 `FakeCore`，照语音助手测试的写法）：编号和序号的对应、调用的先后、会话被删了重开。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use miyu_ext::{Core, Extension, FakeCore};
use serde_json::{Map, Value, json};
use voice_engine::{Brain, Clip, Line, Thought};
use voice_hear::Confidence;

use super::{Desk, SPOKEN, Shared, TalkBrain, Text, Work};
use crate::host::engine::EngineSide;
use crate::host::journal::Journal;
use crate::host::words::since::{Item, Kind};

mod direct;
mod evening;
mod home;
mod look;
mod model;
mod notes;
mod people;
mod rounds;
mod scene;

/// 记下交给引擎的：一轮的事、朗读工具的语音。
#[derive(Default)]
pub(super) struct Recorder {
    thoughts: Mutex<Vec<Thought>>,
    voices: Mutex<Vec<(u64, String)>>,
}

impl Recorder {
    /// 取走记下的一轮的事。
    fn take(&self) -> Vec<Thought> {
        std::mem::take(&mut self.thoughts.lock().unwrap())
    }
}

impl EngineSide for Arc<Recorder> {
    fn think(&self, thought: Thought) {
        self.thoughts.lock().unwrap().push(thought);
    }

    fn voice(&self, round: u64, text: String, _: Clip) {
        self.voices.lock().unwrap().push((round, text));
    }
}

/// 核心推来 `session` 的一条事件。
fn push(desk: &mut Desk, session: &str, event: Value) {
    let session = session.to_string();
    desk.handle(Work::Pushed { session, event });
}

/// 直播包交来一条文字，记在现在的会话里，序号 `seq`；`owner` 是主人自己打的。
fn text(desk: &mut Desk, seq: u64, kind: Kind, owner: bool) {
    let session = desk.shared.session.lock().unwrap().clone().unwrap();
    let item = Item {
        kind,
        msg: format!("m{seq}"),
        named: false,
        pressed: false,
        unheard: false,
        waited: 0,
    };
    desk.handle(Work::Text(Text {
        session,
        seq,
        item,
        owner,
    }));
}

/// 听到第 `n` 句。
fn hear(desk: &mut Desk, n: u64, line: Line) {
    desk.handle(Work::Record {
        id: SPOKEN + n,
        line,
    });
}

/// 引擎开第 `round` 轮，回这几条。
fn begin(desk: &mut Desk, round: u64, items: &[u64]) {
    desk.handle(Work::Begin {
        round,
        items: items.to_vec(),
        names: Vec::new(),
        unheard: Vec::new(),
    });
}

/// 核心的 `turn` 由这几条开了、结束了。
fn started(turn: u64, triggers: &[u64]) -> Value {
    json!({"kind": "turn.started", "seq": turn, "turn": turn,
           "body": {"trigger": triggers.last(), "triggers": triggers}})
}

fn ended(turn: u64, reason: &str) -> Value {
    json!({"kind": "turn.ended", "seq": turn + 5, "turn": turn, "body": {"reason": reason}})
}

/// 某个方法收到的参数，照先后。
fn params(core: &FakeCore, method: &str) -> Vec<Value> {
    let its = calls(core).into_iter().filter(|(name, _)| name == method);
    its.map(|(_, params)| params).collect()
}

/// 记下推的字幕事件。
fn notices(shared: &Shared) -> Arc<Mutex<Vec<Value>>> {
    let got = Arc::new(Mutex::new(Vec::new()));
    let keep = Arc::clone(&got);
    let _ = shared
        .notice
        .set(Box::new(move |event| keep.lock().unwrap().push(event)));
    got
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
    // 开出来的轮从 99 往上数。
    let turn = AtomicU64::new(99);
    core.answer("session.respond", move |_| {
        Ok(json!({"events": [turn.fetch_add(1, Ordering::SeqCst)]}))
    });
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
        owner: true,
        named: false,
        pressed: false,
        confidence: Confidence::Sure,
    }
}

/// 头脑马上交回编号，事情照先后排着；做的那一头先记旁听、拿到序号，再照序号开始一轮。
#[test]
fn lines_are_recorded_before_the_round_that_answers_them() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = desk(&client);
    let (work, queue) = channel();
    let mut brain = TalkBrain::new(work, Arc::new(Shared::default()));
    let first = brain.record(&line("阿青", "三点开会。"));
    let second = brain.record(&line("#2", "我也去。"));
    assert_eq!((first, second), (SPOKEN + 1, SPOKEN + 2));
    assert!(brain.open(1, &[first, second], false, &[], &[]));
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
        json!({"session": "s1", "to": [10, 11], "tail": format!(
            "<turn-note>New since your last turn: 2 spoken lines (msg={}, {}). Calling stay_silent keeps you silent this turn.</turn-note>",
            owner["venue"]["msg"].as_str().unwrap(), got[6].1["venue"]["msg"].as_str().unwrap())})
    );
    assert_eq!(shared.persona.lock().unwrap().as_deref(), Some("teacher"));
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
    hear(&mut desk, 1, line("阿青", "还在吗？"));
    begin(&mut desk, 1, &[SPOKEN + 1]);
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

/// 施工 LV-91：队不限长，那一头一件都没做，排的也不等、不丢：少一条「结束了」就再也不开口。
#[test]
fn a_long_queue_neither_blocks_nor_drops() {
    let (work, queue) = channel();
    let mut brain = TalkBrain::new(work, Arc::new(Shared::default()));
    for _ in 0..10_000 {
        brain.record(&line("阿青", "嗯。"));
    }
    assert_eq!(queue.try_iter().count(), 10_000);
    drop(queue);
    assert!(
        !brain.open(1, &[1], false, &[], &[]),
        "那一头不在了：交不出去"
    );
    assert!(!brain.join(1, 1));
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
    hear(&mut desk, 1, likely("阿青", "三点开会。"));
    hear(&mut desk, 2, likely("#2", "我也去。"));
    hear(&mut desk, 3, line("阿青", "好的。"));
    let unsure = Line {
        confidence: Confidence::Unsure,
        ..line("?", "嗯。")
    };
    hear(&mut desk, 4, unsure);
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
}
