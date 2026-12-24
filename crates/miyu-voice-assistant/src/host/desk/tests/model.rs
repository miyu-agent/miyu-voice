//! 施工 LV-65：语音助手自己的会话什么时候照设置设对话模型（发什么、不可用时怎么退回在 `host/model/tests.rs`）：开会话、另开、
//! 删了重开的时候，设置改了的时候；直播包交来的会话从来不设。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::sync_channel;

use serde_json::{Value, json};

use super::{Desk, Shared, Work, line};
use crate::host::desk::SceneRequest;
use crate::host::home::Home;
use crate::host::journal::Journal;
use crate::host::model::tests::{Rig, refusal};

/// 假核心答得了开会话要的那几样：`venue.session` 交 `s1`；`fresh` 的、`s1` 删了以后的（见 [`delete_s1`]）另造 `s2`、`s3`……
fn rig(created: bool) -> Rig {
    let rig = Rig::new();
    sessions(&rig, created);
    for method in ["venue.plugins", "unsubscribe"] {
        rig.core.answer(method, |_| Ok(json!({})));
    }
    rig.core
        .answer("subscribe", |_| Ok(json!({"persona": "teacher"})));
    rig.core
        .answer("session.note", |_| Ok(json!({"events": [1]})));
    rig.core
        .answer("session.send", |_| Ok(json!({"events": [10]})));
    rig
}

fn sessions(rig: &Rig, created: bool) {
    let next = AtomicU64::new(2);
    rig.core.answer("venue.session", move |params| {
        if params["fresh"] == true {
            let n = next.fetch_add(1, Ordering::SeqCst);
            return Ok(json!({"session": format!("s{n}"), "created": true}));
        }
        Ok(json!({"session": "s1", "created": created}))
    });
}

/// 重新起来一次的包：同一个核心、同一个状态目录。
fn desk(rig: &Rig) -> (Desk, Arc<Shared>) {
    let shared = Arc::new(Shared {
        home: Home {
            venue: "voice:local".to_string(),
            owner: "voice:owner".to_string(),
            platform: "voice".to_string(),
            private: true,
            ..Home::group()
        },
        model: rig.model(),
        ..Shared::default()
    });
    let desk = Desk::new(
        rig.client.clone(),
        Arc::clone(&shared),
        Arc::new(Journal::new(None)),
        String::new(),
        String::new(),
    );
    (desk, shared)
}

fn scene(desk: &mut Desk, session: Option<&str>) {
    let request = SceneRequest {
        on: session.is_some(),
        venue: "live:test".to_string(),
        session: session.unwrap_or_default().to_string(),
        owner: "live:owner".to_string(),
        notify: None,
        from: Some("live".to_string()),
        banned: Vec::new(),
        look: false,
    };
    let (reply, answer) = sync_channel(1);
    desk.handle(Work::Scene { request, reply });
    assert_eq!(answer.try_recv().unwrap(), Ok(()));
}

fn set(session: &str, model: Value) -> (String, Value) {
    (session.to_string(), model)
}

/// 新造的会话：`venue.session` 之后马上设，在记说明、订阅（交给别人用）之前。
#[test]
fn a_new_session_is_set_before_anything_uses_it() {
    let rig = rig(true);
    let (mut desk, shared) = desk(&rig);
    desk.handle(Work::Open);
    let methods: Vec<String> = rig
        .core
        .received()
        .iter()
        .filter_map(|line| line["method"].as_str().map(str::to_string))
        .collect();
    let at = |method: &str| methods.iter().position(|one| one == method).unwrap();
    assert_eq!(at("session.configure"), at("venue.session") + 1);
    assert!(at("session.configure") < at("session.note"));
    assert!(at("session.configure") < at("subscribe"));
    assert_eq!(rig.set(), [set("s1", Value::Null)]);
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("s1"));
}

/// 装上这一版以前就有的会话：头一次打开时改成跟随默认，之后重新起来多少次都不再设。
#[test]
fn an_existing_session_starts_following_the_default_once() {
    let rig = rig(false);
    for _ in 0..3 {
        let (mut desk, _) = desk(&rig);
        desk.handle(Work::Open);
    }
    assert_eq!(rig.set(), [set("s1", Value::Null)]);
}

/// 开着的时候改设置：当场设一次，不另开会话；清掉的回到 `null`。
#[test]
fn a_change_while_open_is_set_at_once_in_the_same_session() {
    let rig = rig(false);
    let (mut desk, shared) = desk(&rig);
    // 会话还没开成的时候推来的不发，开的时候照设置。
    rig.choose(&json!("a/small"));
    desk.handle(Work::Model);
    assert!(rig.set().is_empty());
    desk.handle(Work::Open);
    rig.choose(&json!("b/large"));
    desk.handle(Work::Model);
    rig.choose(&Value::Null);
    desk.handle(Work::Model);
    assert_eq!(
        rig.set(),
        [
            set("s1", json!("a/small")),
            set("s1", json!("b/large")),
            set("s1", Value::Null)
        ]
    );
    assert_eq!(rig.received("venue.session").len(), 1);
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("s1"));
}

/// 换了人格另开的、删了以后重开的都是新会话：照设置设。
#[test]
fn fresh_and_reopened_sessions_are_set_too() {
    let rig = rig(false);
    let (mut desk, shared) = desk(&rig);
    rig.choose(&json!("b/large"));
    desk.handle(Work::Open);
    desk.handle(Work::Choose {
        persona: "teacher".to_string(),
        preset: String::new(),
        fresh: true,
    });
    assert_eq!(rig.set()[1..], [set("s2", json!("b/large"))]);
    // 人把 `s2` 删了：记一句的时候发现，重开一个。
    rig.core.answer("venue.session", |_| {
        Ok(json!({"session": "s9", "created": true}))
    });
    rig.core.answer("session.send", |params| {
        if params["session"] == "s2" {
            Err(refusal("session_not_found"))
        } else {
            Ok(json!({"events": [30]}))
        }
    });
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "现在几点"),
    });
    assert_eq!(rig.set()[2..], [set("s9", json!("b/large"))]);
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("s9"));
}

/// 改设置的时候才发现会话没有了：重开一个，照新的设。
#[test]
fn a_change_that_finds_the_session_gone_reopens_it() {
    let rig = rig(false);
    let (mut desk, shared) = desk(&rig);
    desk.handle(Work::Open);
    rig.core.answer("venue.session", |_| {
        Ok(json!({"session": "s9", "created": true}))
    });
    rig.core.answer("session.configure", |params| {
        if params["session"] == "s1" {
            Err(refusal("session_not_found"))
        } else {
            Ok(json!({}))
        }
    });
    rig.choose(&json!("b/large"));
    desk.handle(Work::Model);
    assert_eq!(
        rig.set()[1..],
        [set("s1", json!("b/large")), set("s9", json!("b/large"))]
    );
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("s9"));
}

/// 直播包交来的会话归直播包管：切过去、在里面改设置都不设它的模型；回到自己的会话时补上改了的，没改的不再设。
#[test]
fn the_scene_session_is_never_set() {
    let rig = rig(false);
    let (mut desk, shared) = desk(&rig);
    desk.handle(Work::Open);
    scene(&mut desk, Some("live-1"));
    rig.choose(&json!("b/large"));
    desk.handle(Work::Model);
    assert_eq!(rig.set(), [set("s1", Value::Null)]);
    assert_eq!(shared.session.lock().unwrap().as_deref(), Some("live-1"));
    scene(&mut desk, None);
    assert_eq!(rig.set()[1..], [set("s1", json!("b/large"))]);
    scene(&mut desk, Some("live-1"));
    scene(&mut desk, None);
    assert_eq!(rig.set().len(), 2);
    assert!(rig.set().iter().all(|(session, _)| session == "s1"));
}

/// 模型没有设上（被拒、不可用、查不成）：会话照开、照记。
#[test]
fn the_session_opens_whatever_happens_to_the_model() {
    for reason in ["needs_approval", "unknown_model", "session_not_found"] {
        let rig = rig(true);
        rig.core
            .answer("session.configure", move |_| Err(refusal(reason)));
        rig.choose(&json!("b/large"));
        let (mut desk, shared) = desk(&rig);
        desk.handle(Work::Open);
        assert_eq!(shared.session.lock().unwrap().as_deref(), Some("s1"));
        desk.handle(Work::Record {
            id: "L1".to_string(),
            line: line("阿青", "你好"),
        });
        assert_eq!(rig.received("session.send").len(), 1, "{reason}");
    }
}

/// 选的模型的供应商删了，照它对过的会话：重新起来以后先开好会话，再看，再改成跟随默认。
#[test]
fn a_deleted_choice_is_noticed_after_the_session_is_open() {
    let rig = rig(false);
    rig.choose(&json!("b/large"));
    desk(&rig).0.handle(Work::Open);
    rig.remove("b");
    let before = rig.core.received().len();
    let (mut desk, shared) = desk(&rig);
    desk.handle(Work::Open);
    let after: Vec<String> = rig.core.received()[before..]
        .iter()
        .filter_map(|line| line["method"].as_str().map(str::to_string))
        .collect();
    assert_eq!(
        after,
        [
            "venue.plugins",
            "venue.session",
            "subscribe",
            "model.list",
            "session.configure"
        ]
    );
    assert_eq!(rig.set().last(), Some(&set("s1", Value::Null)));
    assert!(shared.model.unavailable(&rig.client));
}
