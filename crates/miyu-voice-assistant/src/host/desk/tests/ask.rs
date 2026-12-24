//! 施工 LV-70：场控请写的几条合成一次 `session.respond`（`to`、「只回这几条」都是这几条）；普通的，从最早那一条交来以后有人
//! 说过话的用另一句当前情况；字幕的 `round` 带上合在一起的几条，后续也是；排不上的「请写、收回、不回了」当场收拾，不让文字
//! 卡着。

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use voice_engine::Brain;
use voice_floor::Reason;

use super::{arrive, calls, line, post, push, rig, start};
use crate::host::desk::{Shared, TalkBrain, Work};
use crate::host::journal::Journal;
use crate::host::writing::{Class, Text};

const AFTER_SPEECH: &str = "Text messages arrived, and people have spoken since. Calling stay_silent keeps you silent this turn.";

fn responds(core: &miyu_ext::FakeCore) -> Vec<Value> {
    calls(core)
        .into_iter()
        .filter(|(method, _)| method == "session.respond")
        .map(|(_, params)| params)
        .collect()
}

fn invite(ids: &[&str]) -> Work {
    Work::Invite {
        ids: ids.iter().map(ToString::to_string).collect(),
    }
}

fn record(id: &str) -> Work {
    Work::Record {
        id: id.to_string(),
        line: line("阿青", "这个我来说。"),
    }
}

#[test]
fn texts_asked_for_together_are_answered_in_one_respond() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    for seq in 40..=42 {
        arrive(&mut desk, &shared, seq, Class::Plain);
    }
    assert!(responds(&core).is_empty());
    desk.handle(invite(&["T40", "T41", "T42"]));
    assert_eq!(
        responds(&core),
        [
            json!({"session": "s1", "to": [40, 41, 42], "tail": "Text messages arrived.",
                "facts": [{"kind": "another-line", "text":
                "<another-line>You are replying to msg=m40, msg=m41, msg=m42 only. Other messages are handled separately.</another-line>"}]})
        ]
    );
}

/// 假核心给听到的话的序号从 10 起：文字用 5、6 就是在它们前面交来的，用 40 是在后面。
#[test]
fn a_plain_reply_is_told_when_people_have_spoken_since() {
    let tail = |class: Class, before: bool| {
        let (core, client, _) = rig();
        let (mut desk, shared, _) = super::desk(&client);
        desk.handle(Work::Open);
        if before {
            desk.handle(record("L1"));
            post(&mut desk, &shared, 40, class);
        } else {
            arrive(&mut desk, &shared, 5, class);
            desk.handle(record("L1"));
            if class != Class::Owner {
                desk.handle(invite(&["T5"]));
            }
        }
        responds(&core)[0]["tail"].clone()
    };
    assert_eq!(
        tail(Class::Plain, true),
        "Text messages arrived.",
        "话是在它以前说的"
    );
    assert_eq!(tail(Class::Plain, false), AFTER_SPEECH);
    for class in [Class::Named, Class::Paid, Class::Owner] {
        assert_eq!(tail(class, false), "Text messages arrived.", "{class:?}");
    }

    // 几条合在一起：照最早的那一条算；中间只来过别的文字的不算有人说过话。
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    arrive(&mut desk, &shared, 5, Class::Plain);
    arrive(&mut desk, &shared, 6, Class::Plain);
    desk.handle(invite(&["T5"]));
    desk.handle(Work::Recall {
        id: "T5".to_string(),
    });
    desk.handle(record("L1"));
    arrive(&mut desk, &shared, 40, Class::Plain);
    desk.handle(invite(&["T5", "T6", "T40"]));
    let got = responds(&core);
    assert_eq!(got[0]["tail"], "Text messages arrived.");
    assert_eq!(got[1]["tail"], AFTER_SPEECH);
    // 收回以前写过的在核心里当过触发，不能再放进 `to`；「只回这几条」照旧列全。
    assert_eq!(got[1]["to"], json!([6, 40]));
    assert_eq!(
        got[1]["facts"],
        json!([{"kind": "another-line", "text":
            "<another-line>You are replying to msg=m5, msg=m6, msg=m40 only. Other messages are handled separately.</another-line>"}])
    );
}

/// 收回以后没有新来的：只带事实开轮，当前情况那一句也作为事实（照补谢的老路），不写 `to`、不写 `tail`。
#[test]
fn a_recalled_text_without_new_ones_is_written_from_facts_alone() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 5, Class::Plain);
    desk.handle(Work::Recall {
        id: "T5".to_string(),
    });
    desk.handle(record("L1"));
    desk.handle(invite(&["T5"]));
    assert_eq!(
        responds(&core)[1],
        json!({"session": "s1", "facts": [
            {"kind": "another-line", "text":
                "<another-line>You are replying to msg=m5 only. Other messages are handled separately.</another-line>"},
            {"kind": "voice", "text": AFTER_SPEECH},
        ]})
    );
}

/// 收回时打断的是它自己那一轮；没在跑的不打。
#[test]
fn a_recall_interrupts_only_the_turn_that_is_writing_it() {
    let interrupts = |ended: bool| {
        let (core, client, _) = rig();
        let (mut desk, shared, _) = super::desk(&client);
        desk.handle(Work::Open);
        post(&mut desk, &shared, 40, Class::Plain);
        push(
            &mut desk,
            &shared,
            "s1",
            json!({"kind": "turn.started", "seq": 50, "turn": 50, "body": {"triggers": [40]}}),
        );
        if ended {
            push(
                &mut desk,
                &shared,
                "s1",
                json!({"kind": "model.delta", "turn": 50, "body": {"index": 0, "start": "text"}}),
            );
            push(
                &mut desk,
                &shared,
                "s1",
                json!({"kind": "model.delta", "turn": 50, "body": {"index": 0, "text": "写好了。"}}),
            );
            push(
                &mut desk,
                &shared,
                "s1",
                json!({"kind": "turn.ended", "seq": 60, "turn": 50, "body": {"reason": "completed"}}),
            );
        }
        desk.handle(Work::Recall {
            id: "T40".to_string(),
        });
        calls(&core)
            .into_iter()
            .filter(|(method, _)| method == "session.interrupt")
            .map(|(_, params)| params)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        interrupts(false),
        [json!({"session": "s1", "queued": "keep"})]
    );
    assert!(interrupts(true).is_empty());
}

/// 引擎先记下主播那一句、再请写（认字很慢也一样）：调核心的那一头照先后做，`session.respond` 发出去的时候那一句已经在会话
/// 里，当前情况是「有人说过话」的那一句。
#[test]
fn what_the_host_just_said_is_in_the_session_before_the_respond_goes_out() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    arrive(&mut desk, &shared, 5, Class::Plain);
    let (work, queue) = std::sync::mpsc::sync_channel(16);
    let mut brain = TalkBrain::new(work, Arc::new(Journal::new(None)), Arc::clone(&shared));
    brain.record(&line("阿青", "这个我来说。"));
    brain.invite(&["T5".to_string()]);
    while let Ok(next) = queue.try_recv() {
        desk.handle(next);
    }
    let methods: Vec<String> = calls(&core)
        .into_iter()
        .map(|(method, _)| method)
        .filter(|method| matches!(method.as_str(), "session.send" | "session.respond"))
        .collect();
    assert_eq!(methods, ["session.send", "session.respond"]);
    assert_eq!(responds(&core)[0]["tail"], AFTER_SPEECH);
}

#[test]
fn the_round_events_carry_every_text_of_the_unit_and_so_do_its_follow_ups() {
    let shared = Arc::new(Shared::default());
    let (work, queue) = std::sync::mpsc::sync_channel(16);
    let mut brain = TalkBrain::new(work, Arc::new(Journal::new(None)), Arc::clone(&shared));
    let ids = |seqs: &[u64]| seqs.iter().map(|seq| format!("T{seq}")).collect::<Vec<_>>();
    brain.invite(&ids(&[40, 41]));
    assert!(matches!(queue.try_recv(), Ok(Work::Invite { ids }) if ids == ["T40", "T41"]));
    // 收回以后和新来的一起再请：照最近的一次。
    brain.invite(&ids(&[40, 41, 42]));
    brain.start(&start(1, Reason::Plain, &["T40", "T41", "T42"]));
    brain.start(&start(2, Reason::Plain, &["T40+1"]));
    brain.start(&start(3, Reason::Paid, &["T43"]));
    brain.start(&start(4, Reason::Paid, &["T43+2"]));
    brain.start(&start(5, Reason::Addressed, &["L1"]));
    let seqs: Vec<Vec<u64>> = (1..=5).map(|round| shared.seqs_of(round)).collect();
    assert_eq!(
        seqs,
        [
            vec![40, 41, 42],
            vec![40, 41, 42],
            vec![43],
            vec![43],
            vec![]
        ]
    );
}

/// 调核心的那一头排满了：请写的当场推 `dropped`（`late`）、撤掉单位；收回的当场回来；不回了的当场推。
#[test]
fn an_order_that_cannot_be_queued_is_settled_on_the_spot() {
    let (_core, client, _) = rig();
    let (_desk, shared, recorder) = super::desk(&client);
    let dropped = Arc::new(Mutex::new(Vec::new()));
    let keep = Arc::clone(&dropped);
    let _ = shared
        .notice
        .set(Box::new(move |event| keep.lock().unwrap().push(event)));
    shared.input(
        0,
        crate::host::writing::In::Switch {
            main: Some("s1".to_string()),
        },
    );
    for seq in 40..=42 {
        let text = Text {
            seq,
            class: Class::Plain,
            msg: None,
        };
        shared
            .writing
            .lock()
            .unwrap()
            .text(crate::host::desk::now_ms(), text)
            .unwrap();
    }
    let (work, _queue) = std::sync::mpsc::sync_channel(0);
    let mut brain = TalkBrain::new(work, Arc::new(Journal::new(None)), Arc::clone(&shared));
    brain.invite(&["T40".to_string(), "T41".to_string()]);
    assert_eq!(*recorder.others.lock().unwrap(), ["withdraw T40"]);
    brain.late(&["T42".to_string()]);
    let got: Vec<(Value, Value)> = dropped
        .lock()
        .unwrap()
        .iter()
        .map(|event| (event["seq"].clone(), event["why"].clone()))
        .collect();
    assert_eq!(
        got,
        [40, 41, 42].map(|seq| (json!(seq), json!("late"))).to_vec()
    );
}
