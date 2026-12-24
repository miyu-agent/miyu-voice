//! 施工 LV-70：换场景时，调核心的那一头已经换了、引擎还没换的那一会儿里交来的文字：引擎换会话时会忘掉它们，在写的回答跟着清掉、
//! 推 `dropped`（`switched`），不会一直等场控来请。

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use super::{call, rig, scene_params};
use crate::host::desk::Work;
use crate::host::writing::{Class, In, Text};

#[test]
fn a_text_that_slips_in_while_the_scene_is_switching_is_dropped() {
    let rig = rig();
    let dropped = Arc::new(Mutex::new(Vec::<Value>::new()));
    let keep = Arc::clone(&dropped);
    let _ = rig
        .service
        .shared
        .notice
        .set(Box::new(move |event| keep.lock().unwrap().push(event)));
    let (work, shared) = (rig.work, Arc::clone(&rig.service.shared));
    let desk = std::thread::spawn(move || {
        let Ok(Work::Scene { reply, .. }) = work.recv_timeout(Duration::from_secs(5)) else {
            panic!("no scene request");
        };
        let main = Some("s9".to_string());
        (*shared.session.lock().unwrap()).clone_from(&main);
        shared.input(0, In::Switch { main });
        let text = Text {
            seq: 40,
            class: Class::Named,
            msg: None,
        };
        shared.writing.lock().unwrap().text(1, text).unwrap();
        reply.try_send(Ok(())).unwrap();
        work
    });
    let answer = call(
        &rig.core,
        "conversation.scene",
        &scene_params(),
        Some("fake-live"),
    );
    assert_eq!(answer["names"], json!(["小满"]), "{answer}");
    let _work = desk.join().unwrap();
    assert_eq!(
        *dropped.lock().unwrap(),
        [json!({"kind": "dropped", "seq": 40, "why": "switched"})]
    );
    assert_eq!(rig.service.shared.writing.lock().unwrap().unfinished(), 0);
}
