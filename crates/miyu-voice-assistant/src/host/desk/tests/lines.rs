//! 施工 LV-43（LV-60 起只有主线）：接上核心以后的主线。打断只在那件活自己那一轮还在跑时打（施工单「打断」那张表每一行一条：
//! 调没调 `session.interrupt`）；开轮被拒重来、最后推 `dropped`；几条文字一个接一个在主线上开轮，不调别的会话。

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use voice_floor::Reason;

use super::{calls, post, push, rig, start};
use crate::host::desk::{Desk, Shared, Work};
use crate::host::writing::{Class, In};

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

/// 说够了（收住）、让出场以后跑太久（钟）、让它停、换场景：主线上那一轮还在跑才打，等着的、主线空着的不打。
#[test]
fn each_kind_of_stop_interrupts_the_main_line_only_while_it_runs() {
    // 收住：这一件还在跑（没让出场）→ 打主线。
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
    });
    assert_eq!(interrupted(&core), [json!("s1")]);

    // 让它停：主线在写的打一次；等着主线的不打。
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 40, Class::Plain);
    post(&mut desk, &shared, 41, Class::Plain);
    let todos = shared.input(crate::host::desk::now_ms(), In::Hush);
    for todo in todos {
        desk.handle(Work::Core(todo));
    }
    assert_eq!(interrupted(&core), [json!("s1")]);

    // 让它停的时候主线空着：不调（LV-36 决定第 5 条）。
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    let todos = shared.input(crate::host::desk::now_ms(), In::Hush);
    for todo in todos {
        desk.handle(Work::Core(todo));
    }
    assert!(interrupted(&core).is_empty());

    // 换场景：旧的主线。
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 40, Class::Plain);
    post(&mut desk, &shared, 41, Class::Plain);
    desk.handle(Work::Open);
    assert_eq!(interrupted(&core), [json!("s1")]);

    // 钟：只打太久没动静的那一件（主线）。
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    post(&mut desk, &shared, 40, Class::Plain);
    let later = crate::host::desk::now_ms() + 61_000;
    let todos = shared.input(later, In::Tick);
    for todo in todos {
        desk.handle(Work::Core(todo));
    }
    assert_eq!(interrupted(&core), [json!("s1")]);
}

/// 施工 LV-60 验收 1：三条文字接连交来，主线上一个接一个开轮（第二条在第一条那一轮结束以后才开，不等它播完），每一轮都带
/// 「只回这几条」；不分叉、不订阅别的会话、不删会话、不往主线记别的线说的话。
#[test]
fn texts_take_the_main_line_one_after_another_and_no_other_session_is_used() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    for seq in 40..=42 {
        post(&mut desk, &shared, seq, Class::Plain);
    }
    let to = |core: &miyu_ext::FakeCore| -> Vec<Value> {
        params(core, "session.respond")
            .into_iter()
            .map(|params| params["to"].clone())
            .collect()
    };
    assert_eq!(to(&core), [json!([40])]);
    assert_eq!(shared.writing.lock().unwrap().writing(), 1);
    push(&mut desk, &shared, "s1", started(50, &[40]));
    say(&mut desk, &shared, "s1", 50, "第一条。");
    assert_eq!(to(&core), [json!([40])], "那一轮没结束：等");
    push(&mut desk, &shared, "s1", ended(50));
    assert_eq!(to(&core), [json!([40]), json!([41])]);
    push(&mut desk, &shared, "s1", started(51, &[41]));
    say(&mut desk, &shared, "s1", 51, "第二条。");
    push(&mut desk, &shared, "s1", ended(51));
    assert_eq!(to(&core), [json!([40]), json!([41]), json!([42])]);
    for (seq, params) in (40..=42).zip(params(&core, "session.respond")) {
        assert_eq!(params["session"], "s1");
        assert_eq!(
            params["facts"][0]["kind"],
            crate::host::words::ANOTHER_LINE_KIND
        );
        assert!(
            params["facts"][0]["text"]
                .as_str()
                .unwrap()
                .contains(&format!("m{seq}")),
            "{params}"
        );
    }
    for (method, params) in calls(&core) {
        assert!(
            !matches!(
                method.as_str(),
                "session.fork" | "session.delete" | "events.append"
            ),
            "{method} {params}"
        );
        if method == "subscribe" {
            assert_eq!(params["session"], "s1");
        }
    }
}

/// 开轮一直被拒：重来三次，最后撤掉、推 `dropped`（`failed`），主线放出来。
#[test]
fn a_respond_that_keeps_failing_is_retried_and_finally_dropped() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    let got = dropped(&shared);
    desk.handle(Work::Open);
    core.answer("session.respond", |_| {
        Err(json!({"code": -32010, "message": "no", "data": {"reason": "busy"}}))
    });
    post(&mut desk, &shared, 40, Class::Plain);
    assert_eq!(params(&core, "session.respond").len(), 4, "一次加三次重来");
    assert_eq!(
        got.lock()
            .unwrap()
            .iter()
            .map(|event| (event["seq"].clone(), event["why"].clone()))
            .collect::<Vec<_>>(),
        [(json!(40), json!("failed"))]
    );
    assert_eq!(shared.writing.lock().unwrap().writing(), 0);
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
        crate::host::desk::now_ms(),
        crate::host::writing::Text {
            seq: 41,
            class: Class::Plain,
            msg: None,
        },
    );
    assert!(refused.is_err(), "让它停以后 30 秒里回 busy");
    *shared.owners.lock().unwrap() = vec!["阿青".to_string()];
    let (work, queue) = std::sync::mpsc::sync_channel(4);
    let mut brain = crate::host::desk::TalkBrain::new(
        work,
        Arc::new(crate::host::journal::Journal::new(None)),
        Arc::clone(&shared),
    );
    assert_eq!(voice_engine::Brain::owners(&brain), ["阿青"]);
    voice_engine::Brain::hushed(&mut brain);
    assert!(matches!(queue.try_recv(), Ok(Work::Hushed)));
}

/// 施工 LV-51 甲：主线被清空了（在写的回答交回 `Cleared`）：照开会话时同一条路重新记语音的说明和人名，推字幕事件 `cleared`。
/// 施工 LV-55 起这是不认常驻事实的核心（KF-1 以前，带 `keep` 的整条回 `bad_params`）上的做法：头一回去掉 `keep` 再记，以后都不带。
#[test]
fn a_cleared_main_line_gets_its_notes_again_and_the_scene_hears_of_it() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    old_core_notes(&core);
    desk.handle(Work::Open);
    *shared.people.lock().unwrap() = Some("Known people: 阿明 (owner).".to_string());
    let got = dropped(&shared);
    let before = params(&core, "session.note").len();
    desk.handle(Work::Core(crate::host::writing::Do::Cleared {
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
    assert_eq!(last["facts"][0]["text"], crate::host::words::INTRO);
    assert_eq!(
        *got.lock().unwrap(),
        [json!({"kind": "cleared", "session": "s1", "why": "auto"})]
    );
}

/// 不认常驻事实的核心：`session.note` 带了 `keep` 的整条回 `bad_params`，不带的照收。
fn old_core_notes(core: &miyu_ext::FakeCore) {
    core.answer("session.note", |params| {
        let keep = params["facts"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|fact| fact.get("keep").is_some());
        if keep {
            Err(json!({"code": -32602, "message": "bad", "data": {"reason": "bad_params"}}))
        } else {
            Ok(json!({"events": [1]}))
        }
    });
}

/// 施工 LV-55（接核心 KF-1）：核心收了带 `keep` 的说明，清空、压缩以后核心自己补，这里不再记（不然两份），推给场景的 `cleared`
/// 照旧推。不认 `keep` 的核心：开会话时去掉 `keep` 再记一次，清空以后自己补（不带 `keep`）。
#[test]
fn notes_are_kept_by_a_core_that_knows_keep_and_noted_again_by_one_that_does_not() {
    let (core, client, _) = rig();
    let (mut desk, shared, _) = super::desk(&client);
    desk.handle(Work::Open);
    let got = dropped(&shared);
    let notes = params(&core, "session.note");
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0]["facts"][0]["keep"], true);
    desk.handle(Work::Core(crate::host::writing::Do::Cleared {
        session: "s1".to_string(),
        why: "auto".to_string(),
    }));
    assert_eq!(
        params(&core, "session.note").len(),
        1,
        "the core puts them back"
    );
    assert_eq!(
        *got.lock().unwrap(),
        [json!({"kind": "cleared", "session": "s1", "why": "auto"})]
    );

    let (core, client, _) = rig();
    let (mut desk, _, _) = super::desk(&client);
    old_core_notes(&core);
    desk.handle(Work::Open);
    let notes = params(&core, "session.note");
    assert_eq!(notes.len(), 2, "tried with keep, then again without");
    assert_eq!(notes[0]["facts"][0]["keep"], true);
    assert!(notes[1]["facts"][0].get("keep").is_none());
    desk.handle(Work::Core(crate::host::writing::Do::Cleared {
        session: "s1".to_string(),
        why: "clear".to_string(),
    }));
    let notes = params(&core, "session.note");
    assert_eq!(notes.len(), 3, "noted again by itself");
    assert!(
        notes[2]["facts"][0].get("keep").is_none(),
        "no second try with keep"
    );
}

/// 施工 LV-55（接核心 KF-1）：认识的人改了，核心认常驻的，现在的群会话里人名那一句当场换掉（同 `kind`、带 `keep`）；原来 LV-33
/// 要等下一个新会话。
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
