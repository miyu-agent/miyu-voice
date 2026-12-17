//! 施工 LV-43：接上核心以后的几条线。打断只打还在跑的那件活自己那条线（施工单「打断」那张表每一行一条：调了哪个会话的
//! `session.interrupt`、没调哪个）；支线开轮被拒、订阅不上、`session_sealed` 收干净（退订、删支线、重来、最后推 `dropped`）；
//! 支线说出口的话记回主线（`events.append` 的 `venue.delivered`）；主线忙时分叉。

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use voice_floor::Reason;

use super::{calls, line, post, push, rig, start};
use crate::desk::{Desk, Shared, Work};
use crate::writing::{Class, In};

/// 调用里某个方法的参数。
fn params(core: &miyu_ext::FakeCore, method: &str) -> Vec<Value> {
    calls(core)
        .into_iter()
        .filter(|(name, _)| name == method)
        .map(|(_, params)| params)
        .collect()
}

/// 调过 `session.interrupt` 的会话，照先后。
fn interrupted(core: &miyu_ext::FakeCore) -> Vec<Value> {
    params(core, "session.interrupt")
        .into_iter()
        .map(|params| params["session"].clone())
        .collect()
}

fn started(seq: u64, triggers: &[u64]) -> Value {
    json!({"kind": "turn.started", "seq": seq, "turn": seq, "body": {"triggers": triggers}})
}

fn ended(turn: u64) -> Value {
    json!({"kind": "turn.ended", "seq": turn + 50, "turn": turn, "body": {"reason": "completed"}})
}

/// 这一轮写出了 `text`（新的一个正文块）。
fn say(desk: &mut Desk, shared: &Shared, session: &str, turn: u64, text: &str) {
    push(
        desk,
        shared,
        session,
        json!({"kind": "model.delta", "turn": turn, "body": {"index": 0, "start": "text"}}),
    );
    push(
        desk,
        shared,
        session,
        json!({"kind": "model.delta", "turn": turn, "body": {"index": 0, "text": text}}),
    );
}

/// 记下推字幕的 `dropped`。
fn dropped(shared: &Shared) -> Arc<Mutex<Vec<Value>>> {
    let got = Arc::new(Mutex::new(Vec::new()));
    let keep = Arc::clone(&got);
    let _ = shared
        .notice
        .set(Box::new(move |event| keep.lock().unwrap().push(event)));
    got
}

/// 人声打断主线上写完了、正在播的那一段时，主线正在写下一件：不打断主线（那是别人的一轮），事实等主线空了再记。
#[test]
fn interrupting_a_finished_main_unit_does_not_stop_the_next_one_being_written() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 40, Class::Plain);
    push(&mut desk, &shared, "s1", started(50, &[40]));
    say(&mut desk, &shared, "s1", 50, "第一句。第二");
    push(&mut desk, &shared, "s1", ended(50));
    // 主线空了：下一件开在主线上；场控这时才为第一件开轮、播。
    post(&mut desk, &shared, 41, Class::Plain);
    desk.handle(Work::Start(start(1, Reason::Plain, &["T40"])));
    desk.handle(Work::Interrupt {
        round: 1,
        heard: voice_engine::Heard {
            done: vec!["第一句。".to_string()],
            cut: None,
        },
    });
    assert!(interrupted(&core).is_empty(), "{:?}", interrupted(&core));
    assert!(
        params(&core, "session.note").len() == 1,
        "只有建会话时那一句：事实等主线空"
    );
    push(&mut desk, &shared, "s1", started(60, &[41]));
    push(&mut desk, &shared, "s1", ended(60));
    let notes = params(&core, "session.note");
    assert_eq!(notes.len(), 2);
    assert!(
        notes[1]["facts"][0]["text"]
            .as_str()
            .unwrap()
            .contains("第一句。")
    );
}

/// 说够了（收住）、让出场以后跑太久（钟）、让它停、换场景：各打谁、不打谁。
#[test]
fn each_kind_of_stop_interrupts_only_the_lines_still_running() {
    // 收住：这一件还在跑（没让出场）→ 打它那条线。
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 40, Class::Plain);
    push(&mut desk, &shared, "s1", started(50, &[40]));
    say(&mut desk, &shared, "s1", 50, "第一句。第二");
    desk.handle(Work::Start(start(1, Reason::Plain, &["T40"])));
    desk.handle(Work::Cancel { round: 1 });
    desk.handle(Work::Over {
        round: 1,
        cut: true,
        played: Vec::new(),
    });
    assert_eq!(interrupted(&core), [json!("s1")]);

    // 让它停：主线、支线在写的都打；分叉还没成的不打（成了以后删）。
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 40, Class::Plain);
    post(&mut desk, &shared, 41, Class::Plain);
    push(&mut desk, &shared, "lane1", started(1001, &[41]));
    let todos = shared.input(crate::desk::now_ms(), In::Hush);
    for todo in todos {
        desk.handle(Work::Core(todo));
    }
    assert_eq!(interrupted(&core), [json!("s1"), json!("lane1")]);

    // 换场景：旧的主线、旧的支线。
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 40, Class::Plain);
    post(&mut desk, &shared, 41, Class::Plain);
    push(&mut desk, &shared, "lane1", started(1001, &[41]));
    desk.handle(Work::Open);
    assert_eq!(interrupted(&core), [json!("s1"), json!("lane1")]);

    // 钟：只打太久没动静的那一件（主线），支线上刚有过动静的不打。
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 40, Class::Plain);
    let later = crate::desk::now_ms() + 61_000;
    let todos = shared.input(later, In::Tick);
    for todo in todos {
        desk.handle(Work::Core(todo));
    }
    assert_eq!(interrupted(&core), [json!("s1")]);
}

/// 主线忙：第二条分叉支线（分叉点以前的直接用主线序号）；支线说出口的话记回主线，`msg` 是字符串，带 `turn`、`to`。
#[test]
fn a_lane_answers_and_what_it_said_goes_back_to_the_main_line() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 40, Class::Plain);
    post(&mut desk, &shared, 41, Class::Plain);
    assert_eq!(
        params(&core, "session.fork"),
        [json!({"session": "s1", "seal_after": 1})]
    );
    assert_eq!(
        params(&core, "subscribe").last().cloned(),
        Some(json!({"session": "lane1", "stream": "events", "after": 1000}))
    );
    let responds = params(&core, "session.respond");
    assert_eq!(responds[1]["session"], "lane1");
    assert_eq!(responds[1]["to"], json!([41]));
    push(&mut desk, &shared, "lane1", started(1001, &[41]));
    say(&mut desk, &shared, "lane1", 1001, "你好。再见");
    push(&mut desk, &shared, "lane1", ended(1001));
    desk.handle(Work::Start(start(1, Reason::Plain, &["T41"])));
    desk.handle(Work::Over {
        round: 1,
        cut: false,
        played: vec!["你好。".to_string(), "再见".to_string()],
    });
    let appended = params(&core, "events.append");
    assert_eq!(appended.len(), 1);
    let body = &appended[0]["body"];
    assert_eq!(appended[0]["session"], "s1");
    assert_eq!(appended[0]["kind"], "venue.delivered");
    assert_eq!(
        (&body["line"], &body["turn"], &body["to"], &body["text"]),
        (
            &json!("lane1"),
            &json!(1001),
            &json!(["live:u41"]),
            &json!("你好。再见")
        )
    );
    assert!(body["msg"].is_string());
    // 支线封存：退订，不删（开过轮的核心会封存它）。
    push(
        &mut desk,
        &shared,
        "lane1",
        json!({"kind": "session.sealed", "seq": 1100, "body": {}}),
    );
    assert_eq!(
        params(&core, "unsubscribe").last().unwrap()["session"],
        "lane1"
    );
    assert!(params(&core, "session.delete").is_empty());
}

/// 支线开轮被拒（`session_sealed`）、订阅不上：退订（订阅过的）、删掉、再分叉；次数用完了撤掉、推 `dropped`，不留占位。
#[test]
fn a_lane_that_cannot_be_used_is_cleaned_up_and_finally_dropped() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    let got = dropped(&shared);
    desk.handle(Work::Open);
    core.answer("session.respond", |params| {
        if params["session"] == "s1" {
            Ok(json!({"events": [99]}))
        } else {
            Err(json!({"code": -32010, "message": "sealed", "data": {"reason": "session_sealed"}}))
        }
    });
    post(&mut desk, &shared, 40, Class::Plain);
    post(&mut desk, &shared, 41, Class::Plain);
    assert_eq!(params(&core, "session.fork").len(), 4, "一次加三次重来");
    let deleted: Vec<Value> = params(&core, "session.delete")
        .into_iter()
        .map(|params| params["session"].clone())
        .collect();
    assert_eq!(
        deleted,
        [
            json!("lane1"),
            json!("lane2"),
            json!("lane3"),
            json!("lane4")
        ]
    );
    assert_eq!(params(&core, "unsubscribe").len(), 4);
    assert_eq!(
        got.lock()
            .unwrap()
            .iter()
            .map(|event| (event["seq"].clone(), event["why"].clone()))
            .collect::<Vec<_>>(),
        [(json!(41), json!("failed"))]
    );
    assert_eq!(
        shared.writing.lock().unwrap().writing(),
        1,
        "只剩主线那一条"
    );
    let _ = line;
}

/// 订阅不上的支线：不用退订，删掉、再分叉。
#[test]
fn a_lane_that_cannot_be_subscribed_is_deleted() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    let first = Arc::new(Mutex::new(true));
    core.answer("subscribe", move |params| {
        let mut first = first.lock().unwrap();
        if params["session"] == "lane1" && *first {
            *first = false;
            Err(json!({"code": -32010, "message": "no", "data": {"reason": "session_not_found"}}))
        } else {
            Ok(json!({"persona": "teacher"}))
        }
    });
    post(&mut desk, &shared, 40, Class::Plain);
    post(&mut desk, &shared, 41, Class::Plain);
    assert_eq!(params(&core, "session.delete")[0]["session"], "lane1");
    assert!(
        !params(&core, "unsubscribe")
            .iter()
            .any(|params| params["session"] == "lane1"),
        "没订阅上的不退订"
    );
    let responds = params(&core, "session.respond");
    assert_eq!(responds.last().unwrap()["session"], "lane2");
}

/// 施工 LV-47 乙：有人口头让它停，头脑交来 `Hushed`：照「让它停」收拾在写的回答（还在跑的线打断），之后 30 秒里不付费的文字
/// 回 `busy`。头脑给引擎的主人名单就是「认识的人」里标了主人的。
#[test]
fn a_spoken_hush_stops_the_writing_like_the_hotkey() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 40, Class::Plain);
    push(&mut desk, &shared, "s1", started(50, &[40]));
    desk.handle(Work::Hushed);
    assert_eq!(interrupted(&core), [json!("s1")]);
    let refused = shared.writing.lock().unwrap().text(
        crate::desk::now_ms(),
        crate::writing::Text {
            seq: 41,
            class: Class::Plain,
            content: "加油".to_string(),
            name: "观众".to_string(),
            external: None,
            msg: None,
        },
    );
    assert!(refused.is_err(), "让它停以后 30 秒里回 busy");
    *shared.owners.lock().unwrap() = vec!["阿青".to_string()];
    let (work, queue) = std::sync::mpsc::sync_channel(4);
    let mut brain = crate::desk::TalkBrain::new(
        work,
        Arc::new(crate::journal::Journal::new(None)),
        Arc::clone(&shared),
    );
    assert_eq!(voice_engine::Brain::owners(&brain), ["阿青"]);
    voice_engine::Brain::hushed(&mut brain);
    assert!(matches!(queue.try_recv(), Ok(Work::Hushed)));
}

/// 施工 LV-51 甲：主线被清空了（在写的回答交回 `Cleared`）：照开会话时同一条路重新记语音的说明和人名，推字幕事件 `cleared`。
#[test]
fn a_cleared_main_line_gets_its_notes_again_and_the_scene_hears_of_it() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    *shared.people.lock().unwrap() = Some("Known people: 阿明 (owner).".to_string());
    let got = dropped(&shared);
    let before = params(&core, "session.note").len();
    desk.handle(Work::Core(crate::writing::Do::Cleared {
        session: "s1".to_string(),
        why: "auto".to_string(),
    }));
    let notes = params(&core, "session.note");
    assert_eq!(notes.len(), before + 1);
    let last = notes.last().unwrap();
    assert_eq!(last["session"], "s1");
    let kinds: Vec<&str> = last["facts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|fact| fact["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["voice", "people"]);
    assert_eq!(last["facts"][0]["text"], crate::words::INTRO);
    assert_eq!(
        *got.lock().unwrap(),
        [json!({"kind": "cleared", "session": "s1", "why": "auto"})]
    );
}
