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
    assert_eq!(
        (
            set.persona.as_str(),
            set.owner_voice.as_str(),
            set.microphone.as_str()
        ),
        ("p", "阿青", "hw:1")
    );
}
