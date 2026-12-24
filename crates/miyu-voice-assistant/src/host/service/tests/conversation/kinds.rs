//! `conversation.write` 的几种、`msg`、`external`（施工 LV-43、LV-91）：多少都收，不再回 `busy`。

use std::time::Duration;

use serde_json::{Value, json};
use voice_engine::Entry;
use voice_turn::Event;

use super::super::wait;
use super::{Rig, call, rig};
use crate::host::desk::{SPOKEN, Scene, Text, Work};
use crate::host::words::since::Kind;

/// 引擎起来了、场景（会话 `s9`，主人 `live:owner`）开着的一套。
fn in_scene() -> Rig {
    let rig = rig();
    *rig.service.shared.scene.lock().unwrap() = Some(Scene {
        venue: "live:test".to_string(),
        session: "s9".to_string(),
        owner: "live:owner".to_string(),
        notify: None,
        from: Some("fake-live".to_string()),
        banned: 0,
    });
    rig
}

fn write(seq: u64, kind: &str) -> Value {
    json!({"seq": seq, "from": "样本观众", "text": "加油", "kind": kind,
           "msg": format!("m{seq}"), "external": format!("live:u{seq}")})
}

fn booked(rig: &Rig) -> Text {
    match rig.work.recv_timeout(Duration::from_secs(3)).unwrap() {
        Work::Text(text) => text,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_bad_msg_external_or_seq_is_refused() {
    let rig = in_scene();
    let long = "x".repeat(129);
    let texts = [json!(""), json!(3), json!("a\u{0}b"), json!(long)];
    let ids = texts
        .iter()
        .flat_map(|bad| [("msg", bad), ("external", bad)]);
    let huge = json!(SPOKEN);
    for (field, bad) in ids.chain([("seq", &huge)]) {
        let mut params = write(39, "plain");
        params[field] = bad.clone();
        let refused = call(&rig.core, "conversation.write", &params, Some("fake-live"));
        assert_eq!(
            refused["error"]["data"]["reason"], "bad_params",
            "{field} {bad}: {refused}"
        );
    }
    assert!(rig.work.try_recv().is_err());
}

/// 弹幕、点名的、付费的、主播自己打的（`external` 是场景的 `owner`；付费的照付费的算）各是什么，都交给两头。
#[test]
fn each_kind_reaches_the_desk_and_the_engine() {
    let rig = in_scene();
    let own = |seq, kind| {
        let mut params = write(seq, kind);
        params["external"] = json!("live:owner");
        params
    };
    for (params, kind, named, owner) in [
        (write(40, "plain"), Kind::Chat, false, false),
        (write(41, "named"), Kind::Chat, true, false),
        (write(42, "paid"), Kind::Paid, false, false),
        (own(43, "plain"), Kind::Typed, false, true),
        (own(44, "paid"), Kind::Paid, false, true),
    ] {
        let answer = call(&rig.core, "conversation.write", &params, Some("fake-live"));
        assert_eq!(answer, json!({}));
        let text = booked(&rig);
        assert_eq!(
            (text.item.kind, text.item.named, text.owner),
            (kind, named, owner)
        );
        assert_eq!(text.item.msg, format!("m{}", text.seq));
        let reached = |entry: &Entry| match entry {
            Entry::Turn { event, .. } => match event {
                Event::Text { id } => kind == Kind::Chat && *id == text.seq,
                Event::Paid { id, .. } => kind == Kind::Paid && *id == text.seq,
                Event::Heard { id, owner, .. } => kind == Kind::Typed && *owner && *id == text.seq,
                _ => false,
            },
            _ => false,
        };
        assert!(
            wait(&|| rig.entries.lock().unwrap().iter().any(reached)),
            "{params}"
        );
    }
}

/// 没播完的再多也收，「让它停」以后的 30 秒里也收：要不要回由引擎定。
#[test]
fn a_write_is_never_busy() {
    let rig = in_scene();
    assert_eq!(
        call(&rig.core, "stop", &json!({}), None),
        json!({"stopped": true})
    );
    for seq in 40..140 {
        let answer = call(
            &rig.core,
            "conversation.write",
            &write(seq, "plain"),
            Some("fake-live"),
        );
        assert_eq!(answer, json!({}), "{seq}");
        assert_eq!(booked(&rig).seq, seq);
    }
}
