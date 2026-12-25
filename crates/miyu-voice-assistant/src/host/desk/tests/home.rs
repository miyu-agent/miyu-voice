//! 施工 LV-55：语音助手的场所（主人私聊 `voice:local`）：开会话照私聊开、带人格和预设；换人格、预设另开新会话、旧的退订；听到的
//! 每一句都照主人记；会话被删了重开、这一句重发（原来语音助手的 VO-44、VO-54 那几条）；记不进去的告诉语音助手。

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::{Desk, Shared, Work, calls, line, rig};
use crate::host::desk::{Hitch, SPOKEN, TalkBrain};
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
    super::hear(&mut desk, 1, line("#2", "今天天气怎么样"));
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
    super::hear(&mut desk, 2, line("阿青", "现在几点"));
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
    super::hear(&mut desk, 1, line("阿青", "在吗"));
    assert_eq!(*told.lock().unwrap(), ["needs_approval"]);
    assert_eq!(
        sent(&core, "venue.session").len(),
        1,
        "other refusals never reopen"
    );
}

/// 唤醒词对话（施工 LV-91 第 3、11 条）：不写「当前情况」，也不写要补的名字；主人的声音确定认出来的就担保 `direct`，不用叫名字。一直
/// 在听的（有 `stay_silent`）照别处：写那一句，叫了名字或者按了键才担保。
#[test]
fn a_conversation_has_no_note_and_listening_all_the_time_has_one() {
    for always in [false, true] {
        let (core, client, _) = rig();
        let (mut desk, shared) = voice_desk(&client, "");
        if always {
            let plugins = vec!["voice-assistant-silent".to_string()];
            *shared.plugins.lock().unwrap() = Some(plugins);
        }
        assert_eq!((shared.private(), shared.talk()), (true, !always));
        desk.handle(Work::Open);
        super::hear(&mut desk, 1, line("阿青", "现在几点"));
        desk.handle(Work::Begin {
            round: 1,
            items: vec![SPOKEN + 1],
            names: vec!["云朵".to_string()],
            unheard: Vec::new(),
        });
        let respond = &sent(&core, "session.respond")[0];
        assert_eq!(respond["to"], json!([10]));
        assert_eq!(respond.get("tail").is_some(), always, "{respond}");
        assert_eq!(respond.get("direct").is_some(), !always, "{respond}");
    }
    // 谁说的都算主人：引擎那一头照它。
    let shared = Arc::new(Shared {
        home: voice_home(),
        ..Shared::default()
    });
    let (work, _queue) = std::sync::mpsc::channel();
    let brain = TalkBrain::new(work, shared);
    assert_eq!(voice_engine::Brain::owners(&brain), None);
}
