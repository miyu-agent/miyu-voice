use miyu_ext::CoreError;
use serde_json::json;

use super::{Failure, TurnFailure};
use crate::notify::{Notice, Step};

/// 施工 VL-1：`tts`、`stt` 回 `quota`（核心转成 `method_failed`，原因码在 `data.code`）的弹「余额不足」，别的照旧。
#[test]
fn a_quota_refusal_becomes_out_of_credit() {
    let error = CoreError {
        code: Some(-32000),
        reason: Some("method_failed".to_string()),
        message: "方法执行失败。".to_string(),
        data: json!({"reason": "method_failed", "code": "quota",
                     "message": "deepseek-tools: DeepSeek text to speech failed (402: the DeepSeek balance is too low): Insufficient Balance"}),
    };
    assert_eq!(
        Failure::of(&error).notice(Step::Speech),
        Notice::OutOfCredit(
            Step::Speech,
            "deepseek-tools: DeepSeek text to speech failed (402: the DeepSeek balance is too low): Insufficient Balance".to_string()
        )
    );
    assert_eq!(
        Failure::from("no speaker".to_string()).notice(Step::Speech),
        Notice::Trouble(Step::Speech, "no speaker".to_string())
    );
}

/// 施工 VL-1：她这一轮答不了（模型请求出错，这一轮以 `error` 结束）弹一条，写供应商说的原因；额度用完的说余额不足。原来什么都
/// 不弹。重试成功了的、打断的、好好答完的不弹。
#[test]
fn a_turn_that_ends_in_an_error_says_why() {
    let mut turn = TurnFailure::default();
    assert_eq!(turn.seen("turn.started", &json!({})), None);
    let failed =
        json!({"error": {"class": "quota", "message": "Insufficient Balance", "status": 402}});
    assert_eq!(turn.seen("model.called", &failed), None);
    assert_eq!(
        turn.seen("turn.ended", &json!({"reason": "error"})),
        Some(Notice::OutOfCredit(
            Step::Model,
            "Insufficient Balance".to_string()
        ))
    );

    let refused = json!({"error": {"class": "auth", "message": "Invalid API key"}});
    turn.seen("model.called", &refused);
    assert_eq!(
        turn.seen("turn.ended", &json!({"reason": "error"})),
        Some(Notice::Trouble(Step::Model, "Invalid API key".to_string()))
    );

    turn.seen("model.called", &refused);
    turn.seen("model.called", &json!({"model": "m"}));
    assert_eq!(
        turn.seen("turn.ended", &json!({"reason": "completed"})),
        None,
        "a retry that worked"
    );
    turn.seen("model.called", &refused);
    assert_eq!(
        turn.seen("turn.ended", &json!({"reason": "interrupted"})),
        None
    );
    assert_eq!(
        turn.seen("turn.ended", &json!({"reason": "error"})),
        Some(Notice::Trouble(
            Step::Model,
            "The model request failed.".to_string()
        )),
        "no error recorded: still say it failed"
    );
}
