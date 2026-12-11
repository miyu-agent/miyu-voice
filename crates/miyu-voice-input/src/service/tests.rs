use serde_json::{Map, json};

use super::{Settings, number, only};

#[test]
fn settings_default_to_chinese_and_the_built_in_engine() {
    let settings = Settings::from_config(&Map::new());
    assert_eq!(settings.language, "zh");
    assert!(settings.engine.is_empty());
    assert!(settings.microphone.is_empty());
    assert!(settings.chime, "chimes are on out of the box");
}

#[test]
fn chimes_can_be_turned_off() {
    let mut config = Map::new();
    config.insert("voice-input.chime".to_string(), json!(false));
    assert!(!Settings::from_config(&config).chime);
}

#[test]
fn numbers_take_defaults_and_ranges() {
    assert_eq!(
        number(&json!({}), "max_ms", 60_000, 1_000, 300_000).unwrap(),
        60_000
    );
    assert_eq!(
        number(&json!({"max_ms": 5000}), "max_ms", 60_000, 1_000, 300_000).unwrap(),
        5000
    );
    let error = number(
        &json!({"max_ms": 900_000}),
        "max_ms",
        60_000,
        1_000,
        300_000,
    )
    .unwrap_err();
    assert_eq!(error.code.as_deref(), Some("bad_params"));
    assert!(only(&json!({"audio": "x", "lang": "zh"}), &["audio", "language"]).is_err());
}

/// 没听到说话（施工 VO-33）：照「没听清」回、多 `speech: false`；录本机麦克风的带设备名和为什么停，空的设备名不带。
#[test]
fn nothing_heard_is_an_unclear_answer_with_the_device() {
    assert_eq!(
        super::nothing_heard("zh", 5100, Some("fifine Microphone Mono"), Some("silence")),
        serde_json::json!({"text": "", "language": "zh", "duration_ms": 5100, "clear": false,
            "speech": false, "device": "fifine Microphone Mono", "ended": "silence"})
    );
    assert_eq!(
        super::nothing_heard("auto", 800, Some(""), None),
        serde_json::json!({"text": "", "language": "auto", "duration_ms": 800, "clear": false, "speech": false})
    );
}

/// 社区引擎那一路也守 10 分钟上限（审计 #122）：超了的照头回 `too_long`，不整段解码；没超的照常解。
#[test]
fn the_community_engine_path_refuses_audio_over_ten_minutes() {
    use crate::recognize::LONGEST_MS;
    // 1 kHz 的采样率，10 分 1 秒只要六十万个样本，测试里造得起。
    let long = voice_common::audio::write_wav(&vec![0.0; 601_000], 1_000);
    let error = super::community_pcm(&long).expect_err("over ten minutes");
    assert_eq!(error.code.as_deref(), Some("too_long"));
    let short = voice_common::audio::write_wav(&vec![0.0; 1_000], 1_000);
    assert_eq!(
        super::community_pcm(&short)
            .map(|pcm| pcm.samples.len())
            .ok(),
        Some(1_000)
    );
    let error = super::within_limit(LONGEST_MS + 1).expect_err("over ten minutes");
    assert_eq!(error.code.as_deref(), Some("too_long"));
    assert!(super::within_limit(LONGEST_MS).is_ok());
}

/// 社区引擎回了错（DeepSeek 余额不足）：报错带上引擎自己说的原因，不只是核心那句「方法执行失败。」（主人 11-20 验收第 6 条）。
#[test]
fn an_engine_failure_keeps_the_engine_s_reason() {
    let error = miyu_ext::CoreError {
        code: Some(-32000),
        reason: Some("method_failed".to_string()),
        message: "方法执行失败。".to_string(),
        data: json!({"reason": "method_failed", "code": "engine_failed",
                     "message": "DeepSeek speech to text failed (402: the DeepSeek balance is too low): Insufficient Balance"}),
    };
    let failed = super::engine_failed("deepseek-tools", &error);
    assert_eq!(failed.code.as_deref(), Some("engine_failed"));
    assert_eq!(
        failed.message,
        "deepseek-tools: DeepSeek speech to text failed (402: the DeepSeek balance is too low): Insufficient Balance"
    );
}

/// 施工 VL-1：社区引擎回 `quota`（核心转成 `method_failed`，原因码在 `data.code`）的原样交 `quota`，不包成 `engine_failed`。
#[test]
fn an_engine_out_of_credit_stays_quota() {
    let error = miyu_ext::CoreError {
        code: Some(-32000),
        reason: Some("method_failed".to_string()),
        message: "方法执行失败。".to_string(),
        data: json!({"reason": "method_failed", "code": "quota",
                     "message": "DeepSeek speech to text failed (402: the DeepSeek balance is too low): Insufficient Balance"}),
    };
    let failed = super::engine_failed("deepseek-tools", &error);
    assert_eq!(failed.code.as_deref(), Some("quota"));
    assert_eq!(
        failed.message,
        "deepseek-tools: DeepSeek speech to text failed (402: the DeepSeek balance is too low): Insufficient Balance"
    );
}
