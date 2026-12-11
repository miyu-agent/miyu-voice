use std::io::Cursor;

use super::{host, read_capped, refused};

/// 超了上限的回应报错，不悄悄截断（审计 #126）；正好到上限的照收。
#[test]
fn answers_over_the_limit_are_refused_not_cut() {
    let limit = 2 * 1024 * 1024;
    let size = usize::try_from(limit).unwrap();
    let error = read_capped(Cursor::new(vec![0u8; size + 1]), limit, "api.example.com")
        .expect_err("one byte over the limit");
    assert_eq!(
        error.message(),
        "The answer from api.example.com is larger than 2 MB."
    );
    let whole = read_capped(Cursor::new(vec![0u8; size]), limit, "api.example.com").unwrap();
    assert_eq!(whole.len(), size);
}

/// 报错里的主机名不带网址里的账号密码（审计 #126）。
#[test]
fn the_host_drops_user_and_password() {
    assert_eq!(
        host("https://user:secret@tts.example.com/v1/audio"),
        "tts.example.com"
    );
    assert_eq!(host("http://127.0.0.1:8080/v1"), "127.0.0.1:8080");
    assert_eq!(host("https://api.example.com?key=1"), "api.example.com");
}

/// 施工 VL-1：余额、额度用完的回 `quota`（人要去充值），原因照旧写状态码和对方的话。任何一家回 402（DeepSeek、MiMo 的错误码
/// 文档：余额不足）；OpenAI 回 429 带 `insufficient_quota`（额度用完，`error.type`）或者 `credit_balance_exhausted`（`error.code`）。
#[test]
fn out_of_credit_answers_are_quota() {
    let error = refused(402, b"Insufficient Balance", "api.xiaomimimo.com");
    assert_eq!(error.code(), "quota");
    assert_eq!(
        error.message(),
        "api.xiaomimimo.com answered 402: Insufficient Balance"
    );
    let openai = br#"{"error": {"message": "You exceeded your current quota, please check your plan and billing details.", "type": "insufficient_quota", "code": "insufficient_quota"}}"#;
    assert_eq!(refused(429, openai, "api.openai.com").code(), "quota");
    let exhausted = br#"{"error": {"message": "No credits left.", "type": "insufficient_quota", "code": "credit_balance_exhausted"}}"#;
    assert_eq!(refused(429, exhausted, "api.openai.com").code(), "quota");
}

/// 只是来得太快的 429、别的错照旧是 `engine_failed`：等一会儿就好，不叫人去充值。
#[test]
fn other_refusals_stay_engine_failed() {
    let busy = br#"{"error": {"message": "Rate limit reached.", "type": "requests", "code": "rate_limit_exceeded"}}"#;
    assert_eq!(refused(429, busy, "api.openai.com").code(), "engine_failed");
    assert_eq!(
        refused(401, b"bad key", "api.openai.com").code(),
        "engine_failed"
    );
    assert_eq!(
        refused(429, b"insufficient_quota is not JSON here", "x").code(),
        "engine_failed",
        "only the error fields count, not words anywhere in the answer"
    );
}
