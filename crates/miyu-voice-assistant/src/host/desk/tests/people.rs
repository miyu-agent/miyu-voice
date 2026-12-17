//! 施工 LV-33 丁：新造会话时跟着「回答是念出来的」记认识的人那一句（kind `people`）；没有要列的人时只记那一句。场景会话头一回
//! 也一样。几个主人都记成主人的身份。

use serde_json::{Value, json};

use super::{calls, desk, line, rig};
use crate::host::desk::Work;

fn notes(core: &miyu_ext::FakeCore) -> Vec<Value> {
    calls(core)
        .into_iter()
        .filter(|(method, _)| method == "session.note")
        .map(|(_, params)| params["facts"].clone())
        .collect()
}

#[test]
fn a_new_session_gets_the_people_sentence_after_the_intro() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = desk(&client);
    let sentence = "Some of the people here have their voices enrolled, with a note about each: 小林 (owner): 主播本人";
    *shared.people.lock().unwrap() = Some(sentence.to_string());
    desk.handle(Work::Open);
    let facts = &notes(&core)[0];
    assert_eq!(facts[0]["kind"], "voice");
    // 施工 LV-55：带 `keep`（核心 KF-1 起压缩、清空以后自己补回来）。
    assert_eq!(
        facts[1],
        json!({"kind": "people", "text": sentence, "keep": true})
    );
    assert_eq!(facts.as_array().map(Vec::len), Some(2));
}

#[test]
fn without_people_to_list_only_the_intro_is_noted() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    let facts = &notes(&core)[0];
    assert_eq!(facts.as_array().map(Vec::len), Some(1));
    assert_eq!(facts[0]["kind"], "voice");
}

#[test]
fn every_owner_speaks_as_the_owner() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = desk(&client);
    *shared.owners.lock().unwrap() = vec!["阿青".to_string(), "小林".to_string()];
    desk.handle(Work::Open);
    for (id, speaker) in [("L1", "阿青"), ("L2", "小林"), ("L3", "老王")] {
        desk.handle(Work::Record {
            id: id.to_string(),
            line: line(speaker, "你好。"),
        });
    }
    let senders: Vec<Value> = calls(&core)
        .into_iter()
        .filter(|(method, _)| method == "session.send")
        .map(|(_, params)| params["as"]["external"].clone())
        .collect();
    assert_eq!(
        senders,
        [json!("talk:owner"), json!("talk:owner"), json!("talk:老王")]
    );
}
