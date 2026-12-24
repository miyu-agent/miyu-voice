//! 施工 LV-81：开着场景的时候，引擎一条回答只念头一段；关掉以后多段照旧念。

use std::time::Duration;

use serde_json::json;
use voice_engine::{Entry, RoundState, Thought, Written};

use super::super::wait;
use super::{Rig, call, rig, scene_params};
use crate::host::desk::Work;
use crate::host::engine::EngineSide;

/// 开一轮（主人打的一条 `id`），写两段；交回有没有记下不念的一段。
fn second_paragraph_is_left_out(rig: &Rig, id: u64) -> bool {
    let handle = rig.service.handle().unwrap();
    let before = rig.starts.lock().unwrap().len();
    let text = "说说看".to_string();
    handle.write(Written::Owner { id, text });
    assert!(wait(&|| rig.starts.lock().unwrap().len() > before));
    let round = rig.starts.lock().unwrap()[before].0;
    let text = "好的。\n\n第二段。".to_string();
    handle.think(Thought::Text { round, text });
    handle.think(Thought::Ended { round });
    let left_out =
        |entry: &Entry| matches!(entry, Entry::Unspeakable { round: of, chars: 4 } if *of == round);
    let ended = |entry: &Entry| matches!(entry, Entry::Round { round: of, state } if *of == round && *state != RoundState::Started);
    assert!(wait(&|| rig.entries.lock().unwrap().iter().any(ended)));
    rig.entries.lock().unwrap().iter().any(left_out)
}

#[test]
fn only_a_scene_stops_at_the_first_blank_line() {
    let mut rig = rig();
    let (_, idle) = std::sync::mpsc::channel();
    let work = std::mem::replace(&mut rig.work, idle);
    let desk = std::thread::spawn(move || {
        while let Ok(next) = work.recv_timeout(Duration::from_secs(5)) {
            if let Work::Scene { reply, .. } = next {
                reply.try_send(Ok(())).unwrap();
            }
        }
    });
    let scene = |params: &serde_json::Value| {
        call(&rig.core, "conversation.scene", params, Some("fake-live"));
    };
    scene(&scene_params());
    assert!(second_paragraph_is_left_out(&rig, 40));
    scene(&json!({"on": false}));
    assert!(!second_paragraph_is_left_out(&rig, 41));
    desk.join().unwrap();
}
