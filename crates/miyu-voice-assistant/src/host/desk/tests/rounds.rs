//! 引擎的动作做成核心的调用，核心推来的报回引擎（施工 LV-91）。先后、能不能开由 `host/round.rs` 定，那里另有测试；这里看接得
//! 对不对。

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;

use serde_json::{Value, json};
use voice_engine::{Brain, Heard, Line, Thought};
use voice_turn::Outcome;

use super::{begin, calls, desk, ended, hear, line, notices, params, push, rig, started, text};
use crate::host::desk::{Desk, OUTSIDE, SPOKEN, Shared, TalkBrain, Unanswered, Work};
use crate::host::round::FOREIGN;
use crate::host::words::since::Kind;

/// 核心的 `turn` 写出一段字。
fn say(desk: &mut Desk, turn: u64, text: &str) {
    for body in [
        json!({"index": 0, "start": "text"}),
        json!({"index": 0, "text": text}),
    ] {
        let event = json!({"kind": "model.delta", "turn": turn, "body": body});
        push(desk, "s1", event);
    }
}

fn wrote(round: u64, text: &str) -> Thought {
    let text = text.to_string();
    Thought::Text { round, text }
}

/// 从开轮到结束：`respond` 的回应认出核心的轮，它的字、工具、结束报给引擎；`session.interrupt` 用不着。
#[test]
fn a_whole_round_is_told_to_the_engine() {
    let (core, client, _) = rig();
    let (mut desk, shared, engine) = desk(&client);
    desk.handle(Work::Open);
    text(&mut desk, 40, Kind::Chat, false);
    assert_eq!(*shared.load.lock().unwrap(), (1, 0));
    begin(&mut desk, 1, &[40]);
    assert_eq!(*shared.load.lock().unwrap(), (1, 1));
    push(&mut desk, "s1", started(99, &[40]));
    say(&mut desk, 99, "第一句。");
    let tool = json!({"type": "tool_call", "name": "web_search", "call_id": "c1", "args": "{}"});
    for (kind, body) in [
        ("message.assistant", json!({"seen": 99, "blocks": [tool]})),
        ("tool.result", json!({"call_id": "c1"})),
    ] {
        push(
            &mut desk,
            "s1",
            json!({"kind": kind, "turn": 99, "body": body}),
        );
    }
    push(&mut desk, "s1", ended(99, "completed"));
    assert_eq!(
        engine.take(),
        [
            wrote(1, "第一句。"),
            Thought::Next { round: 1 },
            Thought::Working { round: 1 },
            Thought::Ended { round: 1 },
        ]
    );
    assert!(params(&core, "session.interrupt").is_empty());
    let settled = |lost| Work::Settle { id: 40, lost };
    desk.handle(settled(None));
    assert_eq!(*shared.load.lock().unwrap(), (0, 0));
}

/// 打断：那一轮真的停了，才把「念到哪里、哪几句没念」记进会话、开下一轮。
#[test]
fn what_was_heard_is_noted_after_the_old_turn_has_stopped_and_before_the_next_one() {
    let (core, client, _) = rig();
    let (mut desk, _, engine) = desk(&client);
    desk.handle(Work::Open);
    hear(&mut desk, 1, line("阿青", "嗯。"));
    begin(&mut desk, 3, &[SPOKEN + 1]);
    push(&mut desk, "s1", started(99, &[10]));
    let before = calls(&core).len();
    let named = Line {
        named: true,
        ..line("阿青", "小满，换一个")
    };
    hear(&mut desk, 2, named);
    desk.handle(Work::Interrupt { round: 3 });
    desk.handle(Work::Cut {
        heard: Some(Heard {
            done: vec!["第一句。".to_string()],
            cut: Some("第二".to_string()),
            rest: "句。".to_string(),
            stopped: false,
        }),
        unsaid: vec!["第三句。".to_string()],
        lost: Vec::new(),
    });
    begin(&mut desk, 4, &[SPOKEN + 1, SPOKEN + 2]);
    let since = |core| -> Vec<String> {
        let calls = calls(core).into_iter().skip(before);
        calls.map(|(method, _)| method).collect()
    };
    assert_eq!(
        since(&core),
        ["session.send", "session.interrupt"],
        "还没停下"
    );
    push(&mut desk, "s1", ended(99, "interrupted"));
    assert_eq!(since(&core)[2..], ["session.note", "session.respond"]);
    let note = params(&core, "session.note").pop().unwrap();
    assert_eq!(
        note["facts"],
        json!([
            {"kind": "voice", "text": "You were interrupted while speaking. Your reply was heard up to \u{201c}第一句。第二\u{201d}. Not spoken: \u{201c}句。\u{201d} \u{201c}第三句。\u{201d}. Changing it, going on with it and dropping it are all fine."},
        ])
    );
    let respond = params(&core, "session.respond").pop().unwrap();
    assert_eq!(respond["to"], json!([11]), "第一句当过触发了");
    let tail = respond["tail"].as_str().unwrap();
    assert!(
        tail.contains("New since your last turn: 2 spoken lines"),
        "{tail}"
    );
    assert!(tail.contains("Your name was called in msg="), "{tail}");
    assert!(engine.take().is_empty(), "打断了的不报");
    // 记过了，再开一轮不重复记。
    push(&mut desk, "s1", started(100, &[11]));
    let notes = params(&core, "session.note").len();
    desk.handle(Work::Interrupt { round: 4 });
    push(&mut desk, "s1", ended(100, "interrupted"));
    begin(&mut desk, 5, &[SPOKEN + 2]);
    assert_eq!(params(&core, "session.note").len(), notes);
}

/// 要回的几条都当过触发了：用「当前情况」那一句当事实开轮，不带 `to`、`tail`。
#[test]
fn a_round_with_nothing_left_to_trigger_it_starts_from_the_note() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    text(&mut desk, 40, Kind::Paid, false);
    begin(&mut desk, 1, &[40]);
    push(&mut desk, "s1", started(99, &[40]));
    push(&mut desk, "s1", ended(99, "completed"));
    desk.handle(Work::Begin {
        round: 2,
        items: vec![40],
        names: vec!["云朵".to_string()],
        unheard: Vec::new(),
    });
    assert_eq!(
        params(&core, "session.respond")[1],
        json!({"session": "s1", "facts": [{"kind": "voice", "text":
            "<turn-note>New since your last turn: 1 gift or paid message (msg=m40). Your last reply did not say the name of the sender of a gift or paid message: 云朵.</turn-note>"}]})
    );
}

/// 回到一半被打断的弹幕和打断它的话一起再交：弹幕当过触发，只有话进 `to`；念到了哪里、没念的几句先记进会话，「当前情况」
/// 里话是新来的，弹幕是被打断的。
#[test]
fn an_interrupted_reply_is_not_told_as_new() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    text(&mut desk, 40, Kind::Chat, false);
    begin(&mut desk, 1, &[40]);
    push(&mut desk, "s1", started(99, &[40]));
    let heard = Heard {
        cut: Some("选甲".to_string()),
        ..Heard::default()
    };
    desk.handle(Work::Cut {
        heard: Some(heard),
        unsaid: vec!["然后重启。".to_string()],
        lost: Vec::new(),
    });
    push(&mut desk, "s1", ended(99, "completed"));
    text(&mut desk, 41, Kind::Spoken, false);
    desk.handle(Work::Begin {
        round: 2,
        items: vec![40, 41],
        names: Vec::new(),
        unheard: vec![40],
    });
    let notes = params(&core, "session.note");
    let facts = notes.last().unwrap()["facts"].to_string();
    assert!(
        facts.contains("Your reply was heard up to \u{201c}选甲\u{201d}."),
        "{facts}"
    );
    assert!(
        facts.contains("Not spoken: \u{201c}然后重启。\u{201d}."),
        "{facts}"
    );
    let asked = &params(&core, "session.respond")[1];
    assert_eq!(asked["to"], json!([41]));
    assert_eq!(
        asked["tail"],
        "<turn-note>New since your last turn: 1 spoken line (msg=m41). You wrote a reply to 1 chat message (msg=m40 sent 0 s ago), but nobody heard a full sentence of it. Calling stay_silent keeps you silent this turn. Chat messages someone else has answered, even in part, are finished; nothing is said about them. Once a reply of yours is spoken, the other ones it leaves out are not handed to you again.</turn-note>"
    );
}

/// 没开口就没念的分两种，各记一条：念不出来的只写事实，有人说话才没念的写明没有人听到。
#[test]
fn what_nobody_heard_and_what_could_not_be_spoken_are_told_apart() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    desk.handle(Work::Open);
    text(&mut desk, 40, Kind::Chat, false);
    desk.handle(Work::Cut {
        heard: None,
        unsaid: vec!["作废的。".to_string()],
        lost: vec!["拦下的。".to_string()],
    });
    begin(&mut desk, 1, &[40]);
    let notes = params(&core, "session.note");
    let facts = notes.last().unwrap()["facts"].as_array().unwrap();
    let facts = facts.iter().map(|fact| fact["text"].as_str().unwrap());
    let both: Vec<&str> = facts.collect();
    let heads = [
        "These sentences were prepared but not spoken: \u{201c}拦下的。\u{201d}.",
        "Nobody heard these sentences you prepared: \u{201c}作废的。\u{201d}. Whether",
    ];
    assert_eq!(both.len(), 2, "{both:?}");
    assert_eq!(both[0], heads[0]);
    assert!(both[1].starts_with(heads[1]), "{both:?}");
}

/// 核心不收、要回的一条都不在会话里：报一次出错，重试由引擎定，这里不重来。
#[test]
fn a_refused_round_is_told_as_failed_once() {
    let (core, client, _) = rig();
    let (mut desk, _, engine) = desk(&client);
    desk.handle(Work::Open);
    core.answer("session.respond", |_| {
        Err(json!({"code": -32010, "message": "x", "data": {"reason": "busy"}}))
    });
    text(&mut desk, 40, Kind::Chat, false);
    begin(&mut desk, 1, &[40]);
    assert_eq!(engine.take(), [Thought::Failed { round: 1 }]);
    assert_eq!(params(&core, "session.respond").len(), 1);
    begin(&mut desk, 2, &[404]);
    assert_eq!(engine.take(), [Thought::Failed { round: 2 }]);
    assert_eq!(params(&core, "session.respond").len(), 1);
}

/// 并进去的只带 `to`；没记进会话的并不了，引擎就当那一轮结束了，所以真的停下它。
#[test]
fn a_join_carries_only_the_line_and_a_missing_line_stops_the_round() {
    let (core, client, _) = rig();
    let (mut desk, _, engine) = desk(&client);
    desk.handle(Work::Open);
    hear(&mut desk, 1, line("#2", "查一下"));
    hear(&mut desk, 2, line("#2", "快一点"));
    begin(&mut desk, 1, &[SPOKEN + 1]);
    push(&mut desk, "s1", started(99, &[10]));
    let id = SPOKEN + 2;
    desk.handle(Work::Join { round: 1, id });
    assert_eq!(
        params(&core, "session.respond")[1],
        json!({"session": "s1", "to": [11]})
    );
    let joined = |id, joined| Thought::Joined {
        round: 1,
        id,
        joined,
    };
    assert_eq!(engine.take(), [joined(id, true)]);
    let into = json!({"kind": "turn.joined", "seq": 100, "turn": 99, "body": {"triggers": [11]}});
    push(&mut desk, "s1", into);
    desk.handle(Work::Join { round: 1, id: 404 });
    assert_eq!(engine.take(), [joined(404, false)]);
    assert_eq!(params(&core, "session.interrupt").len(), 1);
}

/// 外面开的一轮（子代理的回报、主人在网页上打的字）报给引擎，照念；没回成、下一轮再交给它的，写在「当前情况」里。
#[test]
fn a_round_from_outside_is_read_out_and_its_trigger_can_come_back() {
    let (core, client, _) = rig();
    let (mut desk, _, engine) = desk(&client);
    desk.handle(Work::Open);
    let typed = json!({"kind": "message.user", "seq": 50, "by": {"kind": "person"}, "body": {}});
    push(&mut desk, "s1", typed);
    for (turn, trigger, owner) in [(51, 50, true), (61, 60, false)] {
        let start = json!({"kind": "turn.started", "seq": turn, "turn": turn, "body": {"trigger": trigger}});
        push(&mut desk, "s1", start);
        say(&mut desk, turn, "查到了。");
        let (round, id) = (FOREIGN + (turn - 41) / 10, OUTSIDE + trigger);
        assert_eq!(
            engine.take(),
            [
                Thought::Foreign { round, id, owner },
                wrote(round, "查到了。")
            ]
        );
        push(&mut desk, "s1", ended(turn, "error"));
        assert_eq!(engine.take(), [Thought::Failed { round }]);
    }
    begin(&mut desk, 1, &[OUTSIDE + 50, OUTSIDE + 60]);
    let respond = params(&core, "session.respond").pop().unwrap();
    assert!(respond.get("to").is_none(), "不是旁听的，核心不收");
    assert_eq!(
        respond["facts"][0]["text"],
        "<turn-note>New since your last turn: 1 typed message and 1 report from a subagent. Calling stay_silent keeps you silent this turn.</turn-note>"
    );
}

/// 主会话定的第 3 条：`session.interrupt` 说不清要停哪一轮。我们的轮刚自己结束、外面的刚开，还没轮到看，停的就是外面那一轮。
/// 那一轮照出错报（不是「有人按了停止」，不带安静期），开它的那一条下一轮照样交给它。
#[test]
fn an_outside_round_stopped_by_mistake_fails_and_its_trigger_is_answered_next_time() {
    let (core, client, _) = rig();
    let (mut desk, _, engine) = desk(&client);
    desk.handle(Work::Open);
    text(&mut desk, 40, Kind::Chat, false);
    begin(&mut desk, 1, &[40]);
    push(&mut desk, "s1", started(99, &[40]));
    desk.handle(Work::Interrupt { round: 1 });
    assert_eq!(params(&core, "session.interrupt").len(), 1);
    // 推送晚到：第 1 轮早就结束了，外面的一轮已经开了，停下的是它。
    push(&mut desk, "s1", ended(99, "completed"));
    let report = json!({"kind": "turn.started", "seq": 121, "turn": 121, "body": {"trigger": 120}});
    push(&mut desk, "s1", report);
    push(&mut desk, "s1", ended(121, "interrupted"));
    let (round, id) = (FOREIGN + 1, OUTSIDE + 120);
    let owner = false;
    assert_eq!(
        engine.take(),
        [
            Thought::Foreign { round, id, owner },
            Thought::Failed { round }
        ]
    );
    begin(&mut desk, 2, &[40, id]);
    let respond = params(&core, "session.respond").pop().unwrap();
    let note = respond["facts"][0]["text"].as_str().unwrap();
    assert!(
        note.contains("1 chat message (msg=m40 sent 0 s ago) and 1 report from a subagent"),
        "{note}"
    );
}

/// 有人在界面里按了停止：报给引擎当「让它停」。
#[test]
fn a_stop_in_the_interface_is_told_as_such() {
    let (_core, client, _) = rig();
    let (mut desk, _, engine) = desk(&client);
    desk.handle(Work::Open);
    text(&mut desk, 40, Kind::Chat, false);
    begin(&mut desk, 1, &[40]);
    push(&mut desk, "s1", started(99, &[40]));
    let mut event = ended(99, "interrupted");
    event["by"] = json!({"kind": "person"});
    push(&mut desk, "s1", event);
    assert_eq!(engine.take(), [Thought::Stopped { round: 1 }]);
}

/// 一直没有核心的事：到点去停、照出错报，之后还能开（对照表第 38 条）。钟由测试拨。
#[test]
fn a_round_the_core_never_answers_fails_after_a_minute() {
    let (core, client, _) = rig();
    let (mut desk, _, engine) = desk(&client);
    let now = Arc::new(AtomicU64::new(0));
    let clock = Arc::clone(&now);
    desk.clock = Box::new(move || clock.load(Ordering::SeqCst));
    desk.handle(Work::Open);
    text(&mut desk, 40, Kind::Chat, false);
    begin(&mut desk, 1, &[40]);
    push(&mut desk, "s1", started(99, &[40]));
    now.store(59_999, Ordering::SeqCst);
    desk.handle(Work::Tick);
    assert!(engine.take().is_empty());
    now.store(60_000, Ordering::SeqCst);
    desk.handle(Work::Tick);
    assert_eq!(engine.take(), [Thought::Failed { round: 1 }]);
    assert_eq!(params(&core, "session.interrupt").len(), 1);
    begin(&mut desk, 2, &[40]);
    assert_eq!(params(&core, "session.respond").len(), 2);
}

/// 没有回的文字推 `dropped`，写明为什么；回了的、人说的话不推。
#[test]
fn an_unanswered_text_is_pushed_with_the_reason() {
    let (_core, client, _) = rig();
    let (mut desk, shared, _) = desk(&client);
    let got = notices(&shared);
    desk.handle(Work::Open);
    let cases = [
        (Kind::Chat, None, None),
        (Kind::Chat, Some(Unanswered::Silent), Some("silent")),
        (Kind::Chat, Some(Unanswered::Stopped), Some("stopped")),
        (Kind::Chat, Some(Unanswered::Switched), Some("switched")),
        (Kind::Chat, Some(Unanswered::Late), Some("late")),
        (Kind::Paid, Some(Unanswered::Late), Some("failed")),
    ];
    for (id, (kind, lost, _)) in (40..).zip(cases) {
        text(&mut desk, id, kind, false);
        desk.handle(Work::Settle { id, lost });
    }
    hear(&mut desk, 1, line("阿青", "嗯。"));
    desk.handle(Work::Settle {
        id: SPOKEN + 1,
        lost: Some(Unanswered::Stopped),
    });
    let whys = (40..)
        .zip(cases)
        .filter_map(|(seq, (_, _, why))| Some((seq, why?)));
    let expected: Vec<Value> = whys
        .map(|(seq, why)| json!({"kind": "dropped", "seq": seq, "why": why}))
        .collect();
    assert_eq!(*got.lock().unwrap(), expected);
}

/// 头脑那一头：每一轮交给它的是哪几条文字记下来给字幕用；丢掉的写明因为什么；主人私聊里谁说的都算主人，别处照「认识的人」。
#[test]
fn the_brain_side_answers_at_once_and_hands_everything_over() {
    let shared = Arc::new(Shared::default());
    let (work, queue) = channel();
    let mut brain = TalkBrain::new(work, Arc::clone(&shared));
    assert!(brain.open(3, &[40, SPOKEN + 1, OUTSIDE + 50, 41], false, &[], &[]));
    assert_eq!(shared.seqs_of(3), [40, 41]);
    *shared.dropping.lock().unwrap() = Unanswered::Stopped;
    brain.settle(40, Outcome::Dropped);
    brain.settle(41, Outcome::Silent);
    brain.settle(42, Outcome::Answered);
    let lost: Vec<Option<Unanswered>> = queue
        .try_iter()
        .filter_map(|work| match work {
            Work::Settle { lost, .. } => Some(lost),
            _ => None,
        })
        .collect();
    assert_eq!(
        lost,
        [Some(Unanswered::Stopped), Some(Unanswered::Silent), None]
    );
    *shared.owners.lock().unwrap() = vec!["阿青".to_string()];
    assert_eq!(brain.owners(), Some(vec!["阿青".to_string()]));
}

/// 作废以后再交给它的，写的是从来的那一刻到现在多久。
#[test]
fn a_chat_message_given_again_has_waited_longer() {
    let (core, client, _) = rig();
    let (mut desk, _, _) = desk(&client);
    let now = Arc::new(AtomicU64::new(1_000));
    let clock = Arc::clone(&now);
    desk.clock = Box::new(move || clock.load(Ordering::SeqCst));
    core.answer("session.respond", |_| Ok(json!({"events": [100]})));
    desk.handle(Work::Open);
    text(&mut desk, 40, Kind::Chat, false);
    now.store(5_900, Ordering::SeqCst);
    text(&mut desk, 41, Kind::Chat, false);
    begin(&mut desk, 1, &[40, 41]);
    push(&mut desk, "s1", started(100, &[40, 41]));
    desk.handle(Work::Interrupt { round: 1 });
    push(&mut desk, "s1", ended(100, "interrupted"));
    now.store(77_900, Ordering::SeqCst);
    text(&mut desk, 42, Kind::Chat, false);
    begin(&mut desk, 2, &[40, 41, 42]);
    let tails: Vec<Value> = params(&core, "session.respond")
        .iter()
        .map(|params| params["tail"].clone())
        .collect();
    for (tail, ages) in tails.iter().zip([
        "(msg=m40 sent 4 s ago, m41 sent 0 s ago)",
        "(msg=m40 sent 76 s ago, m41 sent 72 s ago, m42 sent 0 s ago)",
    ]) {
        assert!(tail.as_str().unwrap().contains(ages), "{tail}");
    }
    assert_eq!(tails.len(), 2);
}
