use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use miyu_ext::{Core, Extension, FakeCore};
use serde_json::{Map, Value, json};

use super::{DEFAULT_WAKE_WORDS, Service, Settings, UTTERANCES_KEPT, utterance_queue};

#[test]
fn wake_words_default_to_ni_hao_ni_hao_and_empty_lists_fall_back() {
    // 项目主人 2026-11-20 验收：默认只留「你好你好」。
    assert_eq!(DEFAULT_WAKE_WORDS.as_slice(), ["你好你好"].as_slice());
    let settings = Settings::from_config(&Map::new());
    assert_eq!(settings.wake_words, ["你好你好"]);
    assert!((settings.threshold - 0.25).abs() < 1e-6);
    let empty = json!({"voice-assistant.wake_words": ["", " "]});
    assert_eq!(
        Settings::from_config(empty.as_object().unwrap()).wake_words,
        ["你好你好"]
    );
    let own =
        json!({"voice-assistant.wake_words": ["小美小美"], "voice-assistant.sensitivity": 0.4});
    let own = Settings::from_config(own.as_object().unwrap());
    assert_eq!(own.wake_words, ["小美小美"]);
    assert!((own.threshold - 0.4).abs() < 1e-6);
}

/// 施工 VO-49：认字那头卡住（`stt` 半天不回），收麦线程照样一段段交。原来的通道没有上限，交多少留多少；现在最多留 30 段，
/// 留下的是最新的。
#[test]
fn a_stuck_recognizer_keeps_only_the_newest_utterances() {
    let (mut utterances, heard) = utterance_queue();
    for n in 0..100u8 {
        utterances.send(vec![f32::from(n); 16_000]);
    }
    assert_eq!(heard.queued(), UTTERANCES_KEPT);
    assert_eq!(UTTERANCES_KEPT, 30);
    let first = heard.try_recv().unwrap();
    assert!((first[0] - 70.0).abs() < f32::EPSILON);
}

/// 起一个助手，交回助手、假核心和助手手里的那个核心（ready 时拿到的）：测试装好答法以后自己开语音会话。
fn assistant() -> (Arc<Service>, FakeCore, Core) {
    let dir = std::env::temp_dir().join(format!("miyu-va-end-{}", std::process::id()));
    let service = Service::new(dir, None);
    let mut ext = Extension::new("t", "0");
    service.register(&mut ext);
    let (ready, client) = mpsc::channel::<Core>();
    let ready = Mutex::new(ready);
    ext.ready(move |core| {
        let _ = ready.lock().unwrap().send(core.clone());
    });
    let core = FakeCore::start(ext, Map::new());
    let client = client.recv_timeout(Duration::from_secs(10)).unwrap();
    (service, core, client)
}

/// 起一个助手，假核心答开会话那几样，开好语音会话 `s1`。交回助手和假核心。
fn assistant_with_a_session() -> (Arc<Service>, FakeCore) {
    let (service, core, client) = assistant();
    core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": false}))
    });
    core.answer("venue.plugins", |_| Ok(json!({})));
    core.answer("subscribe", |_| Ok(json!({})));
    service.open_session(&client);
    assert!(service.conversation().is_some(), "the voice session opened");
    (service, core)
}

/// 会话推来一条事件。
fn event(core: &FakeCore, kind: &str) {
    core.notify(
        "event",
        json!({"session": "s1", "event": {"kind": kind, "body": {}}}),
    );
}

/// 等窗口变成 `open`（念的线程收完这一轮才开、关），最多两秒。
fn window_becomes(service: &Service, open: bool) -> bool {
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        if service
            .conversation()
            .is_some_and(|conversation| conversation.window_open() == open)
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// 施工 VO-51（项目主人 12-02：「我和 AI 说没他的事情了，它没法自己主动结束这次监听」）：语音会话里 AI 调 `end_conversation`，
/// 这一轮念完以后不开追问窗口，回到只等唤醒词；没调的照旧开 30 秒追问窗口。工具只在语音场所里给（场所插件）。
#[test]
fn the_ai_can_end_the_conversation_and_listening_stops_after_the_turn() {
    let (service, core) = assistant_with_a_session();
    let plugins: Vec<Value> = core
        .received()
        .into_iter()
        .filter(|line| line["method"] == "venue.plugins")
        .collect();
    assert_eq!(
        plugins.first().map(|line| line["params"].clone()),
        Some(json!({"venue": "voice:local", "on": ["voice-assistant"]})),
        "the tool is turned on in the voice venue only"
    );
    let tool = core
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "end_conversation")
        .unwrap_or_default();
    assert_eq!(tool["plugin"], "voice-assistant", "{tool}");
    assert_eq!(tool["venues"], json!(["private"]));
    assert_eq!(tool["access"], "venue");

    // 没调：一轮完了开追问窗口。
    event(&core, "turn.started");
    assert!(window_becomes(&service, true));
    event(&core, "turn.ended");
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        service.conversation().unwrap().window_open(),
        "follow-up window"
    );

    // 调了：她这一轮还在说的时候窗口开着，一轮完了关上，不再等追问。
    event(&core, "turn.started");
    let result = core.call_tool("end_conversation", json!({}));
    assert_eq!(result["end_turn"], true, "{result}");
    assert_ne!(result["error"], true, "{result}");
    assert!(
        service.switches.ended.load(Ordering::SeqCst),
        "the wait for the next sentence is dropped too"
    );
    assert!(
        service.conversation().unwrap().window_open(),
        "still in the turn"
    );
    event(&core, "turn.ended");
    assert!(
        window_becomes(&service, false),
        "back to waiting for the wake word"
    );
    core.close().unwrap();
}

/// 核心答一路：语音会话一个个新造（`s1`、`s2`…，`venue_session` 换成拒的就拒），`session.send` 往 `s1` 发的一律
/// `session_not_found`（主人在网页里把它删了），认字认出「现在几点」。交回造过几次会话的数。
fn core_that_lost_s1(
    core: &FakeCore,
    venue_session: impl Fn(usize) -> Result<Value, Value> + Send + Sync + 'static,
) -> Arc<AtomicUsize> {
    let opened = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&opened);
    core.answer("venue.session", move |_| {
        venue_session(counted.fetch_add(1, Ordering::SeqCst) + 1)
    });
    for quiet in ["venue.plugins", "subscribe", "unsubscribe", "session.note"] {
        core.answer(quiet, |_| Ok(json!({})));
    }
    core.answer("session.send", |params| {
        if params["session"] == "s1" {
            Err(json!({"code": -32000, "message": "会话不存在。",
                       "data": {"reason": "session_not_found"}}))
        } else {
            Ok(json!({}))
        }
    });
    core.answer("blob.put", |_| Ok(json!({"blob": "b1"})));
    core.answer("bus.call", |_| {
        Ok(json!({"clear": true, "text": "现在几点"}))
    });
    opened
}

/// 第 `n` 次造的会话：`s<n>`，头一次以外是新造的。
#[expect(
    clippy::unnecessary_wraps,
    reason = "交给假核心当答法，答法要交回 Result"
)]
fn made(n: usize) -> Result<Value, Value> {
    Ok(json!({"session": format!("s{n}"), "created": n > 1}))
}

/// 假核心收到的 `method`，挑出 `field` 来（没有的是空的），照先后。
fn calls(core: &FakeCore, method: &str, field: &str) -> Vec<String> {
    core.received()
        .into_iter()
        .filter(|line| line["method"] == method)
        .map(|line| {
            line["params"][field]
                .as_str()
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

/// 等到 `until` 成立，最多五秒。
fn eventually(until: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if until() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// 施工 VO-54（项目主人 12-14，Miyu 2026.12.1-rc.2 + 语音助手 0.1.5）：语音会话在网页里删了以后，每次唤醒都弹「交不给
/// Miyu：`session.send: session_not_found`」，不重启助手好不了。现在核心拒成 `session_not_found` 的，丢掉这个会话、照现在的
/// 人格和预设再找一次（核心新造一个），订阅它、记上「这一场是念出来的」，这一句重发过去；原来的会话退订，念的线程跟着收掉。
#[test]
fn a_deleted_voice_session_is_reopened_and_the_sentence_sent_again() {
    let (service, core, client) = assistant();
    core_that_lost_s1(&core, made);
    service.open_session(&client);
    let lost = Arc::downgrade(&service.conversation().unwrap());
    let (mut utterances, heard) = utterance_queue();
    service.understand_in_turn(&client, heard);
    utterances.send(vec![0.1; 16_000]);
    assert!(
        eventually(|| calls(&core, "session.send", "session").len() >= 2),
        "the sentence was sent again: {:?}",
        calls(&core, "session.send", "session")
    );
    assert_eq!(calls(&core, "session.send", "session"), ["s1", "s2"]);
    assert_eq!(
        calls(&core, "session.send", "text"),
        ["现在几点", "现在几点"]
    );
    assert_eq!(calls(&core, "venue.session", "venue"), ["voice:local"; 2]);
    let fresh: Vec<Value> = core
        .received()
        .into_iter()
        .filter(|line| line["method"] == "venue.session")
        .map(|line| line["params"]["fresh"].clone())
        .collect();
    assert_eq!(
        fresh,
        [Value::Null, Value::Null],
        "never asks for a fresh one"
    );
    assert_eq!(calls(&core, "subscribe", "session"), ["s1", "s2"]);
    assert_eq!(
        calls(&core, "session.note", "session"),
        ["s2"],
        "spoken fact on the new one"
    );
    assert_eq!(calls(&core, "unsubscribe", "session"), ["s1"]);
    assert_eq!(calls(&core, "venue.plugins", "venue"), ["voice:local"; 2]);
    assert!(
        eventually(|| lost.upgrade().is_none()),
        "the old conversation (and its speaking threads) is let go"
    );
    // 下一句直接交给新的会话，不再去找。
    utterances.send(vec![0.1; 16_000]);
    assert!(eventually(
        || calls(&core, "session.send", "session").len() >= 3
    ));
    assert_eq!(calls(&core, "session.send", "session"), ["s1", "s2", "s2"]);
    assert_eq!(calls(&core, "venue.session", "venue").len(), 2);
    core.close().unwrap();
}

/// 施工 VO-54：重开也失败的只试这一次、照原来的样子发通知，不循环；下一句再试一次。别的拒法（没批能力）不重开。
#[test]
fn a_failed_reopen_is_tried_once_per_sentence_and_other_refusals_never_reopen() {
    let (service, core, client) = assistant();
    core_that_lost_s1(&core, |n| {
        if n == 1 {
            made(n)
        } else {
            Err(json!({"code": -32000, "message": "核心没起来。", "data": {"reason": "internal"}}))
        }
    });
    service.open_session(&client);
    let (mut utterances, heard) = utterance_queue();
    service.understand_in_turn(&client, heard);
    utterances.send(vec![0.1; 16_000]);
    assert!(eventually(
        || calls(&core, "venue.session", "venue").len() >= 2
    ));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        calls(&core, "venue.session", "venue").len(),
        2,
        "no retry loop"
    );
    assert_eq!(calls(&core, "session.send", "session"), ["s1"]);
    utterances.send(vec![0.1; 16_000]);
    assert!(eventually(
        || calls(&core, "venue.session", "venue").len() >= 3
    ));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(calls(&core, "venue.session", "venue").len(), 3);
    assert_eq!(calls(&core, "session.send", "session"), ["s1", "s1"]);

    // 没批 act_for_external：照旧只说一声，不去重开。
    core.answer("session.send", |_| {
        Err(json!({"code": -32000, "message": "需要批准。",
                   "data": {"reason": "needs_approval", "capabilities": ["act_for_external"]}}))
    });
    utterances.send(vec![0.1; 16_000]);
    assert!(eventually(
        || calls(&core, "session.send", "session").len() >= 3
    ));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(calls(&core, "venue.session", "venue").len(), 3);
    core.close().unwrap();
}
