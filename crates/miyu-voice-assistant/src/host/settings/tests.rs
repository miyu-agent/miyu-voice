use serde_json::json;

use super::Settings;

#[test]
fn everything_is_optional_and_names_come_only_from_the_config() {
    let empty = Settings::from_config(&serde_json::Map::new());
    assert_eq!(empty, Settings::default());
    assert!(empty.names.is_empty());
    let set = json!({"voice-assistant.names": ["小满", " ", "晓曼 "], "voice-assistant.persona": " p ",
                     "voice-assistant.owner_voice": "阿青", "voice-assistant.microphone": "hw:1"});
    let set = Settings::from_config(set.as_object().unwrap());
    assert_eq!(set.names, ["小满", "晓曼"]);
    assert_eq!(set.talk_ms, None);
    assert_eq!(
        (
            set.persona.as_str(),
            set.owner_voice.as_str(),
            set.microphone.as_str()
        ),
        ("p", "阿青", "hw:1")
    );
}

#[test]
fn the_wait_is_read_in_seconds() {
    let read = |value: serde_json::Value| {
        let set = json!({"voice-assistant.reply_wait": value});
        Settings::from_config(set.as_object().unwrap()).talk_ms
    };
    assert_eq!(read(json!(2.5)), Some(2_500));
    assert_eq!(read(json!(0)), Some(0));
    assert_eq!(read(json!(999)), Some(30_000), "至多半分钟");
    assert_eq!(read(json!("4")), None);
}

/// 清单里写的默认和程序用的是同一个数。
#[test]
fn the_manifest_says_the_same_default_wait() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../package/voice-assistant/package.toml"
    );
    let manifest: toml_edit::DocumentMut = std::fs::read_to_string(path).unwrap().parse().unwrap();
    let wait = &manifest["settings"]["reply_wait"];
    let used = i64::try_from(super::TALK_MS / 1_000).unwrap();
    assert_eq!(wait["default"].as_integer(), Some(used));
    assert_eq!(wait["applies"].as_str(), Some("now"));
}
