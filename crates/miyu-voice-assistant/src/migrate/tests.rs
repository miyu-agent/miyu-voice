use serde_json::json;

use super::{changes, files};

/// 施工 LV-55：试用包的 `people.json`、下好的声纹模型拷过来；这里已经有的不动；没装过试用包的什么都不做。
#[test]
fn the_trials_people_and_voiceprint_model_are_copied_once() {
    let root = std::env::temp_dir().join(format!("miyu-va-migrate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (state, cache) = (
        root.join("lib/voice-assistant"),
        root.join("cache/voice-assistant"),
    );
    assert!(files(&state, &cache).is_empty(), "nothing to copy");
    assert!(!state.join("people.json").exists());
    std::fs::create_dir_all(root.join("lib/voice-trial")).unwrap();
    std::fs::write(root.join("lib/voice-trial/people.json"), "{\"version\":1}").unwrap();
    let model = root.join("cache/voice-trial/wespeaker-zh-cnceleb-resnet34");
    std::fs::create_dir_all(&model).unwrap();
    std::fs::write(model.join("wespeaker_zh_cnceleb_resnet34.onnx"), "m").unwrap();
    std::fs::write(model.join(".done"), "").unwrap();
    assert!(files(&state, &cache).is_empty());
    assert_eq!(
        std::fs::read_to_string(state.join("people.json")).unwrap(),
        "{\"version\":1}"
    );
    assert!(cache.join("wespeaker-zh-cnceleb-resnet34/.done").is_file());
    // 这里已经有的不换。
    std::fs::write(state.join("people.json"), "mine").unwrap();
    assert!(files(&state, &cache).is_empty());
    assert_eq!(
        std::fs::read_to_string(state.join("people.json")).unwrap(),
        "mine"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 施工 LV-55：设置只抄试用包有值、这里没设的那几项。
#[test]
fn only_trial_settings_missing_here_are_copied() {
    let items = json!({
        "voice-trial.names": {"value": ["小满"]},
        "voice-assistant.names": {"value": []},
        "voice-trial.persona": {"value": "p1"},
        "voice-assistant.persona": {"value": "mine"},
        "voice-trial.preset": {"value": ""},
        "voice-trial.microphone": {"value": "USB"},
    });
    assert_eq!(
        changes(&items),
        [
            json!({"key": "voice-assistant.names", "value": ["小满"]}),
            json!({"key": "voice-assistant.microphone", "value": "USB"}),
        ]
    );
    assert!(changes(&json!({})).is_empty());
}
