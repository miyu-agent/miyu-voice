use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use miyu_ext::{Core, Extension, FakeCore};
use serde_json::{Map, json};

use super::{DEFAULT_WAKE_WORDS, Listening, Service, Settings, plugins};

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

/// 施工 LV-55：默认叫唤醒词才听（现有用户升级以后不变）；写了 `always` 的一直在听，写错的当默认。一直在听时语音场所另开
/// `stay_silent` 的插件。
#[test]
fn listening_defaults_to_the_wake_word() {
    assert_eq!(
        Settings::from_config(&Map::new()).listening,
        Listening::Wake
    );
    let always = json!({"voice-assistant.listening": "always"});
    assert_eq!(
        Settings::from_config(always.as_object().unwrap()).listening,
        Listening::Always
    );
    let odd = json!({"voice-assistant.listening": "sometimes"});
    assert_eq!(
        Settings::from_config(odd.as_object().unwrap()).listening,
        Listening::Wake
    );
    assert_eq!(plugins(Listening::Wake), ["voice-assistant"]);
    assert_eq!(
        plugins(Listening::Always),
        ["voice-assistant", "voice-assistant-silent"]
    );
}

/// 施工 VO-49：认字那头卡住时排着等认字的声音有上限、只留最新的。施工 LV-55 起认字交给对话引擎：它的队列最多 8 段，满了丢
/// 最旧的（`voice-engine` 的 `pieces_max`，测试在引擎里），比原来的 30 段还少。
#[test]
fn a_stuck_recognizer_keeps_only_the_newest_utterances() {
    let config = voice_engine::EngineConfig::default();
    assert_eq!(config.pieces_max, 8);
}

/// 起一个助手（不连真核心、不起引擎），当成语音会话是 `s1`：交回助手和假核心。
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
    service.host.pretend_session("s1");
    (service, core, client)
}

/// 引擎的一条 `round` 字幕事件。
fn round(service: &Service, state: &str) {
    service.staged(&json!({"kind": "round", "round": 1, "state": state}));
}

/// 施工 VO-51（项目主人 12-02：「我和 AI 说没他的事情了，它没法自己主动结束这次监听」）：语音会话里 AI 调 `end_conversation`，
/// 这一轮念完以后不开追问窗口，回到只等唤醒词；没调的照旧开 30 秒追问窗口。工具只在语音场所里给（场所插件）。施工 LV-55 起
/// 窗口照引擎的字幕事件开关（原来照会话的 `turn.started`、`turn.ended`），不是这个会话的报错。
#[test]
fn the_ai_can_end_the_conversation_and_listening_stops_after_the_turn() {
    let (service, core, _client) = assistant();
    let tool = core
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "end_conversation")
        .unwrap();
    assert_eq!(tool["plugin"], "voice-assistant");
    assert_eq!(tool["venues"], json!(["private"]));
    assert_eq!(tool["access"], "venue");

    // 没调：这一轮里、完了以后都开着（追问窗口）。
    round(&service, "started");
    assert!(service.window_open());
    round(&service, "ended");
    assert!(service.window_open(), "follow-up window");

    // 调了：她这一轮还在说的时候窗口开着，一轮完了关上，不再等追问。
    round(&service, "started");
    let result = core.call_tool("end_conversation", json!({}));
    assert_eq!(result["end_turn"], true, "{result}");
    assert_ne!(result["error"], true, "{result}");
    assert!(
        service.switches.ended.load(Ordering::SeqCst),
        "the wait for the next sentence is dropped too"
    );
    assert!(service.window_open(), "still in the turn");
    round(&service, "ended");
    assert!(!service.window_open(), "back to waiting for the wake word");

    // 别的会话（另开了会话以后旧会话在别的头里接着聊）：报错，不动窗口。
    service.host.pretend_session("s2");
    round(&service, "started");
    let result = core.call_tool("end_conversation", json!({}));
    assert_eq!(result["error"], true, "{result}");
    round(&service, "ended");
    assert!(service.window_open());
    core.close().unwrap();
}

/// 施工 LV-55：她说话的时候（`saying` 到 `said`）算在说：麦克风里主要是她自己的声音时交给引擎的是静音、关了「说话时可以打断
/// AI」的不收麦；一轮完了不算。
#[test]
fn speaking_follows_the_engines_saying_and_said() {
    let (service, core, _client) = assistant();
    service.staged(&json!({"kind": "saying", "round": 1, "id": 1, "text": "好的。"}));
    assert!(service.switches.speaking.load(Ordering::SeqCst));
    service.staged(&json!({"kind": "said", "round": 1, "id": 1, "outcome": "finished"}));
    assert!(!service.switches.speaking.load(Ordering::SeqCst));
    service.staged(&json!({"kind": "saying", "round": 1, "id": 2, "text": "再见。"}));
    round(&service, "interrupted");
    assert!(!service.switches.speaking.load(Ordering::SeqCst));
    core.close().unwrap();
}

mod press;
mod quiet;
