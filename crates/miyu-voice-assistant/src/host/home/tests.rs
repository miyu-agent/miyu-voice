use serde_json::json;

use super::{Home, group_intro};

/// 施工 LV-55：私聊的场所照主人私聊开、只记那一句「念出来的」；群照旧（沙盒关掉，记 INTRO 和认识的人）。
#[test]
fn a_private_home_opens_the_owners_chat_and_a_group_home_stays_as_it_was() {
    let private = Home {
        venue: "voice:local".to_string(),
        owner: "voice:owner".to_string(),
        platform: "voice".to_string(),
        private: true,
        spoken: Some("Spoken.".to_string()),
        silent_plugin: "x-silent".to_string(),
        plugins: vec!["x".to_string()],
    };
    assert_eq!(
        private.session_params(),
        json!({"venue": "voice:local", "kind": "private", "peer": "voice:owner", "images": false})
    );
    assert_eq!(
        private.intro(Some("people".to_string())),
        json!([{"kind": "voice", "text": "Spoken."}])
    );
    let talk = Home::group();
    assert_eq!(
        talk.session_params(),
        json!({"venue": "talk:local", "kind": "group", "images": false, "sandbox": false})
    );
    assert_eq!(talk.intro(None), group_intro(None));
    assert_eq!(group_intro(Some("p".to_string()))[1]["kind"], "people");
}
