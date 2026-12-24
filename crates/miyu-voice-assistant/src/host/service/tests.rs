//! 登记的工具、方法；引擎没起来时方法照实说。

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use miyu_ext::{Extension, FakeCore};
use serde_json::{Map, json};

use super::Service;

fn service() -> FakeCore {
    let dir = std::env::temp_dir().join(format!("miyu-voice-trial-svc-{}", std::process::id()));
    let service = Service::new(dir.join("cache"), None, super::Options::group());
    let mut ext = Extension::new("t", "0");
    service.register(&mut ext);
    FakeCore::start(ext, Map::new())
}

fn method(core: &FakeCore, name: &str, params: serde_json::Value) -> serde_json::Value {
    let mut call = json!({"method": name});
    call["params"] = params;
    core.request("method.call", call)
}

/// `stay_silent`：只在这个包的群场所里给（场所插件），说明只有那一句，没有参数；调了结束这一轮、什么字都不给模型。
#[test]
fn stay_silent_is_registered_for_the_talk_venue_and_ends_the_turn_silently() {
    let core = service();
    let tool = core
        .tools()
        .into_iter()
        .find(|tool| tool["name"] == "stay_silent")
        .unwrap_or_default();
    assert_eq!(tool["description"], "Stay silent this turn.");
    assert_eq!(
        tool["input_schema"],
        json!({"type": "object", "properties": {}})
    );
    assert_eq!(tool["plugin"], "voice-assistant-silent");
    // 施工 LV-55：语音助手的场所是主人私聊，`stay_silent` 也给私聊（还是只在开了插件的场所里给）。
    assert_eq!(tool["venues"], json!(["private", "group"]));
    assert_eq!(tool["access"], "venue");
    let result = core.call_tool("stay_silent", json!({}));
    assert_eq!(result["blocks"], json!([]));
    assert_eq!(result["end_turn"], true);
}

/// 引擎没起来（模型没下好、测试里）：开关、让它停、登记都说不能用；状态、认识的人照实说。名字写错的先被拒。
#[test]
fn methods_say_so_when_the_engine_is_not_running() {
    let core = service();
    let refused = method(&core, "talk", json!({}));
    assert_eq!(refused["error"]["data"]["reason"], "not_ready", "{refused}");
    let refused = method(&core, "stop", json!({}));
    assert_eq!(refused["error"]["data"]["reason"], "not_ready", "{refused}");
    let status = method(&core, "status", json!({}));
    assert_eq!(status["on"], false);
    assert_eq!(status["running"], false);
    assert_eq!(status["people"], json!([]));
    // 施工 LV-47 丁：麦克风那一行（这里没起收音的线程：还没打开）。
    assert_eq!(status["mic"]["state"], "starting");
    assert_eq!(status["mic"]["text"], "Microphone: not opened yet");
    // 施工 LV-65：对话模型没有问题的时候没有那一句。
    assert_eq!(status["model"], json!(null));
    for name in ["", "#2", "阿青?", "阿青？"] {
        let refused = method(&core, "people.enroll.start", json!({"name": name}));
        assert_eq!(
            refused["error"]["data"]["reason"], "bad_name",
            "{name}: {refused}"
        );
    }
    let refused = method(&core, "people.enroll.start", json!({"name": "阿青"}));
    assert_eq!(refused["error"]["data"]["reason"], "not_ready", "{refused}");
    assert_eq!(
        method(&core, "people.list", json!({})),
        json!({"people": []})
    );
    let refused = method(&core, "talk", json!({"to": "sideways"}));
    assert_eq!(
        refused["error"]["data"]["reason"], "bad_params",
        "{refused}"
    );
}

/// 施工 LV-65：选的对话模型不可用、已经改用默认的，状态里有一格写好了的话（照调用的人的语言）；设置换成别的就没有了。
#[test]
fn the_status_says_when_the_chosen_model_is_not_available() {
    let dir = std::env::temp_dir().join(format!("miyu-va-svc-model-{}", std::process::id()));
    let service = Service::new(dir.join("cache"), Some(&dir), super::Options::group());
    let mut ext = Extension::new("t", "0");
    service.register(&mut ext);
    let handled = Arc::clone(&service);
    let (done, wait) = mpsc::channel();
    let done = Mutex::new(done);
    ext.on_config(move |_, core| {
        let _ = handled.shared.model.changed(core, "s1");
        let _ = done.lock().unwrap().send(());
    });
    let core = FakeCore::start(ext, Map::new());
    core.answer("session.configure", |params| {
        if params["model"] == "c/gone" {
            Err(json!({"code": -32010, "message": "no", "data": {"reason": "unknown_model"}}))
        } else {
            Ok(json!({}))
        }
    });
    let choose = |model: &str| {
        core.notify(
            "extension.config",
            json!({"keys": {"voice-assistant.model": model}}),
        );
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        core.request("method.call", json!({"method": "status", "language": "zh"}))["model"].clone()
    };
    assert_eq!(
        choose("c/gone"),
        json!({"state": "unavailable", "text": "选定的对话模型不可用，已改用默认的对话模型"})
    );
    assert_eq!(choose("a/small"), json!(null));
    let _ = std::fs::remove_dir_all(dir);
}

/// 等到 `done`，最多 3 秒；交回等到了没有。
fn wait(done: &dyn Fn() -> bool) -> bool {
    for _ in 0..150 {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

mod conversation;

/// 静 0.6 秒算一句说完（施工 LV-62）。真的停顿怎么切，端到端的 `breath`（0.2 秒，一句）、`both`（1 秒，两句）看。
#[test]
fn six_tenths_of_a_second_of_silence_end_a_sentence() {
    assert_eq!(super::VAD_SILENCE.to_bits(), 0.6_f32.to_bits());
}
