//! 施工 LV-55：语音助手的场所（主人私聊 `voice:local`）：开会话照私聊开、带人格和预设；换人格、预设另开新会话、旧的退订；听到的
//! 每一句都照主人记；会话被删了重开、这一句重发（原来语音助手的 VO-44、VO-54 那几条）；记不进去的告诉语音助手。

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::{Desk, Shared, Work, calls, line, rig};
use crate::host::desk::Hitch;
use crate::host::home::Home;
use crate::host::journal::Journal;

/// 语音助手的场所。
fn voice_home() -> Home {
    Home {
        venue: "voice:local".to_string(),
        owner: "voice:owner".to_string(),
        platform: "voice".to_string(),
        private: true,
        spoken: Some("Spoken.".to_string()),
        silent_plugin: "voice-assistant-silent".to_string(),
        plugins: vec!["voice-assistant".to_string()],
    }
}

fn voice_desk(core: &miyu_ext::Core, persona: &str) -> (Desk, Arc<Shared>) {
    let shared = Arc::new(Shared {
        home: voice_home(),
        ..Shared::default()
    });
    *shared.owners.lock().unwrap() = vec!["阿青".to_string()];
    let desk = Desk::new(
        core.clone(),
        Arc::clone(&shared),
        Arc::new(Journal::new(None)),
        persona.to_string(),
        String::new(),
    );
    (desk, shared)
}

fn sent(core: &miyu_ext::FakeCore, method: &str) -> Vec<Value> {
    calls(core)
        .into_iter()
        .filter(|(name, _)| name == method)
        .map(|(_, params)| params)
        .collect()
}

#[test]
fn the_voice_home_opens_the_owners_chat_and_switches_persona_with_a_fresh_session() {
    let (core, client, _) = rig();
    let (mut desk, _) = voice_desk(&client, "coder");
    desk.handle(Work::Open);
    let opened = sent(&core, "venue.session");
    assert_eq!(
        opened[0],
        json!({"venue": "voice:local", "kind": "private", "peer": "voice:owner", "images": false,
               "persona": "coder"})
    );
    assert_eq!(
        sent(&core, "venue.plugins")[0],
        json!({"venue": "voice:local", "on": ["voice-assistant"]})
    );
    // 新造的：只记「念出来的」那一句。
    assert_eq!(
        sent(&core, "session.note")[0]["facts"],
        json!([{"kind": "voice", "text": "Spoken.", "keep": true}])
    );
    desk.handle(Work::Choose {
        persona: "teacher".to_string(),
        preset: "full".to_string(),
        fresh: true,
    });
    let opened = sent(&core, "venue.session");
    assert_eq!(opened[1]["persona"], "teacher");
    assert_eq!(opened[1]["preset"], "full");
    assert_eq!(opened[1]["fresh"], true);
    assert_eq!(sent(&core, "unsubscribe")[0]["session"], "s1");
    // 不另开的只记下，下次开会话时照它。
    desk.handle(Work::Choose {
        persona: "p3".to_string(),
        preset: String::new(),
        fresh: false,
    });
    assert_eq!(sent(&core, "venue.session").len(), 2);
}

#[test]
fn everyone_heard_in_the_owners_chat_is_recorded_as_the_owner_and_a_lost_session_is_reopened() {
    let (core, client, _) = rig();
    let (mut desk, _) = voice_desk(&client, "");
    desk.handle(Work::Open);
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("#2", "今天天气怎么样"),
    });
    let sends = sent(&core, "session.send");
    assert_eq!(sends[0]["as"], json!({"external": "voice:owner"}));
    assert_eq!(sends[0]["session"], "s1");
    // 主人在网页里把语音会话删了：重开一个，这一句重发过去。
    core.answer("session.send", |params| {
        if params["session"] == "s1" {
            Err(json!({"code": -32010, "message": "gone", "data": {"reason": "session_not_found"}}))
        } else {
            Ok(json!({"events": [30]}))
        }
    });
    desk.handle(Work::Record {
        id: "L2".to_string(),
        line: line("阿青", "现在几点"),
    });
    let sends = sent(&core, "session.send");
    let sessions: Vec<&Value> = sends.iter().map(|params| &params["session"]).collect();
    assert_eq!(sessions[1..], [&json!("s1"), &json!("s2")]);
    assert_eq!(sends[2]["text"], "现在几点");
    assert_eq!(sent(&core, "venue.session").len(), 2);
}

#[test]
fn a_sentence_that_cannot_be_recorded_is_told_to_the_assistant() {
    let (core, client, _) = rig();
    let (mut desk, shared) = voice_desk(&client, "");
    let told = Arc::new(Mutex::new(Vec::new()));
    let keep = Arc::clone(&told);
    let _ = shared.hitch.set(Box::new(move |hitch| {
        if let Hitch::Sending(error) = hitch {
            keep.lock().unwrap().push(error.reason.unwrap_or_default());
        }
    }));
    desk.handle(Work::Open);
    core.answer("session.send", |_| {
        Err(json!({"code": -32010, "message": "no", "data": {"reason": "needs_approval"}}))
    });
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("阿青", "在吗"),
    });
    assert_eq!(*told.lock().unwrap(), ["needs_approval"]);
    assert_eq!(
        sent(&core, "venue.session").len(),
        1,
        "other refusals never reopen"
    );
}

/// 施工 LV-55：主人私聊里对它说的那一轮不带「谁对你说了话」那一句（私聊只有主人；原来的语音助手也不写）。
#[test]
fn an_addressed_round_in_the_owners_chat_has_no_tail() {
    let (core, client, _) = rig();
    let (mut desk, _) = voice_desk(&client, "");
    desk.handle(Work::Open);
    desk.handle(Work::Record {
        id: "L1".to_string(),
        line: line("#1", "现在几点"),
    });
    desk.handle(Work::Start(super::start(
        1,
        voice_floor::Reason::Addressed,
        &["L1"],
    )));
    let responds = sent(&core, "session.respond");
    assert_eq!(responds.len(), 1);
    assert!(responds[0].get("tail").is_none(), "{}", responds[0]);
}
