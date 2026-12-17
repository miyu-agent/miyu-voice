//! 施工 LV-17：`conversation.scene` 的 `plain_after_ms`、`conversation.status` 的 `plain_after_ms`。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::{call, rig, scene_params};
use crate::host::desk::Work;

/// 施工 LV-17：`plain_after_ms` 照总线约定查：`-1`、`600001`、`"12"`、`1.5` 回 `bad_params`，原来的场景不动（调核心的那一头
/// 没收到、引擎没切换、`status` 的数没变）；0 和 600000 收；带了的放在换会话里交给引擎，`status` 回同一个数；不带的、关掉
/// 以后回 4000。
#[test]
fn plain_after_is_checked_handed_with_the_switch_and_reported() {
    let rig = rig();
    let work = rig.work;
    let scenes = Arc::new(Mutex::new(0_usize));
    let seen = Arc::clone(&scenes);
    let desk = std::thread::spawn(move || {
        while let Ok(next) = work.recv_timeout(Duration::from_secs(3)) {
            if let Work::Scene { reply, .. } = next {
                *seen.lock().unwrap() += 1;
                reply.try_send(Ok(())).unwrap();
            }
        }
    });
    let core = &rig.core;
    let service = &rig.service;
    let status = || call(core, "conversation.status", &json!({}), None)["plain_after_ms"].clone();
    let last_switch = || {
        service
            .journal
            .recent()
            .into_iter()
            .rev()
            .find(|line| line.contains("Switch {"))
            .unwrap_or_default()
    };
    let open = |ms: Option<Value>| {
        let mut params = scene_params();
        if let Some(ms) = ms {
            params["plain_after_ms"] = ms;
        }
        call(core, "conversation.scene", &params, Some("fake-live"))
    };
    // 施工 LV-43：宿主的默认值是 0（原来 4000），切换时也明着交 0。
    assert_eq!(status(), 0);
    assert_eq!(
        open(Some(json!(12_000)))["plugins"],
        json!(["voice-assistant-silent"])
    );
    assert_eq!(status(), 12_000);
    assert!(last_switch().contains("Switch { plain_after: Some(12000), speak_max: None }"));
    let before = service.journal.recent();
    for bad in [json!(-1), json!(600_001), json!("12"), json!(1.5)] {
        let refused = open(Some(bad.clone()));
        assert_eq!(
            refused["error"]["data"]["reason"], "bad_params",
            "{bad}: {refused}"
        );
        assert_eq!(status(), 12_000);
    }
    assert_eq!(*scenes.lock().unwrap(), 1);
    assert_eq!(service.journal.recent(), before);
    for (ms, effective, sent) in [
        (Some(json!(0)), 0, "Some(0)"),
        (Some(json!(600_000)), 600_000, "Some(600000)"),
        (None, 0, "Some(0)"),
        (Some(json!(12_000)), 12_000, "Some(12000)"),
    ] {
        open(ms);
        assert_eq!(status(), effective);
        let switch = last_switch();
        assert!(
            switch.contains(&format!(
                "Switch {{ plain_after: {sent}, speak_max: None }}"
            )),
            "{switch}"
        );
    }
    let off = call(
        core,
        "conversation.scene",
        &json!({"on": false, "plain_after_ms": 9}),
        Some("fake-live"),
    );
    assert_eq!(off, json!({}));
    assert_eq!(status(), 0);
    assert!(last_switch().contains("Switch { plain_after: Some(0), speak_max: None }"));
    assert_eq!(*scenes.lock().unwrap(), 6);
    desk.join().unwrap();
}
