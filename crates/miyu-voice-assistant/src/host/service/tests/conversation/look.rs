//! 施工 LV-79：`conversation.scene` 的 `look`。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::{call, rig, scene_params};
use crate::host::desk::Work;

/// `look` 是布尔：别的回 `bad_params`，场景不开；写了的交给切场景的那一头，没写的、关掉的是假。
#[test]
fn look_is_checked_and_handed_with_the_scene() {
    let rig = rig();
    let work = rig.work;
    let looks = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&looks);
    let desk = std::thread::spawn(move || {
        while let Ok(next) = work.recv_timeout(Duration::from_secs(3)) {
            if let Work::Scene { request, reply } = next {
                seen.lock().unwrap().push(request.look);
                reply.try_send(Ok(())).unwrap();
            }
        }
    });
    let open = |look: Option<Value>| {
        let mut params = scene_params();
        if let Some(look) = look {
            params["look"] = look;
        }
        call(&rig.core, "conversation.scene", &params, Some("fake-live"))
    };
    for bad in [json!(1), json!("true"), json!({})] {
        let refused = open(Some(bad.clone()));
        assert_eq!(
            refused["error"]["data"]["reason"], "bad_params",
            "{bad}: {refused}"
        );
    }
    open(Some(json!(true)));
    open(Some(json!(false)));
    open(None);
    let off = json!({"on": false, "look": true});
    call(&rig.core, "conversation.scene", &off, Some("fake-live"));
    desk.join().unwrap();
    assert_eq!(*looks.lock().unwrap(), [true, false, false, false]);
}
