//! 施工 LV-47 丁：麦克风的状态三种语言都写好，等着的从第一次拿不到起算。

use std::time::{Duration, Instant};

use super::{MicState, MicStatus, text};

#[test]
fn each_state_has_a_line_in_three_languages() {
    let waiting = MicState::Waiting(Instant::now());
    assert_eq!(text("zh", &MicState::Open, 0), "麦克风：开着");
    assert_eq!(
        text("zh", &waiting, 42),
        "麦克风被别的程序占着，已经等了 42 秒"
    );
    assert_eq!(
        text("en", &waiting, 42),
        "Microphone: held by another program; waited 42 s so far"
    );
    assert_eq!(
        text("ja", &waiting, 42),
        "マイクはほかのプログラムが使用中です。42 秒待っています"
    );
    assert_eq!(text("fr", &MicState::Open, 0), "Microphone: open");
    for state in [
        MicState::Starting,
        MicState::Test,
        MicState::Paused,
        MicState::Failed("x".to_string()),
    ] {
        for language in ["zh", "en", "ja"] {
            assert!(!text(language, &state, 0).is_empty());
        }
    }
}

#[test]
fn waiting_counts_from_the_first_time_the_lock_was_busy() {
    let status = MicStatus::default();
    assert_eq!(status.json("en")["state"], "starting");
    status.set(MicState::Waiting(
        Instant::now().checked_sub(Duration::from_secs(5)).unwrap(),
    ));
    status.waiting();
    let json = status.json("zh");
    assert_eq!(json["state"], "waiting");
    assert!(json["waited_s"].as_u64().is_some_and(|waited| waited >= 5));
    status.set(MicState::Open);
    assert_eq!(status.json("zh")["text"], "麦克风：开着");
    assert!(status.json("zh")["waited_s"].is_null());
}
