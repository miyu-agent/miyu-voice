//! 推字幕用的事件：四种记录换成约定的形状；没有场景、没给 `notify` 的不推；队列满了丢最旧的；一批最多 32 条、只推给同一个
//! 名字；对方出错只记一笔。

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use miyu_ext::{Core, Extension, FakeCore};
use serde_json::{Map, Value, json};
use voice_engine::{Entry, RoundState};
use voice_turn::Event;

use super::{BATCH_MAX, Notifier, QUEUE_MAX, event};
use crate::host::desk::{Scene, Shared, Unanswered};
use crate::host::journal::Journal;

fn judged(named: bool, pressed: bool) -> Entry {
    Entry::Judged {
        line: 1,
        speaker: "阿青".to_string(),
        text: "三点开会。".to_string(),
        named,
        pressed,
    }
}

fn scene(notify: Option<&str>) -> Scene {
    Scene {
        venue: "live:test".to_string(),
        session: "s9".to_string(),
        owner: "live:owner".to_string(),
        notify: notify.map(str::to_string),
        from: Some("fake-live".to_string()),
        banned: 0,
    }
}

fn round(n: u64) -> Entry {
    Entry::Round {
        round: n,
        state: RoundState::Started,
    }
}

#[test]
fn the_four_kinds_take_the_agreed_shape() {
    // 施工 LV-91：不判断对谁说的，叫了名字、按了键的是 `ai`。
    assert_eq!(
        event(&judged(false, false), 7),
        Some(
            json!({"kind": "heard", "speaker": "阿青", "text": "三点开会。", "to": "unsure", "at": 7})
        )
    );
    for (named, pressed) in [(true, false), (false, true)] {
        assert_eq!(event(&judged(named, pressed), 0).unwrap()["to"], "ai");
    }
    let saying = Entry::Saying {
        round: 2,
        id: 5,
        text: "好的。".to_string(),
        duration: 900,
    };
    assert_eq!(
        event(&saying, 8),
        Some(
            json!({"kind": "saying", "round": 2, "id": 5, "text": "好的。", "duration_ms": 900, "at": 8})
        )
    );
    let outcomes: Vec<Value> = [true, false]
        .into_iter()
        .map(|finished| {
            event(
                &Entry::Said {
                    round: 2,
                    id: 5,
                    finished,
                },
                9,
            )
            .unwrap()
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            json!({"kind": "said", "round": 2, "id": 5, "outcome": "finished", "at": 9}),
            json!({"kind": "said", "round": 2, "id": 5, "outcome": "stopped", "at": 9}),
        ]
    );
    let states: Vec<Value> = [
        RoundState::Started,
        RoundState::Ended,
        RoundState::Interrupted,
        RoundState::Silent,
    ]
    .into_iter()
    .map(|state| event(&Entry::Round { round: 3, state }, 1).unwrap()["state"].clone())
    .collect();
    assert_eq!(
        states,
        [
            json!("started"),
            json!("ended"),
            json!("interrupted"),
            json!("silent")
        ]
    );
    assert_eq!(event(&Entry::Unclear { piece: 1 }, 0), None);
}

/// 没有场景、场景没给 `notify` 的不排；给了的排上，满了丢最旧的并数着；一批最多 32 条，换了名字的另起一批。
#[test]
fn only_a_scene_with_notify_gets_events_and_the_queue_is_capped() {
    let shared = Arc::new(Shared::default());
    let notifier = Notifier::new(Arc::clone(&shared));
    notifier.entry(&round(1), 0);
    *shared.scene.lock().unwrap() = Some(scene(None));
    notifier.entry(&round(2), 0);
    assert_eq!(notifier.queue.lock().unwrap().items.len(), 0);
    *shared.scene.lock().unwrap() = Some(scene(Some("fake-stage")));
    for n in 0..(QUEUE_MAX as u64 + 10) {
        notifier.entry(&round(n), 0);
    }
    notifier.entry(&Entry::Unclear { piece: 1 }, 0);
    *shared.scene.lock().unwrap() = Some(scene(Some("other-stage")));
    notifier.entry(&round(999), 0);
    let (target, batch, dropped) = notifier.next();
    assert_eq!(
        (target.as_str(), batch.len(), dropped),
        ("fake-stage", BATCH_MAX, 11)
    );
    assert_eq!(batch[0]["round"], 11);
    let mut seen = batch.len();
    loop {
        let (target, batch, dropped) = notifier.next();
        assert_eq!(dropped, 0);
        if target == "other-stage" {
            assert_eq!(batch.len(), 1);
            break;
        }
        assert!(batch.len() <= BATCH_MAX);
        seen += batch.len();
    }
    assert_eq!(seen, QUEUE_MAX - 1);
}

/// 推的线程：照约定 `bus.call`；对方出错只记一笔，下一批照推。
#[test]
fn events_go_out_by_bus_and_a_failure_is_only_noted() {
    let mut ext = Extension::new("t", "0");
    let (ready, client) = mpsc::channel::<Core>();
    let ready = Mutex::new(ready);
    ext.ready(move |core| {
        let _ = ready.lock().unwrap().send(core.clone());
    });
    let fake = FakeCore::start(ext, Map::new());
    let core = client.recv_timeout(Duration::from_secs(10)).unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&calls);
    fake.answer("bus.call", move |params| {
        let mut seen = seen.lock().unwrap();
        seen.push(params.clone());
        if seen.len() == 1 {
            Err(json!({"code": -32010, "message": "x", "data": {"reason": "method_failed"}}))
        } else {
            Ok(json!({}))
        }
    });
    let shared = Arc::new(Shared::default());
    *shared.scene.lock().unwrap() = Some(scene(Some("fake-stage")));
    let notifier = Arc::new(Notifier::new(shared));
    let journal = Arc::new(Journal::new(None));
    let (runner, notes) = (Arc::clone(&notifier), Arc::clone(&journal));
    std::thread::spawn(move || runner.run(&core, &notes));
    notifier.entry(&round(1), 5);
    for _ in 0..100 {
        if calls.lock().unwrap().len() == 1 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    notifier.entry(&round(2), 6);
    for _ in 0..100 {
        if calls.lock().unwrap().len() == 2 {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let calls = calls.lock().unwrap().clone();
    assert_eq!(
        calls,
        [
            json!({"name": "fake-stage", "method": "event", "params": {"events": [
                {"kind": "round", "round": 1, "state": "started", "at": 5, "seqs": []}]}}),
            json!({"name": "fake-stage", "method": "event", "params": {"events": [
                {"kind": "round", "round": 2, "state": "started", "at": 6, "seqs": []}]}}),
        ]
    );
    assert!(
        journal
            .recent()
            .iter()
            .any(|line| line.contains("\"notify\"") && line.contains("method_failed"))
    );
}

/// 交给引擎的记录（`EngineLog`）也把字幕用的那几种交给推事件的队列。
#[test]
fn the_engine_log_feeds_the_notifier() {
    use voice_engine::Log;
    let shared = Arc::new(Shared::default());
    *shared.scene.lock().unwrap() = Some(scene(Some("fake-stage")));
    let notifier = Arc::new(Notifier::new(Arc::clone(&shared)));
    let mut log = crate::host::journal::EngineLog::new(
        Arc::new(Journal::new(None)),
        Arc::clone(&notifier),
        Arc::clone(&shared),
    );
    log.record(&Entry::Unclear { piece: 1 });
    log.record(&round(4));
    let (target, batch, _) = notifier.next();
    assert_eq!(target, "fake-stage");
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0]["round"], 4);
    // 引擎接着要丢掉的是因为什么、让它停过几次（说出来的、在界面里按的都算），从这里认。
    let heard = |stop| Event::Heard {
        voice: 0,
        id: 1,
        owner: true,
        named: false,
        same: false,
        stop,
    };
    let mut turn = |event| {
        let actions = Vec::new();
        log.record(&Entry::Turn { event, actions });
        let hushes = shared.hushes.load(std::sync::atomic::Ordering::SeqCst);
        (*shared.dropping.lock().unwrap(), hushes)
    };
    assert_eq!(turn(Event::Stop), (Unanswered::Stopped, 1));
    assert_eq!(turn(heard(true)), (Unanswered::Stopped, 2));
    assert_eq!(turn(heard(false)), (Unanswered::Late, 2));
    assert_eq!(turn(Event::Scene), (Unanswered::Switched, 2));
}

/// 唤醒词对话里听到的都是对它说的：`to` 照旧是 `ai`（通知照它弹「认成了什么」）。
#[test]
fn everything_heard_in_a_conversation_is_for_the_ai() {
    let told = |private| {
        let mut shared = Shared::default();
        shared.home.private = private;
        shared.home.plugins.clear();
        let (sender, got) = mpsc::channel();
        let sender = Mutex::new(sender);
        let _ = shared.listener.set(Box::new(move |event| {
            sender.lock().unwrap().send(event["to"].clone()).unwrap();
        }));
        Notifier::new(Arc::new(shared)).entry(&judged(false, false), 0);
        got.recv().unwrap()
    };
    assert_eq!(told(true), "ai");
    assert_eq!(told(false), "unsure");
}

/// 施工 LV-14：带了禁词没念的一句推 `withheld`，不带字。
#[test]
fn a_withheld_sentence_is_pushed_without_its_text() {
    assert_eq!(
        event(
            &Entry::Withheld {
                round: 3,
                id: 7,
                word: 1
            },
            9
        ),
        Some(json!({"kind": "withheld", "round": 3, "id": 7, "at": 9}))
    );
    assert_eq!(event(&Entry::Banned { words: 2 }, 9), None);
}

/// 施工 LV-43：`round` 事件带这一轮交给它的是哪几条文字（`seqs`，头脑开轮时记下的）；没回成的一条推
/// `dropped`（带 `at`）；没有场景的不推。
#[test]
fn rounds_carry_their_seqs_and_dropped_texts_are_pushed() {
    let shared = Arc::new(Shared::default());
    *shared.scene.lock().unwrap() = Some(scene(Some("fake-stage")));
    shared.round_seqs.lock().unwrap().push_back((4, vec![40]));
    let notifier = Arc::new(Notifier::new(Arc::clone(&shared)));
    notifier.entry(&round(4), 9);
    notifier.push(json!({"kind": "dropped", "seq": 41, "why": "silent"}));
    let (target, batch, _) = notifier.next();
    assert_eq!(target, "fake-stage");
    assert_eq!(
        batch[0],
        json!({"kind": "round", "round": 4, "state": "started", "at": 9, "seqs": [40]})
    );
    assert_eq!(batch[1]["kind"], "dropped");
    assert_eq!(
        (batch[1]["seq"].clone(), batch[1]["why"].clone()),
        (json!(41), json!("silent"))
    );
    assert!(batch[1]["at"].as_u64().is_some());
    let quiet = Notifier::new(Arc::new(Shared::default()));
    quiet.push(json!({"kind": "dropped", "seq": 1, "why": "silent"}));
    assert!(quiet.queue.lock().unwrap().items.is_empty());
}

/// 施工 LV-47：被人声打断、停下但留着的一句推 `said`，`outcome` 是 `held`。
#[test]
fn a_held_sentence_is_said_with_the_held_outcome() {
    let shared = Arc::new(Shared::default());
    *shared.scene.lock().unwrap() = Some(scene(Some("fake-stage")));
    let notifier = Notifier::new(Arc::clone(&shared));
    notifier.entry(&Entry::Held { round: 3, id: 7 }, 5);
    let (_, batch, _) = notifier.next();
    assert_eq!(
        batch[0],
        json!({"kind": "said", "round": 3, "id": 7, "outcome": "held", "at": 5})
    );
}
