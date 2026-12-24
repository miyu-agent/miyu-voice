//! 施工 LV-12 乙：主人直接对它说的轮向核心担保 `direct`。三个条件都满足才带：`to` 里每一行都是声音认出来的主人、把握「确定」；
//! 每一行都判成「对 AI 说」；没有文字参与者的行。每个条件各有一条「差这一个就不带」。只带事实开始的、补上名字的、安静太久
//! 的轮不带。并进的照同样的条件。

use serde_json::{Value, json};
use voice_engine::{Line, Thought};
use voice_floor::{Reason, To};
use voice_hear::Confidence;

use super::{calls, desk, line, rig, start};
use crate::host::desk::Work;

/// 记下这几行（主人是「阿青」），开始一轮回它们，交回 `session.respond` 的参数。
fn respond(lines: &[Line], texts: &[&str], reason: Reason) -> Value {
    respond_as(&["阿青"], lines, texts, reason)
}

/// 同 [`respond`]，标着主人的是 `owners`（施工 LV-33）。
fn respond_as(owners: &[&str], lines: &[Line], texts: &[&str], reason: Reason) -> Value {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = desk(&client);
    *shared.owners.lock().unwrap() = owners.iter().map(ToString::to_string).collect();
    desk.handle(Work::Open);
    let mut ids = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let id = format!("L{n}");
        desk.handle(Work::Record {
            id: id.clone(),
            line: line.clone(),
        });
        ids.push(id);
    }
    for (n, id) in texts.iter().enumerate() {
        desk.handle(Work::Text {
            id: (*id).to_string(),
            seq: 40 + u64::try_from(n).unwrap(),
            from: "样本观众".to_string(),
            words: vec!["样本观众".to_string()],
            owner: false,
        });
        ids.push((*id).to_string());
    }
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    desk.handle(Work::Start(start(1, reason, &ids)));
    calls(&core)
        .into_iter()
        .rev()
        .find(|(method, _)| method == "session.respond")
        .map_or(Value::Null, |(_, params)| params)
}

fn owner(text: &str) -> Line {
    line("阿青", text)
}

#[test]
fn the_owner_speaking_to_it_with_certainty_is_direct() {
    let params = respond(
        &[owner("小满，在吗"), owner("看一下")],
        &[],
        Reason::Addressed,
    );
    assert_eq!(params["direct"], true, "{params}");
}

/// 施工 LV-33：标着主人的任何一个人确定认出、对 AI 说的都算；几个主人的行放在一起也算。
#[test]
fn every_owner_speaking_to_it_is_direct() {
    let owners = ["阿青", "小林"];
    let both = respond_as(
        &owners,
        &[owner("小满，在吗"), line("小林", "我也问")],
        &[],
        Reason::Addressed,
    );
    assert_eq!(both["direct"], true, "{both}");
    let second = respond_as(&owners, &[line("小林", "看一下")], &[], Reason::Addressed);
    assert_eq!(second["direct"], true, "{second}");
}

/// 施工 LV-33：一个主人都没有时谁说的都不算。
#[test]
fn nobody_is_direct_without_an_owner() {
    let params = respond_as(&[], &[owner("小满，在吗")], &[], Reason::Addressed);
    assert_eq!(params.get("direct"), None, "{params}");
}

#[test]
fn someone_else_is_not_direct() {
    let params = respond(
        &[owner("小满，在吗"), line("#2", "我也问")],
        &[],
        Reason::Addressed,
    );
    assert_eq!(params.get("direct"), None, "{params}");
}

#[test]
fn a_likely_owner_is_not_direct() {
    let likely = Line {
        confidence: Confidence::Likely,
        ..owner("小满，在吗")
    };
    assert_eq!(
        respond(&[likely], &[], Reason::Addressed).get("direct"),
        None
    );
}

#[test]
fn a_line_not_said_to_the_ai_is_not_direct() {
    for to in [To::Unsure, To::Other] {
        let unsure = Line {
            to: to.clone(),
            ..owner("这个怎么弄")
        };
        let params = respond(&[owner("小满，在吗"), unsure], &[], Reason::Addressed);
        assert_eq!(params.get("direct"), None, "{to:?}: {params}");
    }
}

#[test]
fn a_text_line_is_not_direct() {
    let params = respond(&[owner("小满，在吗")], &["T40"], Reason::Addressed);
    assert_eq!(params["to"].as_array().map(Vec::len), Some(2), "{params}");
    assert_eq!(params.get("direct"), None, "{params}");
}

/// 只带事实开始的（安静太久）、补上名字的轮不带。
#[test]
fn rounds_started_from_a_fact_are_not_direct() {
    let silence = respond(&[], &[], Reason::Silence);
    assert!(silence.get("facts").is_some(), "{silence}");
    assert_eq!(silence.get("direct"), None);
    let thanks = respond(&[], &["T40"], Reason::Thanks);
    assert!(thanks.get("facts").is_some(), "{thanks}");
    assert_eq!(thanks.get("direct"), None);
}

/// 并进正在跑的一轮：照同样的条件。
#[test]
fn a_merge_follows_the_same_rule() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    for (id, line) in [
        ("L1", owner("小满，在吗")),
        ("L2", owner("再看一下")),
        ("L3", line("#2", "我也问")),
    ] {
        desk.handle(Work::Record {
            id: id.to_string(),
            line,
        });
    }
    desk.handle(Work::Start(start(1, Reason::Addressed, &["L1"])));
    desk.handle(Work::Merge {
        round: 1,
        lines: vec!["L2".to_string()],
        quiet: false,
    });
    desk.handle(Work::Merge {
        round: 1,
        lines: vec!["L3".to_string()],
        quiet: false,
    });
    let directs: Vec<Option<Value>> = calls(&core)
        .into_iter()
        .filter(|(method, _)| method == "session.respond")
        .map(|(_, params)| params.get("direct").cloned())
        .collect();
    assert_eq!(directs, [Some(json!(true)), Some(json!(true)), None]);
}

/// 施工 LV-19：带 `direct` 的开始、并进先告诉引擎（`Thought::Direct`），引擎就不收住这一轮；不带的不告诉。施工 LV-60：第二轮
/// 等第一轮在主线上的那一轮结束才开（第一轮还在写字，不打断），开的时候才告诉引擎。
#[test]
fn a_direct_respond_tells_the_engine() {
    let (_core, client, _) = rig();
    let (mut desk, shared, thoughts) = desk(&client);
    desk.handle(Work::Open);
    for (id, line) in [("L1", line("#2", "我问一下")), ("L2", owner("小满，在吗"))] {
        desk.handle(Work::Record {
            id: id.to_string(),
            line,
        });
    }
    desk.handle(Work::Start(start(1, Reason::Addressed, &["L1"])));
    assert!(thoughts.lock().unwrap().is_empty());
    desk.handle(Work::Merge {
        round: 1,
        lines: vec!["L2".to_string()],
        quiet: false,
    });
    desk.handle(Work::Start(start(2, Reason::Addressed, &["L2"])));
    let how = voice_floor::Took::In;
    assert_eq!(
        *thoughts.lock().unwrap(),
        [
            Thought::Took { round: 1, how },
            Thought::Direct { round: 1 }
        ]
    );
    super::push(
        &mut desk,
        &shared,
        "s1",
        json!({"kind": "turn.started", "seq": 50, "turn": 50, "body": {"triggers": [10]}}),
    );
    super::push(
        &mut desk,
        &shared,
        "s1",
        json!({"kind": "turn.ended", "seq": 60, "turn": 50, "body": {"reason": "completed"}}),
    );
    // 正要并进去的 L2 没赶上那一轮：核心为它另开一轮，那一轮也结束了主线才空（施工 LV-83）。
    for event in [
        json!({"kind": "turn.started", "seq": 61, "turn": 61, "body": {"triggers": [11]}}),
        json!({"kind": "turn.ended", "seq": 70, "turn": 61, "body": {"reason": "completed"}}),
    ] {
        super::push(&mut desk, &shared, "s1", event);
    }
    let directs: Vec<Thought> = thoughts
        .lock()
        .unwrap()
        .iter()
        .filter(|thought| matches!(thought, Thought::Direct { .. }))
        .cloned()
        .collect();
    assert_eq!(
        directs,
        [Thought::Direct { round: 1 }, Thought::Direct { round: 2 }]
    );
}
