//! 施工 LV-43：`conversation.write` 的 `msg`、`external`、`busy`，`conversation.status` 的 `units`、`writing`。施工 LV-70：
//! 交来的先等着，场控请了才写；主播自己打的字（`external` 是场景的 `owner`）一到就写。

use std::time::Duration;

use serde_json::json;

use super::{call, rig};
use crate::host::desk::{Scene, Work};
use crate::host::writing::{Do, In};

/// 引擎起来了、场景（会话 `s9`，主人 `live:owner`）开着的一套。
fn in_scene() -> super::Rig {
    let rig = rig();
    *rig.service.shared.scene.lock().unwrap() = Some(Scene {
        venue: "live:test".to_string(),
        session: "s9".to_string(),
        owner: "live:owner".to_string(),
        notify: None,
        from: Some("fake-live".to_string()),
        banned: 0,
    });
    rig.service.shared.input(
        0,
        In::Switch {
            main: Some("s9".to_string()),
        },
    );
    rig
}

fn write(seq: u64, kind: &str) -> serde_json::Value {
    json!({"seq": seq, "from": "样本观众", "text": "加油", "kind": kind,
           "msg": format!("m{seq}"), "external": format!("live:u{seq}")})
}

/// 施工 LV-43：`write` 认 `msg`、`external`（写错的 `bad_params`），交给在写的回答。施工 LV-70：交来不写，场控请了才开轮
/// （带平台编号；原来主线空着当场开轮）。没播完的到 3 个（施工 LV-47 从 8 改的）普通的、点名的回 `busy`、不建，付费的、主播
/// 自己的照收；等着的点名的算，普通的不算（施工 LV-70）。`status` 报 `units`、`writing`（只有主线，最多 1）。
#[test]
fn a_write_waits_to_be_asked_for_and_too_many_unfinished_is_busy() {
    let rig = in_scene();
    for bad in [
        json!(""),
        json!(3),
        json!("a\u{0}b"),
        json!("x".repeat(129)),
    ] {
        let mut params = write(39, "plain");
        params["msg"] = bad.clone();
        let refused = call(&rig.core, "conversation.write", &params, Some("fake-live"));
        assert_eq!(
            refused["error"]["data"]["reason"], "bad_params",
            "{bad}: {refused}"
        );
        let mut params = write(39, "plain");
        params["external"] = bad.clone();
        let refused = call(&rig.core, "conversation.write", &params, Some("fake-live"));
        assert_eq!(
            refused["error"]["data"]["reason"], "bad_params",
            "{bad}: {refused}"
        );
    }
    assert_eq!(
        call(
            &rig.core,
            "conversation.write",
            &write(40, "plain"),
            Some("fake-live")
        ),
        json!({})
    );
    let booked = rig.work.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(matches!(booked, Work::Text { seq: 40, .. }), "{booked:?}");
    assert!(rig.work.try_recv().is_err(), "没请以前不写");
    let counts = || {
        let status = call(&rig.core, "conversation.status", &json!({}), None);
        (status["units"].clone(), status["writing"].clone())
    };
    assert_eq!(counts(), (json!(0), json!(0)));
    let todos = rig.service.shared.input(
        crate::host::desk::now_ms(),
        In::Invite {
            ids: vec!["T40".to_string()],
        },
    );
    assert!(
        matches!(&todos[..], [Do::Respond { session, to, msgs, direct: false, .. }]
            if session == "s9" && *to == [40] && *msgs == ["m40".to_string()]),
        "{todos:?}"
    );
    let send = |params: serde_json::Value| {
        call(&rig.core, "conversation.write", &params, Some("fake-live"))
    };
    for (seq, kind) in [(41, "plain"), (42, "plain"), (43, "named"), (44, "named")] {
        assert_eq!(send(write(seq, kind)), json!({}), "{seq}");
    }
    assert_eq!(
        counts(),
        (json!(3), json!(1)),
        "一条在写，两条点名的等着；两条普通的等着的不算"
    );
    // 施工 LV-47：上限从 8 改成 3，再来的就回 `busy`。
    for kind in ["named", "plain"] {
        let busy = send(write(45, kind));
        assert_eq!(busy["error"]["data"]["reason"], "busy", "{busy}");
    }
    assert_eq!(send(write(49, "paid")), json!({}));
    let mut own = write(50, "plain");
    own["external"] = json!("live:owner");
    assert_eq!(send(own), json!({}), "主播自己的照收");
}

/// 施工 LV-70 戊：主播自己在直播间里打的字：不等场控请，当场开轮，`direct`；引擎那一头是「主人」的单位，报好就开，不等静
/// 够。付费的照付费的算。
#[test]
fn the_owners_own_message_is_written_at_once_as_said_by_the_owner() {
    let rig = in_scene();
    let mut own = write(40, "plain");
    own["external"] = json!("live:owner");
    assert_eq!(
        call(&rig.core, "conversation.write", &own, Some("fake-live")),
        json!({})
    );
    let booked = rig.work.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(
        matches!(
            booked,
            Work::Text {
                seq: 40,
                owner: true,
                ..
            }
        ),
        "{booked:?}"
    );
    let respond = rig.work.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(
        matches!(&respond, Work::Core(Do::Respond { to, direct: true, .. }) if *to == [40]),
        "{respond:?}"
    );
    rig.service.handle().unwrap().ready("T40");
    let mut got = Vec::new();
    for _ in 0..100 {
        got = rig.starts.lock().unwrap().clone();
        if !got.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(got.len(), 1);
    assert_eq!(
        (got[0].reason, got[0].lines.clone()),
        (voice_floor::Reason::Owner, vec!["T40".to_string()])
    );

    let mut paid = write(41, "paid");
    paid["external"] = json!("live:owner");
    assert_eq!(
        call(&rig.core, "conversation.write", &paid, Some("fake-live")),
        json!({})
    );
    let booked = rig.work.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(matches!(booked, Work::Text { seq: 41, .. }), "{booked:?}");
    assert!(rig.work.try_recv().is_err(), "付费的等场控请");
}
