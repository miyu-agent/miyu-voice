//! 施工 LV-9：场景（订阅不上不切、身份跟着场所换、别的包是 `busy`、只有打开的那个包能关、说明每个会话只记一次）、文字参与者
//! 的行（行号直接对上序号、补上名字作为事实）、每一轮记在开始它的那个会话里。

use std::sync::mpsc::sync_channel;

use miyu_ext::{FakeCore, MethodError};
use serde_json::{Value, json};
use voice_engine::{Heard, Thought};
use voice_floor::Reason;

use super::{calls, desk, line, post, push, rig, start};
use crate::host::desk::{Desk, SceneRequest, Work};
use crate::host::writing::Class;

fn request(on: bool, session: &str, from: &str) -> SceneRequest {
    SceneRequest {
        on,
        venue: if on {
            "live:test".to_string()
        } else {
            String::new()
        },
        session: session.to_string(),
        owner: if on {
            "live:owner".to_string()
        } else {
            String::new()
        },
        notify: on.then(|| "fake-stage".to_string()),
        from: Some(from.to_string()),
        banned: Vec::new(),
        look: false,
    }
}

/// 照先后做一次场景，交回结果。
fn scene(desk: &mut Desk, request: SceneRequest) -> Result<(), MethodError> {
    let (reply, answer) = sync_channel(1);
    desk.handle(Work::Scene { request, reply });
    answer.try_recv().unwrap()
}

/// 假核心：订阅 `missing` 回没有这个会话，取消订阅回 `{}`。
fn live_rig() -> (FakeCore, miyu_ext::Core) {
    let (core, client, _) = rig();
    core.answer("subscribe", |params| {
        if params["session"] == "missing" {
            Err(json!({"code": -32010, "message": "no", "data": {"reason": "session_not_found"}}))
        } else {
            Ok(json!({"persona": "host"}))
        }
    });
    core.answer("unsubscribe", |_| Ok(json!({})));
    (core, client)
}

/// 调用里某个方法的参数。
fn params(core: &FakeCore, method: &str) -> Vec<Value> {
    calls(core)
        .into_iter()
        .filter(|(name, _)| name == method)
        .map(|(_, params)| params)
        .collect()
}

#[test]
fn a_refused_subscription_does_not_switch_and_a_scene_takes_its_own_identities() {
    let (core, client) = live_rig();
    let (mut desk, shared, _) = desk(&client);
    desk.handle(Work::Open);
    let refused = scene(&mut desk, request(true, "missing", "fake-live")).unwrap_err();
    assert_eq!(refused.code.as_deref(), Some("session_not_found"));
    assert!(shared.scene.lock().unwrap().is_none());
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("s1"));
    scene(&mut desk, request(true, "live-1", "fake-live")).unwrap();
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("live-1"));
    assert_eq!(shared.persona.lock().unwrap().as_deref(), Some("host"));
    assert_eq!(
        params(&core, "unsubscribe"),
        [json!({"stream": "events", "session": "s1"})]
    );
    let notes = params(&core, "session.note");
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[1]["session"], "live-1");
    assert_eq!(notes[1]["facts"], notes[0]["facts"]);
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "大家好。"),
    });
    desk.handle(Work::Record {
        id: "L2".to_string(),
        line: line("#2", "你好。"),
    });
    desk.handle(Work::Start(start(1, Reason::Addressed, &["L1"])));
    let sent: Vec<(Value, Value)> = params(&core, "session.send")
        .iter()
        .map(|params| (params["session"].clone(), params["as"]["external"].clone()))
        .collect();
    assert_eq!(
        sent,
        [
            (json!("live-1"), json!("live:owner")),
            (json!("live-1"), json!("live:#2")),
        ]
    );
    assert_eq!(
        params(&core, "session.respond"),
        // 施工 LV-12：主人（阿青）确定地对它说的那一行，带 `direct`。
        [
            json!({"session": "live-1", "to": [10], "tail": "<turn-note>阿青 just spoke to you.</turn-note>", "direct": true})
        ]
    );
}

/// 别的包来是 `busy`，关也关不了；打开的那个包换会话、关掉。说明在每个会话里只记一次；关掉以后回到自己的会话。
#[test]
fn only_the_opener_changes_or_closes_the_scene() {
    let (core, client) = live_rig();
    let (mut desk, shared, _) = desk(&client);
    desk.handle(Work::Open);
    scene(&mut desk, request(true, "live-1", "fake-live")).unwrap();
    let busy = scene(&mut desk, request(true, "live-2", "other")).unwrap_err();
    assert_eq!(busy.code.as_deref(), Some("busy"));
    let busy = scene(&mut desk, request(false, "", "other")).unwrap_err();
    assert_eq!(busy.code.as_deref(), Some("busy"));
    scene(&mut desk, request(true, "live-2", "fake-live")).unwrap();
    scene(&mut desk, request(true, "live-1", "fake-live")).unwrap();
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("live-1"));
    let noted: Vec<Value> = params(&core, "session.note")
        .iter()
        .map(|params| params["session"].clone())
        .collect();
    assert_eq!(noted, [json!("s1"), json!("live-1"), json!("live-2")]);
    scene(&mut desk, request(false, "", "fake-live")).unwrap();
    assert!(shared.scene.lock().unwrap().is_none());
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("s2"));
    let unsubscribed: Vec<Value> = params(&core, "unsubscribe")
        .iter()
        .map(|params| params["session"].clone())
        .collect();
    assert_eq!(
        unsubscribed,
        [
            json!("s1"),
            json!("live-1"),
            json!("live-2"),
            json!("live-1")
        ]
    );
    assert_eq!(scene(&mut desk, request(false, "", "fake-live")), Ok(()));
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "回来了。"),
    });
    let last = params(&core, "session.send").pop().unwrap();
    assert_eq!(
        (&last["session"], &last["as"]["external"]),
        (&json!("s2"), &json!("talk:owner"))
    );
}

/// 文字的行：行号直接对上交进来的序号，不再记一遍；文字一交来就开轮（施工 LV-43），带「只回这几条」和「文字来了」；场控为它
/// 开的轮不再开轮（绑上写好的那一段）；补上名字回的是回过的那一条，只作为事实。
#[test]
fn text_lines_map_to_their_numbers_and_thanks_go_in_as_a_fact() {
    let (core, client) = live_rig();
    let (mut desk, shared, _) = desk(&client);
    desk.handle(Work::Open);
    scene(&mut desk, request(true, "live-1", "fake-live")).unwrap();
    post(&mut desk, &shared, 40, Class::Paid);
    // 这一件的那一轮跑完了（主线空了），场控才为它开轮、之后开补谢。
    push(
        &mut desk,
        &shared,
        "live-1",
        json!({"kind": "turn.started", "seq": 50, "turn": 50, "body": {"triggers": [40]}}),
    );
    push(
        &mut desk,
        &shared,
        "live-1",
        json!({"kind": "turn.ended", "seq": 60, "turn": 50, "body": {"reason": "completed"}}),
    );
    desk.handle(Work::Start(start(1, Reason::Paid, &["T40"])));
    desk.handle(Work::Start(start(2, Reason::Thanks, &["T40"])));
    assert!(params(&core, "session.send").is_empty());
    assert_eq!(
        params(&core, "session.respond"),
        [
            json!({"session": "live-1", "to": [40],
                   "facts": [{"kind": "another-line", "text":
                   "<another-line>You are replying to msg=m40 only. Other messages are handled separately.</another-line>"}]}),
            json!({"session": "live-1", "facts": [{"kind": "voice",
                   "text": "<turn-note>Your last reply did not say the name of the sender of a gift or paid message: 样本观众.</turn-note>"}]}),
        ]
    );
}

/// 换场景时旧会话里在跑的一轮当场打断（施工 LV-43：换场景收掉以前的活），以后才到的打断、没说出来不再记（旧会话的「没说出来」
/// 不记，LV-37 决定第 5 条）；回的行都在旧会话里的轮不开始。
#[test]
fn a_switch_stops_the_old_round_and_late_news_about_it_is_dropped() {
    let (core, client) = live_rig();
    let (mut desk, _, thoughts) = desk(&client);
    desk.handle(Work::Open);
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "讲个故事。"),
    });
    desk.handle(Work::Start(start(1, Reason::Addressed, &["L1"])));
    scene(&mut desk, request(true, "live-1", "fake-live")).unwrap();
    desk.handle(Work::Interrupt {
        round: 1,
        heard: Heard::default(),
    });
    desk.handle(Work::Unsaid {
        round: 1,
        texts: vec!["从前。".to_string()],
    });
    desk.handle(Work::Start(start(2, Reason::Addressed, &["L1"])));
    assert_eq!(
        params(&core, "session.interrupt"),
        [json!({"session": "s1", "queued": "keep"})]
    );
    let notes: Vec<Value> = params(&core, "session.note")
        .iter()
        .map(|params| params["session"].clone())
        .collect();
    assert_eq!(
        notes,
        [json!("s1"), json!("live-1")],
        "只有两个会话头一回的说明"
    );
    assert_eq!(params(&core, "session.respond").len(), 1);
    assert_eq!(
        *thoughts.lock().unwrap(),
        [Thought::Direct { round: 1 }, Thought::Ended { round: 2 }]
    );
}

/// 场景里的会话被删了：回到自己的会话，这一句不重发。
#[test]
fn a_deleted_scene_session_falls_back_to_the_own_one() {
    let (core, client) = live_rig();
    let (mut desk, shared, _) = desk(&client);
    desk.handle(Work::Open);
    scene(&mut desk, request(true, "live-1", "fake-live")).unwrap();
    core.answer("session.send", |params| {
        if params["session"] == "live-1" {
            Err(json!({"code": -32010, "message": "gone", "data": {"reason": "session_not_found"}}))
        } else {
            Ok(json!({"events": [70]}))
        }
    });
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "还在吗？"),
    });
    assert!(shared.scene.lock().unwrap().is_none());
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("s2"));
    let sent: Vec<Value> = params(&core, "session.send")
        .iter()
        .map(|params| params["session"].clone())
        .collect();
    assert_eq!(sent, [json!("live-1")]);
}

/// 施工 LV-14：场景只记禁词的个数（空的、只有空白的不算）；场景里的会话没了，禁词跟着作废。
#[test]
fn a_scene_keeps_only_the_banned_count_and_a_lost_scene_voids_it() {
    let (core, client) = live_rig();
    let (mut desk, shared, _) = desk(&client);
    let voided = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let count = std::sync::Arc::clone(&voided);
    let _ = shared.unban.set(Box::new(move || {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }));
    desk.handle(Work::Open);
    let mut banned = request(true, "live-1", "fake-live");
    banned.banned = vec![
        " 坏词 ".to_string(),
        "  ".to_string(),
        String::new(),
        "Bad".to_string(),
    ];
    scene(&mut desk, banned).unwrap();
    assert_eq!(
        shared
            .scene
            .lock()
            .unwrap()
            .as_ref()
            .map(|scene| scene.banned),
        Some(2)
    );
    core.answer("session.send", |_| {
        Err(json!({"code": -32010, "message": "gone", "data": {"reason": "session_not_found"}}))
    });
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "还在吗？"),
    });
    assert!(shared.scene.lock().unwrap().is_none());
    assert_eq!(voided.load(std::sync::atomic::Ordering::SeqCst), 1);
}

/// 施工 LV-81：场景里在写的回答知道一条只念头一段（写完一条告诉引擎从头看）；关掉、场景里的会话没了以后不再这样。
#[test]
fn the_writing_side_follows_the_scene_too() {
    let next = |close: Option<bool>| {
        let (_core, client) = live_rig();
        let (mut desk, shared, thoughts) = desk(&client);
        desk.handle(Work::Open);
        scene(&mut desk, request(true, "live-1", "fake-live")).unwrap();
        match close {
            Some(true) => scene(&mut desk, request(false, "", "fake-live")).unwrap(),
            Some(false) => desk.lost_scene(),
            None => {}
        }
        let session = shared.session.lock().unwrap().clone().unwrap();
        desk.handle(Work::Start(start(1, Reason::Silence, &[])));
        for event in [
            json!({"kind": "turn.started", "seq": 99, "turn": 99, "body": {"trigger": 98}}),
            json!({"kind": "message.assistant", "turn": 99, "body": {"seen": 0, "blocks": []}}),
        ] {
            super::push(&mut desk, &shared, &session, event);
        }
        let got = thoughts.lock().unwrap().clone();
        assert!(got.contains(&Thought::Started { round: 1 }), "{got:?}");
        got.contains(&Thought::Next { round: 1 })
    };
    assert!(next(None));
    assert!(!next(Some(true)));
    assert!(!next(Some(false)));
}
