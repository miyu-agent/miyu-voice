use std::time::{Duration, Instant};

use super::{OWNER, Window};

#[test]
fn the_window_is_open_during_a_turn_and_for_a_while_after() {
    let mut window = Window::default();
    assert!(!window.open(), "closed at first");
    window.in_turn = true;
    assert!(window.open(), "she is thinking or talking: no timer");
    window.in_turn = false;
    window.until = Some(Instant::now() + Duration::from_secs(30));
    assert!(window.open(), "follow-up window");
    window.until = Instant::now().checked_sub(Duration::from_millis(1));
    assert!(!window.open(), "timed out");
}

/// 清单 `[connection]` 必须声明本平台的主人身份 `owner = "voice:owner"` 与 `sessions`（施工 VO-52，核心 VL-1）：
/// 核心不再写死 `voice` 平台特判，漏写会让语音会话被判成外人受限沙盒。
#[test]
fn the_manifest_declares_the_connection_owner_and_sessions() {
    let manifest = include_str!("../../../../package/voice-assistant/package.toml");
    let connection = manifest
        .split("\n[connection]\n")
        .nth(1)
        .and_then(|rest| rest.split("\n[").next())
        .expect("package.toml has [connection]");
    assert!(
        connection.contains("platform = \"voice\""),
        "missing platform:\n{connection}"
    );
    assert!(
        connection.contains(&format!("owner = \"{OWNER}\"")),
        "missing owner = \"{OWNER}\":\n{connection}"
    );
    assert!(
        connection.contains("sessions = {"),
        "missing sessions:\n{connection}"
    );
}
