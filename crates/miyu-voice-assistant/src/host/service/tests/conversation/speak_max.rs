//! 施工 LV-23：`conversation.scene` 的 `speak_max_ms`、`conversation.status` 的 `speak_max_ms`。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::{call, rig, scene_params};
use crate::host::desk::Work;

/// 施工 LV-23：`speak_max_ms` 照总线约定查：`-1`、`600001`、`"5"`、`1.5` 回 `bad_params`，原来的场景不动（调核心的那一头
/// 没收到、引擎没切换、`status` 的数没变）；0 和 600000 收；施工 LV-91 起不再起作用，`status` 回同一个数；不带的、关掉
/// 以后回 0（没有闸）。
#[test]
fn speak_max_is_checked_and_only_reported() {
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
    let status = || call(core, "conversation.status", &json!({}), None)["speak_max_ms"].clone();
    let open = |ms: Option<Value>| {
        let mut params = scene_params();
        if let Some(ms) = ms {
            params["speak_max_ms"] = ms;
        }
        call(core, "conversation.scene", &params, Some("fake-live"))
    };
    assert_eq!(status(), 0);
    assert_eq!(
        open(Some(json!(5_000)))["plugins"],
        json!(["voice-assistant-silent"])
    );
    assert_eq!(status(), 5_000);
    let before = service.journal.recent();
    for bad in [json!(-1), json!(600_001), json!("5"), json!(1.5)] {
        let refused = open(Some(bad.clone()));
        assert_eq!(
            refused["error"]["data"]["reason"], "bad_params",
            "{bad}: {refused}"
        );
        assert_eq!(status(), 5_000);
    }
    assert_eq!(*scenes.lock().unwrap(), 1);
    assert_eq!(service.journal.recent(), before);
    for (ms, effective) in [
        (Some(json!(0)), 0),
        (Some(json!(600_000)), 600_000),
        (None, 0),
        (Some(json!(5_000)), 5_000),
    ] {
        open(ms);
        assert_eq!(status(), effective);
    }
    let off = call(
        core,
        "conversation.scene",
        &json!({"on": false, "speak_max_ms": 9}),
        Some("fake-live"),
    );
    assert_eq!(off, json!({}));
    assert_eq!(status(), 0);
    assert_eq!(*scenes.lock().unwrap(), 6);
    desk.join().unwrap();
}
