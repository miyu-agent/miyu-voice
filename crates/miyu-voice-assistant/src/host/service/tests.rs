//! 登记的工具、方法；引擎没起来时方法照实说。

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

mod conversation;
mod defaults;
