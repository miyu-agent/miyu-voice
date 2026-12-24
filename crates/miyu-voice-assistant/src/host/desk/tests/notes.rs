//! 记在会话里的说明：清空、压缩以后补上，认识的人改了换掉（施工 LV-51、LV-55）。

use serde_json::{Value, json};

use super::{notices, params, push, rig};
use crate::host::desk::{Desk, Work};

fn compacted(desk: &mut Desk, session: &str, why: &str) {
    let event = json!({"kind": "context.compacted", "seq": 90, "body": {"trigger": why}});
    push(desk, session, event);
}

/// 不认常驻事实的核心：`session.note` 带了 `keep` 的整条回 `bad_params`，不带的照收。
fn old_core_notes(core: &miyu_ext::FakeCore) {
    core.answer("session.note", |params| {
        let mut facts = params["facts"].as_array().into_iter().flatten();
        if facts.any(|fact| fact.get("keep").is_some()) {
            Err(json!({"code": -32602, "message": "bad", "data": {"reason": "bad_params"}}))
        } else {
            Ok(json!({"events": [1]}))
        }
    });
}

/// 施工 LV-51 甲：主线被清空了：照开会话时同一条路重新记语音的说明和人名，推字幕事件 `cleared`。施工 LV-55 起这是不认常驻
/// 事实的核心上的做法：头一回去掉 `keep` 再记，以后都不带。别的会话的不管。
#[test]
fn a_cleared_main_line_gets_its_notes_again_and_the_scene_hears_of_it() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    old_core_notes(&core);
    desk.handle(Work::Open);
    let notes = params(&core, "session.note");
    assert_eq!(notes.len(), 2, "带 `keep` 试一次，再不带的记一次");
    assert_eq!(notes[0]["facts"][0]["keep"], true);
    assert!(notes[1]["facts"][0].get("keep").is_none());
    *shared.people.lock().unwrap() = Some("Known people: 阿明 (owner).".to_string());
    let got = notices(&shared);
    compacted(&mut desk, "s7", "auto");
    assert!(got.lock().unwrap().is_empty());
    compacted(&mut desk, "s1", "auto");
    let notes = params(&core, "session.note");
    assert_eq!(notes.len(), 3);
    let last = notes.last().unwrap();
    assert_eq!(last["session"], "s1");
    let facts = last["facts"].as_array().unwrap();
    let kinds: Vec<&Value> = facts.iter().map(|fact| &fact["kind"]).collect();
    assert_eq!(kinds, ["voice", "people"]);
    assert_eq!(facts[0]["text"], crate::host::words::INTRO);
    assert!(facts[0].get("keep").is_none(), "不再带 `keep` 试");
    assert_eq!(
        *got.lock().unwrap(),
        [json!({"kind": "cleared", "session": "s1", "why": "auto"})]
    );
}

/// 施工 LV-55（接核心 KF-1）：核心收了带 `keep` 的说明，清空、压缩以后核心自己补，这里不再记（不然两份），`cleared` 照旧推。
#[test]
fn a_core_that_keeps_the_notes_is_not_told_again() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    let got = notices(&shared);
    compacted(&mut desk, "s1", "clear");
    assert_eq!(params(&core, "session.note").len(), 1);
    assert_eq!(
        *got.lock().unwrap(),
        [json!({"kind": "cleared", "session": "s1", "why": "clear"})]
    );
}

/// 施工 LV-55（接核心 KF-1）：认识的人改了，核心认常驻的，现在的群会话里人名那一句当场换掉（同 `kind`、带 `keep`）。
#[test]
fn a_changed_people_sentence_replaces_the_kept_one_at_once() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    *shared.people.lock().unwrap() = Some("Known: 阿明 (owner).".to_string());
    desk.handle(Work::People);
    let notes = params(&core, "session.note");
    assert_eq!(
        notes.last().unwrap()["facts"],
        json!([{"kind": "people", "text": "Known: 阿明 (owner).", "keep": true}])
    );
}
