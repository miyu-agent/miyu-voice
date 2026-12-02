use std::sync::atomic::Ordering;
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use miyu_ext::{Extension, FakeCore};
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

/// 起一个助手，假核心答开会话那几样；`ready` 里等测试装好答法再开语音会话。交回助手和假核心。
fn assistant_with_a_session() -> (std::sync::Arc<Service>, FakeCore) {
    let dir = std::env::temp_dir().join(format!("miyu-va-end-{}", std::process::id()));
    let service = Service::new(dir, None);
    let mut ext = Extension::new("t", "0");
    service.register(&mut ext);
    let (go, wait) = mpsc::channel::<()>();
    let wait = Mutex::new(wait);
    let (opened, done) = mpsc::channel();
    let opening = std::sync::Arc::clone(&service);
    ext.ready(move |core| {
        wait.lock().unwrap().recv().unwrap();
        opening.open_session(core);
        opened.send(()).unwrap();
    });
    let core = FakeCore::start(ext, Map::new());
    core.answer("venue.session", |_| {
        Ok(json!({"session": "s1", "created": false}))
    });
    core.answer("venue.plugins", |_| Ok(json!({})));
    core.answer("subscribe", |_| Ok(json!({})));
    go.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(10)).unwrap();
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
