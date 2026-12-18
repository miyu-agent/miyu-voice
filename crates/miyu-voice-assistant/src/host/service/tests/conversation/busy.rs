//! 施工 LV-43：`conversation.write` 的 `msg`、`external`、`busy`，`conversation.status` 的 `units`、`writing`。

use std::time::Duration;

use serde_json::json;

use super::{call, rig};
use crate::host::desk::{Scene, Work};
use crate::host::writing::{Do, In};

/// 施工 LV-43：`write` 认 `msg`、`external`（写错的 `bad_params`），交给在写的回答：主线空着当场开轮（排给调核心的那一头，带平台
/// 编号）；没播完的不付费的到 3 个（施工 LV-47 从 8 改的）回 `busy`、不建，付费的照收；`status` 报 `units`、`writing`（只有主线，
/// 最多 1）。`external` 照旧检查、收下，现在用不到（施工 LV-60）。
#[test]
fn a_write_starts_writing_at_once_and_too_many_waiting_is_busy() {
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
    let write = |seq: u64, kind: &str| {
        json!({"seq": seq, "from": "样本观众", "text": "加油", "kind": kind,
               "msg": format!("m{seq}"), "external": format!("live:u{seq}")})
    };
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
    let respond = rig.work.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(
        matches!(&respond, Work::Core(Do::Respond { session, to, msgs, .. })
            if session == "s9" && *to == [40] && *msgs == ["m40".to_string()]),
        "{respond:?}"
    );
    for seq in 41..43 {
        assert_eq!(
            call(
                &rig.core,
                "conversation.write",
                &write(seq, "plain"),
                Some("fake-live")
            ),
            json!({})
        );
        while rig.work.try_recv().is_ok() {}
    }
    let status = call(&rig.core, "conversation.status", &json!({}), None);
    assert_eq!(
        (status["units"].clone(), status["writing"].clone()),
        (json!(3), json!(1)),
        "只有主线：一条在写，两条等着（施工 LV-60）"
    );
    // 施工 LV-47：上限从 8 改成 3，第 4 条就回 `busy`。
    let busy = call(
        &rig.core,
        "conversation.write",
        &write(43, "named"),
        Some("fake-live"),
    );
    assert_eq!(busy["error"]["data"]["reason"], "busy", "{busy}");
    let paid = call(
        &rig.core,
        "conversation.write",
        &write(49, "paid"),
        Some("fake-live"),
    );
    assert_eq!(paid, json!({}));
}
