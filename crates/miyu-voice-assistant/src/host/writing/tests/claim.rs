//! 认轮（施工 LV-43，探针第 4 条）：只带事实的一轮照开轮回应的 `events` 认（推送先到的先压着）；别人开的一轮（也只有
//! `trigger`）认成外来的；宿主的事实并进别人那一轮、之后接着开的一轮照 `trigger` 认回宿主。另有：朗读工具不算让出场。

use serde_json::json;
use voice_engine::{Clip, Thought};
use voice_floor::Reason;

use super::{MAIN, event, post, say, started, started_by, typed, writing};
use crate::host::writing::{Class, Do, In, Writing};

/// 场控开了一轮补谢（只带事实），第 1 件，在主线上开轮了、回应还没到。
fn thanks() -> Writing {
    let mut writing = writing();
    writing.handle(
        0,
        In::Start {
            round: 4,
            reason: Reason::Thanks,
            lines: vec!["T9".to_string()],
            seqs: Vec::new(),
            direct: false,
        },
    );
    writing
}

#[test]
fn a_facts_only_turn_pushed_before_the_answer_waits_for_it_with_what_came_after() {
    let mut writing = thanks();
    assert!(
        event(&mut writing, 1, MAIN, started_by(41, 40)).is_empty(),
        "先压着"
    );
    assert!(
        say(&mut writing, 2, MAIN, 41, "谢谢阿青！").is_empty(),
        "这一轮的字也压着"
    );
    let out = writing.handle(
        3,
        In::Responded {
            job: 1,
            ok: true,
            events: vec![40, 41],
        },
    );
    assert_eq!(
        out,
        [
            Do::Think(Thought::Started { round: 4 }),
            Do::Think(Thought::Text {
                round: 4,
                text: "谢谢阿青！".to_string()
            })
        ]
    );
}

#[test]
fn a_turn_someone_else_started_while_the_host_waits_for_its_answer_is_foreign() {
    let mut writing = thanks();
    // 别人开的一轮（一句不旁听的话开的）也只有 `trigger`；人的头代主人说的，算「主人」。
    event(&mut writing, 0, MAIN, typed(49, "放首歌"));
    event(&mut writing, 1, MAIN, started_by(50, 49));
    let out = writing.handle(
        2,
        In::Responded {
            job: 1,
            ok: true,
            events: vec![51, 52],
        },
    );
    assert!(out.is_empty(), "{out:?}");
    // 外来的轮写出来的是主人的单位。
    let out = say(&mut writing, 3, MAIN, 50, "好的，马上。我");
    assert_eq!(
        out[0],
        Do::Follow {
            id: "M50".to_string(),
            class: Class::Owner
        }
    );
    // 宿主自己的那一轮后来才推来，照回应认上。
    let out = event(&mut writing, 4, MAIN, started_by(52, 51));
    assert_eq!(out, [Do::Think(Thought::Started { round: 4 })]);
}

#[test]
fn facts_joined_into_someone_elses_turn_are_claimed_when_the_core_continues_with_them() {
    let mut writing = writing();
    // 别人那一轮先开了（这时宿主没有在等的回应：当场认成外来的）。
    event(&mut writing, 0, MAIN, started_by(22, 21));
    assert!(writing.main_busy());
    // 主线忙：场控开的补谢等着；它开在主线上以后的情形由 `a_facts_only_…` 管，这里换一个直接认回应。
    let mut writing = thanks();
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: vec![23, 24],
        },
    );
    // 回应里没有 `turn.started`（并进了别人那一轮），别人那一轮结束以后接着开的一轮的 `trigger` 是回应里的 `turn.joined`。
    let out = event(&mut writing, 2, MAIN, started_by(28, 24));
    assert_eq!(out, [Do::Think(Thought::Started { round: 4 })]);
}

#[test]
fn the_say_tool_does_not_yield_and_its_voice_stays_in_the_same_unit() {
    let mut writing = writing();
    post(&mut writing, 0, 10, Class::Plain);
    writing.handle(
        1,
        In::Responded {
            job: 1,
            ok: true,
            events: Vec::new(),
        },
    );
    event(&mut writing, 2, MAIN, started(20, &[10]));
    say(&mut writing, 3, MAIN, 20, "先说一句。我");
    let mut out = event(
        &mut writing,
        4,
        MAIN,
        json!({"kind": "model.delta", "turn": 20, "body": {"index": 1, "start": "tool_call"}}),
    );
    out.extend(event(
        &mut writing,
        5,
        MAIN,
        json!({"kind": "message.assistant", "turn": 20,
               "body": {"seen": 0, "blocks": [{"type": "tool_call", "name": "say", "call_id": "c1",
                                               "args": "{\"text\": \"再念一句。\"}"}]}}),
    ));
    assert!(
        !out.iter().any(|todo| matches!(todo, Do::Withdraw { .. })),
        "{out:?}"
    );
    let out = event(
        &mut writing,
        6,
        MAIN,
        json!({"kind": "tool.result", "turn": 20,
               "body": {"call_id": "c1", "sent": [{"blob": "b1", "voice": true}]}}),
    );
    assert!(out.contains(&Do::Fetch {
        job: 1,
        session: MAIN.to_string(),
        blob: "b1".to_string(),
        text: "再念一句。".to_string()
    }));
    let clip = Clip {
        audio: vec![1],
        duration: 500,
    };
    writing.handle(
        7,
        In::Voice {
            job: 1,
            text: "再念一句。".to_string(),
            clip: clip.clone(),
        },
    );
    // 场控开了这一段：字和语音照先后，还是同一段（没有后续）。
    let out = writing.handle(
        8,
        In::Start {
            round: 5,
            reason: Reason::Plain,
            lines: vec!["T10".to_string()],
            seqs: Vec::new(),
            direct: false,
        },
    );
    assert_eq!(
        out,
        [
            Do::Think(Thought::Started { round: 5 }),
            Do::Think(Thought::Text {
                round: 5,
                text: "先说一句。我".to_string()
            }),
            Do::Voice {
                round: 5,
                text: "再念一句。".to_string(),
                clip
            }
        ]
    );
    // 一批里有别的工具的照样让出场。
    let mut out = event(
        &mut writing,
        9,
        MAIN,
        json!({"kind": "model.delta", "turn": 20, "body": {"index": 2, "start": "tool_call"}}),
    );
    out.extend(event(
        &mut writing,
        10,
        MAIN,
        json!({"kind": "message.assistant", "turn": 20,
               "body": {"seen": 0, "blocks": [{"type": "tool_call", "name": "say", "call_id": "c2", "args": "{}"},
                                               {"type": "tool_call", "name": "history", "call_id": "c3", "args": "{}"}]}}),
    ));
    assert_eq!(out, [Do::Think(Thought::Ended { round: 5 })]);
}
